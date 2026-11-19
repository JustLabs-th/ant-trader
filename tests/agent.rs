use std::collections::VecDeque;

use ant_trader::{
    agent::{
        self, AgentTraderConfig, Decider, DeciderInfo, DecisionReply, Order, Outcome, Proposal,
        RiskLimits, Usage,
    },
    market::{MarketCandle, MarketSnapshot},
    Execution, Side,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::Value;

/// Returns scripted proposals in order and records every context it saw.
struct Scripted {
    replies: VecDeque<Result<Proposal>>,
    seen: Vec<Value>,
}

impl Scripted {
    fn new(replies: impl IntoIterator<Item = Result<Proposal>>) -> Self {
        Self {
            replies: replies.into_iter().collect(),
            seen: Vec::new(),
        }
    }
}

#[async_trait]
impl Decider for Scripted {
    fn info(&self) -> DeciderInfo {
        DeciderInfo {
            kind: "scripted".into(),
            model: None,
            prompt_version: "test".into(),
        }
    }

    async fn decide(&mut self, context: &Value) -> Result<DecisionReply> {
        self.seen.push(context.clone());
        let proposal = self.replies.pop_front().unwrap_or_else(|| Ok(hold()))?;
        Ok(DecisionReply {
            proposal,
            usage: Usage {
                input_tokens: 10,
                output_tokens: 2,
                ..Usage::default()
            },
        })
    }
}

fn hold() -> Proposal {
    Proposal::Hold {
        reason: "wait".into(),
    }
}
fn buy(amount: f64) -> Proposal {
    Proposal::Buy {
        quote_amount: amount,
        reason: "test buy".into(),
    }
}
fn sell(fraction: f64) -> Proposal {
    Proposal::Sell {
        fraction,
        reason: "test sell".into(),
    }
}

fn snapshot(closes: &[f64]) -> MarketSnapshot {
    let candles = closes
        .iter()
        .enumerate()
        .map(|(i, &close)| {
            let open = if i == 0 { close } else { closes[i - 1] };
            MarketCandle {
                opened_at_ms: i as u64 * 60_000,
                closed_at_ms: (i as u64 + 1) * 60_000 - 1,
                open,
                high: open.max(close) + 1.0,
                low: open.min(close) - 1.0,
                close,
                volume: 5.0 + i as f64,
            }
        })
        .collect();
    MarketSnapshot {
        source: "synthetic".into(),
        symbol: "TESTUSDT".into(),
        interval: "1m".into(),
        as_of_ms: closes.len() as u64 * 60_000,
        candles,
    }
}

fn config(warmup: usize) -> AgentTraderConfig {
    AgentTraderConfig {
        warmup,
        window: 3,
        anonymize: false,
        starting_cash: 10_000.0,
        risk: RiskLimits {
            max_order_quote: 2_000.0,
            min_order_quote: 10.0,
            max_position_fraction: 0.5,
        },
        fee_bps: 10,
        slippage_bps: 0,
    }
}

#[tokio::test]
async fn the_agent_only_sees_closed_candles_up_to_the_current_one() {
    let data = snapshot(&[100.0, 101.0, 102.0, 103.0, 104.0, 105.0]);
    for anonymize in [false, true] {
        let mut decider = Scripted::new([]);
        let mut cfg = config(2);
        cfg.anonymize = anonymize;
        let run = agent::run(&data, cfg, &mut decider).await.unwrap();
        assert_eq!(run.steps.len(), 4);
        for (step, context) in run.steps.iter().zip(&decider.seen) {
            let rows = context["market"]["candles"].as_array().unwrap();
            assert!(rows.len() <= 3);
            let last = rows.last().unwrap();
            let close = data.candles[step.bar_index].close;
            if anonymize {
                assert_eq!(last[0], 0);
                assert!((last[4].as_f64().unwrap() - close).abs() < 1e-9); // base close is 100
                assert!(context["market"].get("symbol").is_none());
            } else {
                assert_eq!(last[0].as_u64().unwrap(), step.closed_at_ms);
                assert_eq!(last[4].as_f64().unwrap(), close);
            }
        }
    }
}

#[tokio::test]
async fn orders_fill_at_the_next_open_and_the_last_one_stays_pending() {
    let data = snapshot(&[100.0, 100.0, 110.0, 120.0, 130.0]);
    let mut decider = Scripted::new([Ok(buy(1_000.0)), Ok(hold()), Ok(sell(0.5)), Ok(sell(1.0))]);
    let run = agent::run(&data, config(1), &mut decider).await.unwrap();

    assert_eq!(run.executions.len(), 2);
    match run.executions[0] {
        Execution::Filled {
            side,
            price,
            quantity,
            fee,
            ..
        } => {
            assert_eq!(side, Side::Buy);
            assert_eq!(price, 100.0); // open of bar 2 = close of bar 1
            assert_eq!(quantity, 10.0);
            assert!((fee - 1.0).abs() < 1e-12);
        }
        ref other => panic!("{other:?}"),
    }
    match run.executions[1] {
        Execution::Filled {
            side,
            price,
            quantity,
            ..
        } => {
            assert_eq!(side, Side::Sell);
            assert_eq!(price, 120.0);
            assert_eq!(quantity, 5.0);
        }
        ref other => panic!("{other:?}"),
    }
    let (order, _) = run.pending_order.unwrap();
    assert_eq!(order, Order::Sell { quantity: 5.0 });
    let cash = 10_000.0 - 1_001.0 + 600.0 - 0.6;
    assert!((run.cash - cash).abs() < 1e-9);
    assert!((run.equity - (cash + 5.0 * 130.0)).abs() < 1e-9);
    assert_eq!(run.usage.input_tokens, 40);
}

#[tokio::test]
async fn risk_limits_reduce_or_reject_proposals() {
    let data = snapshot(&[100.0; 6]);
    let mut decider = Scripted::new([
        Ok(sell(1.0)),        // nothing to sell
        Ok(buy(5.0)),         // below the minimum order
        Ok(buy(1_000_000.0)), // reduced to the max order
        Ok(buy(f64::NAN)),
        Ok(buy(1_000_000.0)), // reduced by the max position share
    ]);
    let mut cfg = config(1);
    cfg.risk.max_order_quote = 4_000.0;
    let run = agent::run(&data, cfg, &mut decider).await.unwrap();
    let outcomes: Vec<&Outcome> = run.steps.iter().map(|s| &s.outcome).collect();
    assert!(
        matches!(outcomes[0], Outcome::Rejected { reason } if reason.contains("no open position"))
    );
    assert!(matches!(outcomes[1], Outcome::Rejected { reason } if reason.contains("minimum")));
    assert_eq!(
        outcomes[2],
        &Outcome::Order {
            order: Order::Buy {
                quote_amount: 4_000.0
            },
            reduced_by_risk_limit: true
        }
    );
    assert!(matches!(outcomes[3], Outcome::Rejected { .. }));
    // Equity is 9996 after the fee, half is 4998, the position is worth 4000.
    match outcomes[4] {
        Outcome::Order {
            order: Order::Buy { quote_amount },
            reduced_by_risk_limit: true,
        } => {
            assert!((quote_amount - (0.5 * 9_996.0 - 4_000.0)).abs() < 1e-6);
        }
        other => panic!("{other:?}"),
    }
    // Rejections are fed back to the agent on the next candle.
    let recent = &decider.seen[1]["recent_decisions"][0];
    assert!(recent["result"].as_str().unwrap().starts_with("rejected"));
}

#[tokio::test]
async fn decider_failures_count_as_hold_and_repeated_failures_stop_the_run() {
    let data = snapshot(&[100.0; 8]);
    let mut decider = Scripted::new([Err(anyhow!("timeout")), Ok(hold())]);
    let run = agent::run(&data, config(6), &mut decider).await.unwrap();
    assert!(matches!(run.steps[0].outcome, Outcome::Error { .. }));
    assert!(run.executions.is_empty());

    let mut decider = Scripted::new((0..3).map(|_| Err(anyhow!("down"))));
    let error = agent::run(&data, config(1), &mut decider)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("3 decider failures"));
    assert_eq!(decider.seen.len(), 3);
}

#[tokio::test]
async fn invalid_configuration_is_rejected_before_any_decision() {
    let data = snapshot(&[100.0; 3]);
    let mut decider = Scripted::new([]);
    assert!(agent::run(&data, config(3), &mut decider).await.is_err());
    let mut cfg = config(1);
    cfg.risk.max_position_fraction = 1.5;
    assert!(agent::run(&data, cfg, &mut decider).await.is_err());
    assert!(decider.seen.is_empty());
}
