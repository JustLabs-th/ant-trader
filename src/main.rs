use std::{path::PathBuf, process::ExitCode};

use ant_trader::{
    agent::chat::{ChatEvent, RunChat},
    agent::{
        self, AgentJournal, AgentRequest, AgentTraderConfig, DeciderChoice, Outcome, Progress,
        Proposal, RiskLimits,
    },
    journal::ReplayJournal,
    market::{MarketCandle, MarketSnapshot, INTERVALS},
    runs,
    session::{self, ReplayRequest, Source},
    Strategy,
};
use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(
    version,
    about = "Historical EMA and LLM-agent replays with simulated fills; no real orders"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Replay embedded synthetic candles, without network access (default).
    Demo {
        /// Save a complete JSON journal; the file must not already exist.
        #[arg(long)]
        journal: Option<PathBuf>,
    },
    /// Fetch recent Binance TH candles and replay the closed bars once.
    Replay(ReplayArgs),
    /// Let an LLM agent (via Ant Core) decide buy/sell/hold on every closed
    /// candle of a historical replay. Simulated fills only.
    Agent(AgentArgs),
    /// List saved agent runs as JSON, or print one run's journal.
    Runs {
        #[arg(long, default_value = "journals")]
        dir: PathBuf,
        /// Print this run's journal instead of the list.
        #[arg(long)]
        show: Option<String>,
    },
    /// Ask the agent about a saved run. Reads `{"question", "history"}` JSON on
    /// stdin and prints answer events as JSON lines, ending with the new history.
    Ask {
        #[arg(long, default_value = "journals")]
        dir: PathBuf,
        #[arg(long)]
        run: String,
        /// Model id (default: the model in ~/.ant/settings.json).
        #[arg(long)]
        model: Option<String>,
    },
}

#[derive(Args)]
struct AgentArgs {
    /// Use deterministic synthetic 15m candles without network access.
    #[arg(long)]
    demo: bool,
    #[arg(long, default_value = "BTCUSDT", value_parser = parse_symbol)]
    symbol: String,
    #[arg(long, default_value = "15m", value_parser = INTERVALS)]
    interval: String,
    /// Maximum bars to fetch, including any still-open bar. Every closed bar
    /// after the warmup is one decision.
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u16).range(1..=1000))]
    limit: u16,
    /// `llm`: Ant Core model (one or more requests per decision).
    /// `baseline`: offline EMA 9/21 rule on the same context, for comparison.
    #[arg(long, default_value = "llm", value_parser = ["llm", "baseline"])]
    decider: String,
    /// Bars shown as history before the first decision.
    #[arg(long, default_value_t = 20)]
    warmup: usize,
    /// Recent bars included in each decision's context.
    #[arg(long, default_value_t = 30)]
    window: usize,
    /// Model id (default: the model in ~/.ant/settings.json, else claude-sonnet-5-5).
    #[arg(long)]
    model: Option<String>,
    #[arg(long, default_value_t = 10_000.0)]
    starting_cash: f64,
    /// Largest single buy in quote currency, excluding fees.
    #[arg(long, default_value_t = 2_000.0)]
    max_order: f64,
    /// Smallest buy the engine will place.
    #[arg(long, default_value_t = 10.0)]
    min_order: f64,
    /// Largest position as a percentage of equity.
    #[arg(long, default_value_t = 50.0)]
    max_position_pct: f64,
    #[arg(long, default_value_t = 10)]
    fee_bps: u32,
    #[arg(long, default_value_t = 5)]
    slippage_bps: u32,
    /// Show real prices, dates and the symbol. By default they are hidden so
    /// the model cannot recall what happened next in history.
    #[arg(long)]
    no_anonymize: bool,
    /// Skip the confirmation of how many model requests the run makes.
    #[arg(long, short)]
    yes: bool,
    /// `json`: print progress as JSON lines on stdout instead of a summary.
    #[arg(long, value_parser = ["json"])]
    events: Option<String>,
    /// Save the journal to this file instead of the run history folder.
    #[arg(long)]
    journal: Option<PathBuf>,
    /// Run history folder (see `runs`).
    #[arg(long, default_value = "journals")]
    runs_dir: PathBuf,
}

#[derive(Args)]
struct ReplayArgs {
    /// Use deterministic synthetic 15m candles without network access.
    #[arg(long)]
    demo: bool,
    #[arg(long, default_value = "BTCUSDT", value_parser = parse_symbol)]
    symbol: String,
    #[arg(long, default_value = "15m", value_parser = INTERVALS)]
    interval: String,
    /// Maximum bars to fetch, including any still-open bar.
    #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u16).range(1..=1000))]
    limit: u16,
    #[arg(long, default_value_t = 9)]
    fast: usize,
    #[arg(long, default_value_t = 21)]
    slow: usize,
    /// Amount of quote currency to spend per entry, excluding fees.
    #[arg(long, default_value_t = 1_000.0)]
    order_budget: f64,
    /// Starting balance in the pair's quote currency.
    #[arg(long, default_value_t = 10_000.0)]
    starting_cash: f64,
    /// Assumed fee in basis points (10 = 0.1%); not an exchange fee quote.
    #[arg(long, default_value_t = 10)]
    fee_bps: u32,
    #[arg(long, default_value_t = 5)]
    slippage_bps: u32,
    #[arg(long, default_value = "ema-crossover-v1")]
    strategy_version: String,
    /// Output file (default: journals/replay-SYMBOL-INTERVAL-SERVER_TIME.json).
    #[arg(long)]
    journal: Option<PathBuf>,
}

