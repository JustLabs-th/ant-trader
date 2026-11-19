//! What the agent sees on one candle: only candles up to and including the
//! current one, deterministic indicators, the paper portfolio, and its own
//! recent decisions.

use serde_json::{json, Value};

use super::{AgentTraderConfig, BookView, Outcome, Step};
use crate::market::MarketSnapshot;

const RECENT_DECISIONS: usize = 5;
const MAX_REASON_CHARS: usize = 200;

pub fn build(
    snapshot: &MarketSnapshot,
    index: usize,
    config: &AgentTraderConfig,
    book: &BookView,
    steps: &[Step],
) -> Value {
    let history = &snapshot.candles[..=index];
    let start = history.len().saturating_sub(config.window);
    let visible = &history[start..];

    // A fixed base for the whole run keeps prices comparable between steps.
    let base = snapshot.candles[0].close;
    let price = |v: f64| {
        if config.anonymize {
            round_sig(v / base * 100.0, 6)
        } else {
            round_sig(v, 8)
        }
    };
    let mean_volume = visible.iter().map(|c| c.volume).sum::<f64>() / visible.len() as f64;
    let volume = |v: f64| {
        if config.anonymize {
            if mean_volume > 0.0 {
                round_sig(v / mean_volume, 4)
            } else {
                0.0
            }
        } else {
            round_sig(v, 8)
        }
    };

    let rows: Vec<Value> = visible
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let when = if config.anonymize {
                json!(-((visible.len() - 1 - i) as i64))
            } else {
                json!(c.closed_at_ms)
            };
            json!([
                when,
                price(c.open),
                price(c.high),
                price(c.low),
                price(c.close),
                volume(c.volume)
            ])
        })
        .collect();

    let closes: Vec<f64> = history.iter().map(|c| c.close).collect();
    let close = closes[closes.len() - 1];
    let ret = |bars: usize| {
        closes
            .len()
            .checked_sub(bars + 1)
            .map(|i| round_sig((close / closes[i] - 1.0) * 100.0, 4))
    };
    let indicators = json!({
        "ema_9": price(ema(&closes, 9)),
        "ema_21": price(ema(&closes, 21)),
        "rsi_14": rsi(&closes, 14).map(|v| round_sig(v, 4)),
        "atr_14_pct": atr(history, 14).map(|v| round_sig(v / close * 100.0, 4)),
        "return_pct": { "1_bar": ret(1), "5_bars": ret(5), "20_bars": ret(20) },
    });

    let recent: Vec<Value> = steps
        .iter()
        .rev()
        .take(RECENT_DECISIONS)
        .map(|s| {
            json!({
                "bars_ago": index - s.bar_index,
                "proposal": s.proposal.as_ref().map(|p| {
                    let mut v = serde_json::to_value(p).unwrap_or(Value::Null);
                    if let Some(r) = v.get_mut("reason") {
                        *r = json!(truncate(p.reason(), MAX_REASON_CHARS));
                    }
                    v
                }),
                "result": outcome_label(&s.outcome),
            })
        })
        .collect();

    let mut market = json!({
        "interval": snapshot.interval,
        "prices": if config.anonymize { "rebased: first candle of the run closes at 100" } else { "quote currency" },
        "volume": if config.anonymize { "relative to the mean of the visible candles" } else { "base asset" },
        "candle_columns": [if config.anonymize { "bars_ago" } else { "closed_at_ms" }, "open", "high", "low", "close", "volume"],
        "candles": rows,
    });
    if !config.anonymize {
        market["symbol"] = json!(snapshot.symbol);
    }

    json!({
        "market": market,
        "indicators": indicators,
        "portfolio": {
            "cash": round_sig(book.cash, 8),
            "position_value": round_sig(book.position_value, 8),
            "equity": round_sig(book.equity, 8),
            "exposure_pct": if book.equity > 0.0 { round_sig(book.position_value / book.equity * 100.0, 4) } else { 0.0 },
            "unrealized_pnl_pct": book.unrealized_pnl_pct.map(|v| round_sig(v, 4)),
        },
        "rules": {
            "orders_fill_at": "next candle open",
            "fee_bps": config.fee_bps,
            "slippage_bps": config.slippage_bps,
            "max_order_quote": config.risk.max_order_quote,
            "min_order_quote": config.risk.min_order_quote,
            "max_position_pct_of_equity": config.risk.max_position_fraction * 100.0,
            "long_only": true,
        },
        "recent_decisions": recent,
    })
}

fn outcome_label(outcome: &Outcome) -> Value {
    match outcome {
        Outcome::Hold => json!("hold"),
        Outcome::Order {
            reduced_by_risk_limit,
            ..
        } => {
            json!(if *reduced_by_risk_limit {
                "order placed, reduced by risk limit"
            } else {
                "order placed"
            })
        }
        Outcome::Rejected { reason } => json!(format!("rejected: {reason}")),
        Outcome::Error { .. } => json!("no decision (error)"),
    }
}

fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_owned(),
    }
}

fn round_sig(value: f64, digits: i32) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let scale = 10f64.powi(digits - 1 - value.abs().log10().floor() as i32);
    (value * scale).round() / scale
}

fn ema(closes: &[f64], period: usize) -> f64 {
    let weight = 2.0 / (period as f64 + 1.0);
    closes
        .iter()
        .skip(1)
        .fold(closes[0], |acc, &c| acc * (1.0 - weight) + c * weight)
}

/// Wilder's RSI; `None` until `period + 1` closes exist.
fn rsi(closes: &[f64], period: usize) -> Option<f64> {
    if closes.len() <= period {
        return None;
    }
    let (mut gain, mut loss) = (0.0, 0.0);
    for (i, w) in closes.windows(2).enumerate() {
        let change = w[1] - w[0];
        let (g, l) = (change.max(0.0), (-change).max(0.0));
        if i < period {
            gain += g / period as f64;
            loss += l / period as f64;
        } else {
            gain = (gain * (period as f64 - 1.0) + g) / period as f64;
            loss = (loss * (period as f64 - 1.0) + l) / period as f64;
        }
    }
    Some(if loss == 0.0 {
        100.0
    } else {
        100.0 - 100.0 / (1.0 + gain / loss)
    })
}

/// Mean true range over the last `period` candles.
fn atr(candles: &[crate::market::MarketCandle], period: usize) -> Option<f64> {
    if candles.len() <= period {
        return None;
    }
    let ranges = candles.windows(2).map(|w| {
        let prev = w[0].close;
        (w[1].high - w[1].low)
            .max((w[1].high - prev).abs())
            .max((w[1].low - prev).abs())
    });
    let recent: Vec<f64> = ranges.skip(candles.len() - 1 - period).collect();
    Some(recent.iter().sum::<f64>() / period as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_keeps_significant_digits() {
        assert_eq!(round_sig(64_123.456_78, 6), 64_123.5);
        assert_eq!(round_sig(0.000_012_345_67, 4), 0.000_012_35);
        assert_eq!(round_sig(0.0, 4), 0.0);
    }

    #[test]
    fn rsi_is_bounded_and_needs_history() {
        assert_eq!(rsi(&[1.0, 2.0], 14), None);
        let up: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(rsi(&up, 14), Some(100.0));
        let mixed: Vec<f64> = (0..30)
            .map(|i| 100.0 + (f64::from(i) * 0.7).sin() * 5.0)
            .collect();
        let v = rsi(&mixed, 14).unwrap();
        assert!((0.0..=100.0).contains(&v));
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        assert_eq!(truncate("ซื้อเลย", 3), "ซื้…");
        assert_eq!(truncate("hold", 10), "hold");
    }
}
