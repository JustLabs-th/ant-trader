//! Shared entry point for the CLI and desktop replay workspace.

use anyhow::{ensure, Result};
use serde::Deserialize;

use crate::{
    journal::ReplayJournal,
    market::{BinanceThClient, MarketCandle, MarketSnapshot},
    replay, Strategy,
};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Synthetic,
    BinanceTh,
}

#[derive(Deserialize)]
pub struct ReplayRequest {
    pub source: Source,
    pub symbol: String,
    pub interval: String,
    pub limit: u16,
    pub strategy: Strategy,
    pub starting_cash: f64,
}

pub fn run(request: ReplayRequest) -> Result<ReplayJournal> {
    replay(&[], request.strategy.clone(), request.starting_cash)?;
    ensure!(
        (1..=1000).contains(&request.limit),
        "candle limit must be between 1 and 1000"
    );
    ensure!(
        usize::from(request.limit) > request.strategy.slow_period,
        "candle limit must exceed the slow EMA period"
    );
    let snapshot = fetch_snapshot(
        request.source,
        &request.symbol,
        &request.interval,
        request.limit,
    )?;
    ensure!(
        snapshot.candles.len() > request.strategy.slow_period,
        "only {} closed candles received; need more than {} for the slow EMA warmup",
        snapshot.candles.len(),
        request.strategy.slow_period
    );
    ReplayJournal::new(snapshot, request.strategy, request.starting_cash)
}

/// Closed candles from `source`. Blocking for Binance TH.
pub fn fetch_snapshot(
    source: Source,
    symbol: &str,
    interval: &str,
    limit: u16,
) -> Result<MarketSnapshot> {
    Ok(match source {
        Source::BinanceTh => {
            BinanceThClient::new()?.fetch_closed_candles(symbol, interval, limit)?
        }
        Source::Synthetic => synthetic_snapshot(limit),
    })
}

/// Deterministic, explicitly synthetic 15-minute OHLCV for offline exploration.
pub fn synthetic_snapshot(limit: u16) -> MarketSnapshot {
    let start = 1_794_787_200_000;
    let step = 900_000;
    let price = |i: f64| 64_000.0 + i * 3.2 + (i / 11.0).sin() * 620.0 + (i / 3.7).sin() * 110.0;
    let candles = (0..limit)
        .map(|index| {
            let i = f64::from(index);
            let open = price(i);
            let close = price(i + 1.0);
            MarketCandle {
                opened_at_ms: start + u64::from(index) * step,
                closed_at_ms: start + (u64::from(index) + 1) * step - 1,
                open,
                close,
                high: open.max(close) + 40.0 + (i * 1.7).sin().abs() * 90.0,
                low: open.min(close) - 35.0 - (i * 1.3).cos().abs() * 80.0,
                volume: 15.0 + (i * 0.6).sin().abs() * 80.0 + (close - open).abs(),
            }
        })
        .collect();
    MarketSnapshot {
        source: "synthetic".into(),
        symbol: "BTCUSDT".into(),
        interval: "15m".into(),
        as_of_ms: start + u64::from(limit) * step,
        candles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> ReplayRequest {
        ReplayRequest {
            source: Source::Synthetic,
            symbol: "BTCUSDT".into(),
            interval: "15m".into(),
            limit: 180,
            starting_cash: 10_000.0,
            strategy: Strategy {
                version: "ema-crossover-v1".into(),
                fast_period: 9,
                slow_period: 21,
                order_budget: 1000.0,
                fee_bps: 10,
                slippage_bps: 5,
            },
        }
    }

    #[test]
    fn offline_workspace_runs_the_real_engine_and_is_reproducible() {
        let result = run(request()).unwrap();
        assert_eq!(result.snapshot.candles.len(), 180);
        assert!(!result.replay.executions.is_empty());
        assert!(result
            .snapshot
            .candles
            .iter()
            .all(|c| c.closed_at_ms < result.snapshot.as_of_ms));
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::to_value(run(request()).unwrap()).unwrap()
        );
    }

    #[test]
    fn invalid_workspace_configuration_fails_before_fetching() {
        let mut input = request();
        input.source = Source::BinanceTh;
        input.strategy.fast_period = input.strategy.slow_period;
        assert!(run(input)
            .unwrap_err()
            .to_string()
            .contains("invalid strategy"));
        let mut input = request();
        input.limit = 1001;
        assert!(run(input).is_err());
    }
}
