//! Per-candle agent trading on historical data, with simulated fills only.
//!
//! On every closed candle after the warmup, a [`Decider`] (normally an LLM
//! through Ant Core, see [`llm`]) proposes buy, sell or hold. The engine owns
//! everything that must be deterministic: what the agent may see, the risk
//! limits, and the fills. A proposal on candle N fills at candle N+1's open
//! with configured slippage and fees. No real orders are ever sent.

pub mod baseline;
pub mod chat;
pub mod context;
pub mod llm;

use ant_core::CancellationToken;
use anyhow::{bail, ensure, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    market::MarketSnapshot,
    session::{self, Source},
    Execution, Side,
};

pub use ant_core::Usage;

/// Engine settings the agent cannot change.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentTraderConfig {
    /// Candles before the first decision; they are only shown as history.
    pub warmup: usize,
    /// How many recent candles each decision sees, including the current one.
    pub window: usize,
    /// Rebase prices to 100, use relative volume and hide dates and the
    /// symbol, so a model cannot recall what happened next in history.
    pub anonymize: bool,
    pub starting_cash: f64,
    pub risk: RiskLimits,
    pub fee_bps: u32,
    pub slippage_bps: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RiskLimits {
    /// Largest single buy, in quote currency, excluding fees.
    pub max_order_quote: f64,
    /// Smaller buys are rejected rather than placed.
    pub min_order_quote: f64,
    /// Position value may not exceed this share of equity after a buy (0–1].
    pub max_position_fraction: f64,
}

/// What the agent asked for on one candle.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Proposal {
    /// Spend `quote_amount` of the quote currency (fees are added on top).
    Buy {
        quote_amount: f64,
        /// Why, in one or two sentences.
        reason: String,
    },
    /// Sell this fraction of the current position, in (0, 1].
    Sell {
        fraction: f64,
        reason: String,
    },
    Hold {
        reason: String,
    },
}

impl Proposal {
    pub fn reason(&self) -> &str {
        match self {
            Self::Buy { reason, .. } | Self::Sell { reason, .. } | Self::Hold { reason } => reason,
        }
    }
}

/// Identifies what made the decisions, for the journal.
#[derive(Clone, Debug, Serialize)]
pub struct DeciderInfo {
    pub kind: String,
    pub model: Option<String>,
    pub prompt_version: String,
}

pub struct DecisionReply {
    pub proposal: Proposal,
    pub usage: Usage,
}

/// Decides one candle at a time. Each call gets everything it may know in
/// `context`; implementations must not keep their own view of the market.
#[async_trait]
pub trait Decider: Send {
    fn info(&self) -> DeciderInfo;
    async fn decide(&mut self, context: &Value) -> Result<DecisionReply>;
}

