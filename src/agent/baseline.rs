//! A deterministic, offline decider: the EMA 9/21 trend rule applied to the
//! same context the LLM sees. Use it to compare an LLM run against a simple
//! rule, or to try the workflow without model requests.

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde_json::Value;

use super::{Decider, DeciderInfo, DecisionReply, Proposal, Usage};

pub struct EmaBaseline;

#[async_trait]
impl Decider for EmaBaseline {
    fn info(&self) -> DeciderInfo {
        DeciderInfo {
            kind: "ema_baseline".into(),
            model: None,
            prompt_version: "ema-baseline-v1".into(),
        }
    }

    async fn decide(&mut self, context: &Value) -> Result<DecisionReply> {
        let number = |pointer: &str| {
            context
                .pointer(pointer)
                .and_then(Value::as_f64)
                .with_context(|| format!("missing {pointer}"))
        };
        let (fast, slow) = (number("/indicators/ema_9")?, number("/indicators/ema_21")?);
        let exposure = number("/portfolio/exposure_pct")?;
        let max_order = number("/rules/max_order_quote")?;
        let proposal = if fast > slow && exposure == 0.0 {
            Proposal::Buy {
                quote_amount: max_order,
                reason: "EMA 9 is above EMA 21 and the book is flat.".into(),
            }
        } else if fast < slow && exposure > 0.0 {
            Proposal::Sell {
                fraction: 1.0,
                reason: "EMA 9 fell below EMA 21 while long.".into(),
            }
        } else {
            Proposal::Hold {
                reason: "No change in the EMA trend versus the current position.".into(),
            }
        };
        Ok(DecisionReply {
            proposal,
            usage: Usage::default(),
        })
    }
}
