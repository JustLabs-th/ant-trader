//! Single-pair historical replay for a long-only EMA crossover strategy.

pub mod agent;
pub mod journal;
pub mod market;
pub mod runs;
pub mod session;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Candle {
    pub closed_at_ms: u64,
    pub open: f64,
    pub close: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Strategy {
    pub version: String,
    pub fast_period: usize,
    pub slow_period: usize,
    pub order_budget: f64,
    pub fee_bps: u32,
    pub slippage_bps: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", content = "side", rename_all = "snake_case")]
pub enum Decision {
    Warmup,
    NoCross,
    AlreadyLong,
    AlreadyFlat,
    Signal(Side),
}

#[derive(Debug, Serialize)]
pub struct Evaluation {
    pub closed_at_ms: u64,
    pub previous_fast_ema: Option<f64>,
    pub previous_slow_ema: Option<f64>,
    pub fast_ema: f64,
    pub slow_ema: f64,
    pub decision: Decision,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Execution {
    Filled {
        side: Side,
        signal_at_ms: u64,
        fill_candle_closed_at_ms: u64,
        price: f64,
        quantity: f64,
        fee: f64,
    },
    InsufficientCash {
        signal_at_ms: u64,
        available: f64,
        required: f64,
    },
}

#[derive(Debug, Serialize)]
pub struct Replay {
    pub strategy: Strategy,
    pub evaluations: Vec<Evaluation>,
    pub executions: Vec<Execution>,
    pub pending_signal: Option<(Side, u64)>,
    pub cash: f64,
    pub quantity: f64,
    pub equity: f64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplayError {
    InvalidStrategy,
    InvalidStartingCash,
    InvalidCandle(usize),
    NonIncreasingTime(usize),
    NumericOverflow,
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStrategy => write!(f, "invalid strategy configuration"),
            Self::InvalidStartingCash => write!(f, "starting cash must be finite and nonnegative"),
            Self::InvalidCandle(index) => write!(f, "invalid candle at index {index}"),
            Self::NonIncreasingTime(index) => {
                write!(f, "candle time does not increase at index {index}")
            }
            Self::NumericOverflow => {
                write!(f, "replay arithmetic exceeded the supported numeric range")
            }
        }
    }
}

impl std::error::Error for ReplayError {}

fn ema(previous: Option<f64>, close: f64, period: usize) -> f64 {
    previous.map_or(close, |value| {
        let weight = 2.0 / (period as f64 + 1.0);
        value * (1.0 - weight) + close * weight
    })
}

/// Candles must be closed and supplied in chronological order. A signal on
/// candle N can fill at candle N+1's open, adjusted by configured slippage.
pub fn replay(
    candles: &[Candle],
    strategy: Strategy,
    starting_cash: f64,
) -> Result<Replay, ReplayError> {
    if strategy.version.trim().is_empty()
        || strategy.fast_period == 0
        || strategy.fast_period >= strategy.slow_period
        || !strategy.order_budget.is_finite()
        || strategy.order_budget <= 0.0
        || strategy.fee_bps >= 10_000
        || strategy.slippage_bps >= 10_000
    {
        return Err(ReplayError::InvalidStrategy);
    }
    if !starting_cash.is_finite() || starting_cash < 0.0 {
        return Err(ReplayError::InvalidStartingCash);
    }

    let fee_rate = f64::from(strategy.fee_bps) / 10_000.0;
    let slippage = f64::from(strategy.slippage_bps) / 10_000.0;
    let mut cash = starting_cash;
    let mut quantity = 0.0;
    let mut evaluations = Vec::with_capacity(candles.len());
    let mut executions = Vec::new();
    let mut pending = None;
    let mut fast_ema = None;
    let mut slow_ema = None;

    for (index, candle) in candles.iter().enumerate() {
        if !candle.open.is_finite()
            || !candle.close.is_finite()
            || candle.open <= 0.0
            || candle.close <= 0.0
        {
            return Err(ReplayError::InvalidCandle(index));
        }
        if index > 0 && candles[index - 1].closed_at_ms >= candle.closed_at_ms {
            return Err(ReplayError::NonIncreasingTime(index));
        }

        if let Some((side, signal_at_ms)) = pending.take() {
            let (price, amount, fee) = match side {
                Side::Buy => {
                    let price = candle.open * (1.0 + slippage);
                    let fee = strategy.order_budget * fee_rate;
                    let required = strategy.order_budget + fee;
                    if !required.is_finite() {
                        return Err(ReplayError::NumericOverflow);
                    }
                    if cash < required {
                        executions.push(Execution::InsufficientCash {
                            signal_at_ms,
                            available: cash,
                            required,
                        });
                        (price, 0.0, 0.0)
                    } else {
                        cash -= required;
                        quantity = strategy.order_budget / price;
                        if quantity <= 0.0 {
                            return Err(ReplayError::NumericOverflow);
                        }
                        (price, quantity, fee)
                    }
                }
                Side::Sell => {
                    let price = candle.open * (1.0 - slippage);
                    let proceeds = quantity * price;
                    let fee = proceeds * fee_rate;
                    cash += proceeds - fee;
                    let amount = std::mem::take(&mut quantity);
                    (price, amount, fee)
                }
            };
            if !price.is_finite()
                || price <= 0.0
                || !amount.is_finite()
                || !fee.is_finite()
                || !cash.is_finite()
            {
                return Err(ReplayError::NumericOverflow);
            }
            if amount > 0.0 {
                executions.push(Execution::Filled {
                    side,
                    signal_at_ms,
                    fill_candle_closed_at_ms: candle.closed_at_ms,
                    price,
                    quantity: amount,
                    fee,
                });
            }
        }

        let fast = ema(fast_ema, candle.close, strategy.fast_period);
        let slow = ema(slow_ema, candle.close, strategy.slow_period);
        let decision = match (fast_ema, slow_ema) {
            _ if index < strategy.slow_period => Decision::Warmup,
            (Some(previous_fast), Some(previous_slow))
                if previous_fast <= previous_slow && fast > slow =>
            {
                if quantity > 0.0 {
                    Decision::AlreadyLong
                } else {
                    Decision::Signal(Side::Buy)
                }
            }
            (Some(previous_fast), Some(previous_slow))
                if previous_fast >= previous_slow && fast < slow =>
            {
                if quantity > 0.0 {
                    Decision::Signal(Side::Sell)
                } else {
                    Decision::AlreadyFlat
                }
            }
            _ => Decision::NoCross,
        };
        if let Decision::Signal(side) = decision {
            pending = Some((side, candle.closed_at_ms));
        }
        evaluations.push(Evaluation {
            closed_at_ms: candle.closed_at_ms,
            previous_fast_ema: fast_ema,
            previous_slow_ema: slow_ema,
            fast_ema: fast,
            slow_ema: slow,
            decision,
        });
        fast_ema = Some(fast);
        slow_ema = Some(slow);
    }

    let equity = cash + candles.last().map_or(0.0, |candle| quantity * candle.close);
    if !equity.is_finite() {
        return Err(ReplayError::NumericOverflow);
    }
    Ok(Replay {
        strategy,
        evaluations,
        executions,
        pending_signal: pending,
        cash,
        quantity,
        equity,
    })
}