/// The order the engine accepted for the next candle's open.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "side", rename_all = "snake_case")]
pub enum Order {
    Buy { quote_amount: f64 },
    Sell { quantity: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Hold,
    /// `reduced_by_risk_limit`: a limit lowered the amount the agent asked for.
    Order {
        order: Order,
        reduced_by_risk_limit: bool,
    },
    Rejected {
        reason: String,
    },
    /// The decider failed; treated as hold.
    Error {
        message: String,
    },
}

#[derive(Debug, Serialize)]
pub struct Step {
    pub bar_index: usize,
    pub closed_at_ms: u64,
    /// Exactly what the decider was shown.
    pub context: Value,
    pub proposal: Option<Proposal>,
    pub outcome: Outcome,
    pub usage: Usage,
}

#[derive(Debug, Serialize)]
pub struct AgentRun {
    pub decider: DeciderInfo,
    pub config: AgentTraderConfig,
    pub steps: Vec<Step>,
    pub executions: Vec<Execution>,
    /// An order decided on the last candle, with no next open to fill at.
    pub pending_order: Option<(Order, u64)>,
    pub cash: f64,
    pub quantity: f64,
    pub equity: f64,
    pub usage: Usage,
}

/// Stop after this many decider failures in a row rather than burn requests.
const MAX_CONSECUTIVE_ERRORS: usize = 3;

pub fn validate(config: &AgentTraderConfig, candles: usize) -> Result<()> {
    let risk = &config.risk;
    ensure!(config.window >= 2, "window must be at least 2 candles");
    ensure!(
        config.starting_cash.is_finite() && config.starting_cash >= 0.0,
        "starting cash must be finite and nonnegative"
    );
    ensure!(
        risk.max_order_quote.is_finite() && risk.max_order_quote > 0.0,
        "max order must be positive"
    );
    ensure!(
        risk.min_order_quote.is_finite()
            && risk.min_order_quote >= 0.0
            && risk.min_order_quote <= risk.max_order_quote,
        "min order must be between 0 and the max order"
    );
    ensure!(
        risk.max_position_fraction > 0.0 && risk.max_position_fraction <= 1.0,
        "max position fraction must be in (0, 1]"
    );
    ensure!(
        config.fee_bps < 10_000 && config.slippage_bps < 10_000,
        "fee and slippage must be below 10000 bps"
    );
    ensure!(
        candles > config.warmup,
        "{candles} candles leave nothing to decide after a warmup of {}",
        config.warmup
    );
    Ok(())
}

/// Number of decider calls a run over `candles` closed candles makes.
pub fn decision_count(config: &AgentTraderConfig, candles: usize) -> usize {
    candles.saturating_sub(config.warmup)
}

struct Portfolio {
    cash: f64,
    quantity: f64,
    /// Quote spent on the open position including fees, for unrealized P&L.
    cost_basis: f64,
}

impl Portfolio {
    fn equity(&self, price: f64) -> f64 {
        self.cash + self.quantity * price
    }
}

/// Run the agent over `snapshot` candles in order. Never sends real orders.
pub async fn run(
    snapshot: &MarketSnapshot,
    config: AgentTraderConfig,
    decider: &mut dyn Decider,
) -> Result<AgentRun> {
    run_with(
        snapshot,
        config,
        decider,
        &mut |_| {},
        &CancellationToken::new(),
    )
    .await
}

/// Like [`run`], reporting each step as it is decided. Cancelling stops the
/// run between candles, or abandons a decision in progress.
pub async fn run_with(
    snapshot: &MarketSnapshot,
    config: AgentTraderConfig,
    decider: &mut dyn Decider,
    on_step: &mut (dyn FnMut(&Step) + Send),
    cancel: &CancellationToken,
) -> Result<AgentRun> {
    let candles = &snapshot.candles;
    validate(&config, candles.len())?;
    for (index, c) in candles.iter().enumerate() {
        ensure!(
            [c.open, c.high, c.low, c.close]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
                && c.volume.is_finite()
                && c.volume >= 0.0,
            "invalid candle at index {index}"
        );
        ensure!(
            index == 0 || candles[index - 1].closed_at_ms < c.closed_at_ms,
            "candle time does not increase at index {index}"
        );
    }

    let fee_rate = f64::from(config.fee_bps) / 10_000.0;
    let slippage = f64::from(config.slippage_bps) / 10_000.0;
    let mut book = Portfolio {
        cash: config.starting_cash,
        quantity: 0.0,
        cost_basis: 0.0,
    };
    let mut steps: Vec<Step> = Vec::new();
    let mut executions = Vec::new();
    let mut pending: Option<(Order, u64)> = None;
    let mut usage = Usage::default();
    let mut consecutive_errors = 0;

    for (index, candle) in candles.iter().enumerate() {
        if let Some((order, signal_at_ms)) = pending.take() {
            executions.push(fill(
                order,
                signal_at_ms,
                candle,
                &mut book,
                fee_rate,
                slippage,
            )?);
        }
        if index < config.warmup {
            continue;
        }

        let context = context::build(
            snapshot,
            index,
            &config,
            &book_view(&book, candle.close),
            &steps,
        );
        let decision = tokio::select! {
            biased;
            () = cancel.cancelled() => bail!("cancelled after {} decisions", steps.len()),
            decision = decider.decide(&context) => decision,
        };
        let (proposal, outcome, step_usage) = match decision {
            Ok(reply) => {
                consecutive_errors = 0;
                let outcome = check(&reply.proposal, &book, candle.close, &config, fee_rate);
                (Some(reply.proposal), outcome, reply.usage)
            }
            Err(error) => {
                consecutive_errors += 1;
                (
                    None,
                    Outcome::Error {
                        message: format!("{error:#}"),
                    },
                    Usage::default(),
                )
            }
        };
        usage.add(&step_usage);
        if let Outcome::Order { order, .. } = &outcome {
            pending = Some((*order, candle.closed_at_ms));
        }
        steps.push(Step {
            bar_index: index,
            closed_at_ms: candle.closed_at_ms,
            context,
            proposal,
            outcome,
            usage: step_usage,
        });
        if let Some(step) = steps.last() {
            on_step(step);
        }
        ensure!(
            consecutive_errors < MAX_CONSECUTIVE_ERRORS,
            "stopped after {MAX_CONSECUTIVE_ERRORS} decider failures in a row; last: {}",
            match &steps.last().map(|s| &s.outcome) {
                Some(Outcome::Error { message }) => message.as_str(),
                _ => "",
            }
        );
    }

    let last_close = candles.last().map_or(0.0, |c| c.close);
    let equity = book.equity(last_close);
    ensure!(
        equity.is_finite(),
        "simulation exceeded the supported numeric range"
    );
    Ok(AgentRun {
        decider: decider.info(),
        config,
        steps,
        executions,
        pending_order: pending,
        cash: book.cash,
        quantity: book.quantity,
        equity,
        usage,
    })
}

/// Portfolio as the agent sees it, valued at `price`.
#[derive(Debug, Serialize)]
pub struct BookView {
    pub cash: f64,
    pub quantity: f64,
    pub position_value: f64,
    pub equity: f64,
    /// Unrealized P&L of the open position including entry fees, in percent.
    pub unrealized_pnl_pct: Option<f64>,
}

fn book_view(book: &Portfolio, price: f64) -> BookView {
    let position_value = book.quantity * price;
    BookView {
        cash: book.cash,
        quantity: book.quantity,
        position_value,
        equity: book.equity(price),
        unrealized_pnl_pct: (book.quantity > 0.0 && book.cost_basis > 0.0)
            .then(|| (position_value / book.cost_basis - 1.0) * 100.0),
    }
}

/// Apply the risk limits to a proposal, valuing the book at the current close.
fn check(
    proposal: &Proposal,
    book: &Portfolio,
    price: f64,
    config: &AgentTraderConfig,
    fee_rate: f64,
) -> Outcome {
    let risk = &config.risk;
    let reject = |reason: String| Outcome::Rejected { reason };
    match *proposal {
        Proposal::Hold { .. } => Outcome::Hold,
        Proposal::Buy { quote_amount, .. } => {
            if !quote_amount.is_finite() || quote_amount <= 0.0 {
                return reject("buy amount must be a positive number".into());
            }
            let room = risk.max_position_fraction * book.equity(price) - book.quantity * price;
            let affordable = book.cash / (1.0 + fee_rate);
            let limit = risk.max_order_quote.min(room).min(affordable);
            let amount = quote_amount.min(limit);
            if amount < risk.min_order_quote || amount <= 0.0 {
                return reject(format!(
                    "buy of {amount:.2} is below the minimum order of {:.2} after limits \
                     (max order {:.2}, position room {room:.2}, affordable {affordable:.2})",
                    risk.min_order_quote, risk.max_order_quote
                ));
            }
            Outcome::Order {
                order: Order::Buy {
                    quote_amount: amount,
                },
                reduced_by_risk_limit: amount < quote_amount,
            }
        }
        Proposal::Sell { fraction, .. } => {
            if book.quantity <= 0.0 {
                return reject("no open position to sell".into());
            }
            if !(fraction > 0.0 && fraction <= 1.0) {
                return reject("sell fraction must be in (0, 1]".into());
            }
            // Selling nearly everything closes the position, leaving no dust.
            let quantity = if fraction >= 0.999 {
                book.quantity
            } else {
                book.quantity * fraction
            };
            Outcome::Order {
                order: Order::Sell { quantity },
                reduced_by_risk_limit: false,
            }
        }
    }
}

fn fill(
    order: Order,
    signal_at_ms: u64,
    candle: &crate::market::MarketCandle,
    book: &mut Portfolio,
    fee_rate: f64,
    slippage: f64,
) -> Result<Execution> {
    let execution = match order {
        Order::Buy { quote_amount } => {
            let price = candle.open * (1.0 + slippage);
            let fee = quote_amount * fee_rate;
            let required = quote_amount + fee;
            // Cash cannot change between decision and fill, so this only
            // guards against rounding.
            if book.cash + 1e-9 < required {
                return Ok(Execution::InsufficientCash {
                    signal_at_ms,
                    available: book.cash,
                    required,
                });
            }
            let quantity = quote_amount / price;
            book.cash = (book.cash - required).max(0.0);
            book.quantity += quantity;
            book.cost_basis += required;
            Execution::Filled {
                side: Side::Buy,
                signal_at_ms,
                fill_candle_closed_at_ms: candle.closed_at_ms,
                price,
                quantity,
                fee,
            }
        }
        Order::Sell { quantity } => {
            let price = candle.open * (1.0 - slippage);
            let proceeds = quantity * price;
            let fee = proceeds * fee_rate;
            let share = if book.quantity > 0.0 {
                quantity / book.quantity
            } else {
                1.0
            };
            book.cost_basis *= 1.0 - share;
            book.quantity -= quantity;
            if book.quantity <= f64::EPSILON * quantity.max(1.0) {
                book.quantity = 0.0;
                book.cost_basis = 0.0;
            }
            book.cash += proceeds - fee;
            Execution::Filled {
                side: Side::Sell,
                signal_at_ms,
                fill_candle_closed_at_ms: candle.closed_at_ms,
                price,
                quantity,
                fee,
            }
        }
    };
    ensure!(
        book.cash.is_finite() && book.quantity.is_finite(),
        "simulation exceeded the supported numeric range"
    );
    Ok(execution)
}

/// A complete agent run as front-ends request it.
#[derive(Clone, Debug, Deserialize)]
pub struct AgentRequest {
    pub source: Source,
    pub symbol: String,
    pub interval: String,
    pub limit: u16,
    pub decider: DeciderChoice,
    /// Model id for the LLM decider; `None` uses the Ant settings default.
    #[serde(default)]
    pub model: Option<String>,
    pub config: AgentTraderConfig,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeciderChoice {
    /// An LLM through Ant Core; one or more model requests per decision.
    Llm,
    /// The offline EMA rule in [`baseline`]; no model requests.
    Baseline,
}

impl AgentRequest {
    /// Check everything that can be checked before any network request.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=1000).contains(&self.limit),
            "candle limit must be between 1 and 1000"
        );
        validate(&self.config, usize::from(self.limit))
    }

