# Ant Trader

Ant Trader is a planned desktop trading workspace built around [Ant Core](https://github.com/JustLabs-th/ant-core). The first milestone is paper trading on live Binance TH Spot market data.

## V1 scope

- Stream market data for one trading pair and build an OHLCV snapshot that both the chart and the agent can consume.
- Evaluate a versioned strategy on closed candles. Reuse the strategy runner for historical backtests and paper sessions.
- Simulate fills with explicit fee and slippage assumptions, and update the paper portfolio.
- Record strategy version, configured thresholds, observed values, decisions, and execution results in the trade journal.
- Show the live chart, simulated fills, journal, and agent conversation in a Tauri desktop UI.

## Project layout

| Component | Responsibility |
| --- | --- |
| Ant Core dependency | Agent runtime, skills, tool invocation, and permissions |
| Trading engine | Market data adapter, strategy evaluation, risk checks, and paper execution |
| Trading tools and skills | Market snapshot, backtest, paper-session controls, and journal queries |
| Tauri application | Trader UI and typed commands to the Rust backend |

The Rust backend supplies structured market snapshots. The Tauri frontend renders charts from the same candle data.

## Status

The Rust CLI implements historical replay for a long-only EMA crossover using either synthetic candles or recent Binance TH Spot candles. It records each candle evaluation, fills at the next candle's open with configured slippage and fees, and leaves a final unfilled signal pending. Replay runs can be saved as reproducible JSON journals.

The Tauri desktop workspace displays candlesticks, EMA overlays, simulated fill markers, portfolio metrics, and searchable executions/decisions. It shares the Rust session entry point with the CLI and supports offline demo data, Binance TH snapshots, and journal export.

The `agent` command connects [Ant Core](https://github.com/JustLabs-th/ant-core): an LLM decides buy, sell or hold on every closed candle of a historical replay (see [LLM agent replay](#llm-agent-replay)). The desktop app runs it and lets you ask the agent about each run.

Continuous market streaming and ongoing paper sessions are pending. The application never sends exchange orders or uses account credentials.

## Desktop UI

The desktop app is a Tauri 2 trading terminal built with the [Ant Code app's](https://github.com/JustLabs-th/ant-core/tree/main/app) UI kit: React, Tailwind CSS 4 and shadcn/ui (Base UI). Install Node.js 22.12+, pnpm, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS, then run:

```sh
cd desktop
pnpm install
pnpm desktop
```

- **Ticker bar**: pair, timeframe, last price, change, high and low over the loaded candles, the data source and decider, and whether the agent is running.
- **Chart**: candles with volume, EMA 9/21, BUY/SELL fills, a crosshair and a price axis. Scroll to zoom, drag to pan. While the agent runs, candles it has not reached are dimmed.
- **Agent** (right, like an order ticket): AI model or EMA baseline, demo or Binance TH candles, candles, cash, max order and max position. **Advanced** holds the model, warmup and context bars, fees, and hiding prices from the model. **Start agent** asks for confirmation with the model request count; **Stop agent** cancels a run, which is then not saved.
- **Account**: equity, P&L, available cash, position, fills and fees.
- **Blotter** (bottom): **Decisions** streams the agent's decisions live (side, size, engine result, reason; hide holds; click a row to mark its candle on the chart), **Fills** lists simulated executions, and **History** reopens saved runs.
- **Settings** (gear icon):
  - **Model & API** adds providers, API keys (kept in the system credential store), and the default model. It is the Ant Code app's settings panel, writing the same `~/.ant/settings.json` the agent reads, so a provider set up in either app works in both. Only in the desktop app.
  - **Trading defaults** sets the agent panel's starting values, saved on this computer.
  - **Appearance** chooses light, dark or system theme; **About** shows the version and where runs are saved.

Runs are saved to the app data directory (`~/Library/Application Support/th.justlabs.ant-trader/runs/` on macOS) and never overwritten.

```sh
# Type check and build the frontend
pnpm build

# Build a macOS application bundle
pnpm tauri build --debug --bundles app

# Browser preview, backed by the real Rust CLI (development only)
pnpm dev
```

The local preview runs on `http://127.0.0.1:1420`. Its localhost-only development bridge runs the Rust CLI (`agent`, `runs`), not a JavaScript trading engine, and keeps runs in the repository's `journals/` folder. Production builds contain no HTTP development bridge.

`desktop/src/components/ui/` holds the shadcn components copied from the Ant Code app. The packages come from the public npm registry (`desktop/.npmrc`), not the Ant Code app's private registry.

```text
desktop/
  src/app.tsx       Trading layout: ticker, chart, blotter, agent and account panels
  src/trader/       Chart, agent panel, account, blotter tables, transport
  src/components/   Ant Code UI kit (shadcn)
  src-tauri/        Native window and commands (run, cancel, runs, model settings)
src/agent/chat.rs   Questions about a saved run (CLI `ask`; not in the desktop app)
src/runs.rs         Run history folder
```

## Run

Requires Rust 1.100 or newer.

```sh
# Offline demo (also the default with no arguments)
cargo run --locked

# Fetch public market data, replay once, and save a journal
cargo run --locked -- replay --symbol BTCUSDT --interval 15m --limit 100

# Configure the strategy and output path
cargo run --locked -- replay --symbol BTCUSDT --interval 1h \
  --fast 9 --slow 21 --starting-cash 10000 --order-budget 1000 \
  --fee-bps 10 --slippage-bps 5 --journal journals/btc-1h.json

# Save the synthetic replay without network access
cargo run --locked -- demo --journal journals/demo.json

cargo run --locked -- replay --help
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

`starting-cash` and `order-budget` use the pair's quote currency (USDT for BTCUSDT). Fees and slippage are simulation assumptions, not fetched exchange rates. The strategy is an example, with no profitability guarantee.

The adapter uses the public [Binance TH REST API](https://www.binance.th/api-docs/en/) (`/api/v1/time` and `/api/v1/klines`). It captures exchange server time first and excludes candles whose inclusive close time has not passed. The request limit includes any open bar returned by the API, so fewer closed bars may be replayed. More closed bars than the slow EMA period are required. Invalid OHLCV, duplicate or unordered bars, and gaps are rejected. Requests have timeouts and bounded response sizes; HTTP failures, including rate limits, stop the run without automatic retries.

## LLM agent replay

`ant-trader agent` replays closed candles and asks an LLM, through an Ant Core agent, for one decision per candle after the warmup. The engine keeps everything that has to be deterministic:

- **What the agent sees.** Each decision gets only candles up to and including the one that just closed (the last `--window` bars), EMA 9/21, RSI 14, ATR 14 and returns computed from them, the paper portfolio, the limits, and its last five decisions with their results. Each candle starts a fresh conversation, so memory comes only from that context.
- **Anonymized by default.** Prices are rebased so the first candle closes at 100, volume is relative, and dates and the symbol are hidden, so the model cannot recall what happened next in history. `--no-anonymize` shows real values.
- **Risk limits.** The agent answers through a single `submit_decision` tool (`buy` with a quote amount, `sell` with a fraction of the position, or `hold`). The engine reduces buys to `--max-order`, the cash available after fees, and `--max-position-pct` of equity. It rejects buys under `--min-order` and sells without a position. A rejection counts as hold and is shown to the agent on the next candle.
- **Fills.** Accepted orders fill at the next candle's open with the same slippage and fee assumptions as the EMA replay. An order decided on the last candle stays pending.
- **Failures.** A model or tool error counts as hold and is recorded. Three failures in a row stop the run.
- **Baseline.** `--decider baseline` applies the EMA 9/21 rule to the same context without model requests, for comparison and for trying the workflow offline.

The agent has no file, shell or network tools. Each decision costs at least one model request, so the command prints the request count and asks for confirmation. Pass `--yes` to skip the prompt.

```sh
# Synthetic candles: 60 bars, 20 warmup, 40 decisions
cargo run --locked -- agent --demo

# Same run with the offline baseline (no model requests)
cargo run --locked -- agent --demo --decider baseline

# List saved runs, then ask about one (question on stdin)
cargo run --locked -- runs
echo '{"question": "Why did you sell?"}' | cargo run --locked -- ask --run RUN_ID

# Binance TH candles with a specific model
cargo run --locked -- agent --symbol BTCUSDT --interval 1h --limit 80 \
  --model claude-sonnet-5-5 --max-order 1500 --max-position-pct 40
```

Credentials come from Ant Core: a provider configured in `~/.ant/settings.json` (the Ant app), the system credential store, or `ANTHROPIC_API_KEY`. The default model is the Ant settings model, else `claude-sonnet-5-5`.

`--events json` prints progress as JSON lines (`started`, one `step` per decision, `finished` with the journal), which the browser preview's development bridge streams to the UI.

Agent journals (`journals/agent-SYMBOL-INTERVAL-SAVED_MS.json`, or `--journal FILE`) record the candles, engine configuration, model and prompt version, and for every decision: the exact context sent, the proposal and reason, the engine's outcome, and token usage. Model output is not deterministic, so running again can give different decisions. Fills are a pure function of the recorded decisions.

ant-core is a private GitHub dependency pinned to a commit. `.cargo/config.toml` makes Cargo fetch it with the `git` CLI, so your GitHub credentials apply. Its `zip`/`calamine` version ranges are pinned in the lockfiles (`zip` 7, `calamine` 0.35) because newer releases do not compile with it.

## Journal

By default, market replays save to `journals/replay-SYMBOL-INTERVAL-SERVER_TIME.json`. Use `--journal` to select a different path. Existing files are never overwritten; a complete temporary file is published only after writing succeeds. Generated journals are ignored by Git.

Each schema-versioned journal includes the source, symbol, interval, server-time cutoff, original OHLCV candles, starting cash, strategy version and parameters, previous/current EMA values, decisions, fills or cash rejections, pending signal, and final portfolio. These inputs allow the same replay to be reconstructed offline. Equity marks any open position at the final candle's close; it does not force liquidation.

The current engine uses floating-point arithmetic for simulations. Exchange lot sizes, minimum order values, liquidity constraints, and partial fills are not modeled.