fn parse_symbol(input: &str) -> Result<String, String> {
    let symbol = input.to_ascii_uppercase();
    if symbol.is_empty()
        || symbol.len() > 32
        || !symbol
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Err("use 1–32 ASCII letters or digits for the symbol".into());
    }
    Ok(symbol)
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let (journal, output) = match cli.command.unwrap_or(Command::Demo { journal: None }) {
        Command::Agent(args) => return run_agent(args),
        Command::Runs { dir, show } => {
            let value = match show {
                Some(id) => runs::load(&dir, &id)?,
                None => serde_json::to_value(runs::list(&dir)?)?,
            };
            println!("{}", serde_json::to_string(&value)?);
            return Ok(());
        }
        Command::Ask { dir, run, model } => return ask(&dir, &run, model),
        Command::Demo { journal } => (demo()?, journal),
        Command::Replay(args) => {
            let strategy = Strategy {
                version: args.strategy_version,
                fast_period: args.fast,
                slow_period: args.slow,
                order_budget: args.order_budget,
                fee_bps: args.fee_bps,
                slippage_bps: args.slippage_bps,
            };
            let journal = session::run(ReplayRequest {
                source: if args.demo {
                    Source::Synthetic
                } else {
                    Source::BinanceTh
                },
                symbol: args.symbol,
                interval: args.interval,
                limit: args.limit,
                strategy,
                starting_cash: args.starting_cash,
            })?;
            let snapshot = &journal.snapshot;
            let output = args.journal.unwrap_or_else(|| {
                PathBuf::from(format!(
                    "journals/replay-{}-{}-{}.json",
                    snapshot.symbol, snapshot.interval, snapshot.as_of_ms
                ))
            });
            (journal, Some(output))
        }
    };
    if let Some(path) = &output {
        journal
            .save(path)
            .context("replay completed but journal could not be saved")?;
    }
    print_summary(&journal);
    if let Some(path) = output {
        println!("Journal: {}", path.display());
    }
    Ok(())
}

fn demo() -> Result<ReplayJournal> {
    let closes: [f64; 7] = [100.0, 100.0, 100.0, 110.0, 115.0, 90.0, 88.0];
    let candles = closes
        .iter()
        .enumerate()
        .map(|(index, &close)| {
            let open = if index == 0 { close } else { closes[index - 1] };
            MarketCandle {
                opened_at_ms: index as u64 * 900_000,
                closed_at_ms: (index as u64 + 1) * 900_000 - 1,
                open,
                high: open.max(close),
                low: open.min(close),
                close,
                volume: 0.0,
            }
        })
        .collect();
    ReplayJournal::new(
        MarketSnapshot {
            source: "synthetic".into(),
            symbol: "DEMO".into(),
            interval: "15m".into(),
            as_of_ms: 7 * 900_000,
            candles,
        },
        Strategy {
            version: "ema-demo-v1".into(),
            fast_period: 2,
            slow_period: 3,
            order_budget: 1_000.0,
            fee_bps: 10,
            slippage_bps: 5,
        },
        10_000.0,
    )
}

fn print_summary(journal: &ReplayJournal) {
    let result = &journal.replay;
    println!(
        "Historical replay | {} | {} {} | {}",
        journal.snapshot.source,
        journal.snapshot.symbol,
        journal.snapshot.interval,
        result.strategy.version
    );
    println!(
        "Closed candles: {} | starting cash: {:.2}",
        journal.snapshot.candles.len(),
        journal.starting_cash
    );
    for row in &result.evaluations {
        println!(
            "{} fast={:.4} slow={:.4} {:?}",
            row.closed_at_ms, row.fast_ema, row.slow_ema, row.decision
        );
    }
    for execution in &result.executions {
        println!("{execution:?}");
    }
    println!(
        "Cash: {:.2} | quantity: {:.8} | pending: {:?}",
        result.cash, result.quantity, result.pending_signal
    );
    println!("Final equity: {:.2}", result.equity);
}

