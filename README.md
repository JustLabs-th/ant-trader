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

The first Rust crate implements historical replay for a long-only EMA crossover. It records each candle evaluation, fills at the next candle's open with configured slippage and fees, and leaves a final unfilled signal pending. The command-line demo uses embedded synthetic candles. Live market data, a persistent journal, Ant Core tools and skills, and the Tauri app are pending.

```sh
cargo run --locked
cargo test --locked
```