    /// Blocking: fetches public candles for Binance TH.
    pub fn snapshot(&self) -> Result<MarketSnapshot> {
        let snapshot =
            session::fetch_snapshot(self.source, &self.symbol, &self.interval, self.limit)?;
        validate(&self.config, snapshot.candles.len())?;
        Ok(snapshot)
    }

    /// Blocking: resolves credentials for the LLM decider.
    pub fn decider(&self) -> Result<Box<dyn Decider>> {
        Ok(match self.decider {
            DeciderChoice::Baseline => Box::new(baseline::EmaBaseline),
            DeciderChoice::Llm => {
                let (client, model) = llm::client_from_ant_settings(self.model.clone())?;
                Box::new(llm::LlmDecider::new(client, model))
            }
        })
    }
}

/// One reproducible agent run per JSON file.
#[derive(Debug, Serialize)]
pub struct AgentJournal {
    pub schema_version: u32,
    pub kind: &'static str,
    pub snapshot: MarketSnapshot,
    pub run: AgentRun,
}

impl AgentJournal {
    pub fn new(snapshot: MarketSnapshot, run: AgentRun) -> Self {
        Self {
            schema_version: 1,
            kind: "agent",
            snapshot,
            run,
        }
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        crate::journal::save_json(self, path)
    }
}

/// Progress messages for front-ends, in the same shape for the desktop app
/// and the CLI's `--events json` output.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Progress<'a> {
    Started {
        snapshot: &'a MarketSnapshot,
        decisions: usize,
        decider: DeciderInfo,
    },
    Step {
        step: &'a Step,
    },
    Finished {
        journal: &'a AgentJournal,
        /// Where the run was saved in the run history, if it was.
        run_id: Option<String>,
    },
}