fn run_agent(args: AgentArgs) -> Result<()> {
    let request = AgentRequest {
        source: if args.demo {
            Source::Synthetic
        } else {
            Source::BinanceTh
        },
        symbol: args.symbol,
        interval: args.interval,
        limit: args.limit,
        decider: if args.decider == "baseline" {
            DeciderChoice::Baseline
        } else {
            DeciderChoice::Llm
        },
        model: args.model,
        config: AgentTraderConfig {
            warmup: args.warmup,
            window: args.window,
            anonymize: !args.no_anonymize,
            starting_cash: args.starting_cash,
            risk: RiskLimits {
                max_order_quote: args.max_order,
                min_order_quote: args.min_order,
                max_position_fraction: args.max_position_pct / 100.0,
            },
            fee_bps: args.fee_bps,
            slippage_bps: args.slippage_bps,
        },
    };
    let json = args.events.is_some();
    // Validate and resolve credentials before any market request. Fetch
    // before starting the async runtime: the market client is blocking.
    request.validate()?;
    let mut decider = request.decider()?;
    let snapshot = request.snapshot()?;
    let decisions = agent::decision_count(&request.config, snapshot.candles.len());
    let info = decider.info();
    if json {
        emit(&Progress::Started {
            snapshot: &snapshot,
            decisions,
            decider: info,
        })?;
    } else {
        println!(
            "Agent replay | {} | {} {} | {} {} | {} closed candles, {decisions} decisions",
            snapshot.source,
            snapshot.symbol,
            snapshot.interval,
            info.kind,
            info.model.as_deref().unwrap_or(""),
            snapshot.candles.len()
        );
    }
    if request.decider == DeciderChoice::Llm && !args.yes {
        println!("This makes at least {decisions} model requests.");
        if !confirm("Continue?")? {
            bail!("cancelled; no model requests were made");
        }
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut on_step = |step: &agent::Step| {
        if json {
            // stdout closing (the bridge went away) is not worth failing the run.
            let _ = emit(&Progress::Step { step });
        }
    };
    let run = runtime.block_on(agent::run_with(
        &snapshot,
        request.config,
        decider.as_mut(),
        &mut on_step,
        &ant_core::CancellationToken::new(),
    ))?;
    let journal = AgentJournal::new(snapshot, run);
    let (run_id, output) = match args.journal {
        Some(path) => journal.save(&path).map(|()| (None, path)),
        None => runs::save(&args.runs_dir, &journal)
            .map(|id| (Some(id.clone()), args.runs_dir.join(format!("{id}.json")))),
    }
    .context("agent run completed but journal could not be saved")?;
    if json {
        emit(&Progress::Finished {
            journal: &journal,
            run_id,
        })?;
    } else {
        print_agent_summary(&journal);
        println!("Journal: {}", output.display());
    }
    Ok(())
}

fn ask(dir: &std::path::Path, run: &str, model: Option<String>) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Input {
        question: String,
        #[serde(default)]
        history: Vec<ant_core::Message>,
    }
    let journal = runs::load(dir, run)?;
    let input: Input = serde_json::from_reader(std::io::stdin().lock())
        .context("expected {\"question\": ..., \"history\": [...]} on stdin")?;
    let (client, model) = agent::llm::client_from_ant_settings(model)?;
    let mut chat = RunChat::new(client, model, journal);
    chat.set_history(input.history);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut on_event = |event: ChatEvent| {
        let _ = emit(&event);
    };
    runtime.block_on(chat.ask(
        &input.question,
        &mut on_event,
        &ant_core::CancellationToken::new(),
    ))?;
    emit(&serde_json::json!({ "type": "history", "history": chat.history() }))
}

fn emit(progress: &impl serde::Serialize) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, progress)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

fn confirm(question: &str) -> Result<bool> {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        bail!("pass --yes to run without a terminal");
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

fn print_agent_summary(journal: &AgentJournal) {
    let run = &journal.run;
    for step in &run.steps {
        let action = step.proposal.as_ref().map_or_else(
            || "-".to_owned(),
            |p| match p {
                Proposal::Buy { quote_amount, .. } => format!("buy {quote_amount:.2}"),
                Proposal::Sell { fraction, .. } => format!("sell {:.0}%", fraction * 100.0),
                Proposal::Hold { .. } => "hold".to_owned(),
            },
        );
        let reason = step.proposal.as_ref().map_or("", Proposal::reason);
        let result = match &step.outcome {
            Outcome::Hold => "hold".to_owned(),
            Outcome::Order {
                reduced_by_risk_limit: true,
                ..
            } => "order (reduced)".to_owned(),
            Outcome::Order { .. } => "order".to_owned(),
            Outcome::Rejected { reason } => format!("rejected: {reason}"),
            Outcome::Error { message } => format!("error: {message}"),
        };
        println!("{} {action:<12} {result:<16} {reason}", step.closed_at_ms);
    }
    for execution in &run.executions {
        println!("{execution:?}");
    }
    println!(
        "Cash: {:.2} | quantity: {:.8} | pending: {:?}",
        run.cash, run.quantity, run.pending_order
    );
    println!(
        "Final equity: {:.2} (start {:.2}) | tokens in {} out {}",
        run.equity,
        run.config.starting_cash,
        run.usage.input_tokens
            + run.usage.cache_read_input_tokens
            + run.usage.cache_creation_input_tokens,
        run.usage.output_tokens
    );
}
