//! A [`Decider`] backed by an Ant Core agent. Each candle is a fresh,
//! single-turn conversation whose only tool is `submit_decision`; memory of
//! earlier candles comes from the engine's context, so every request is
//! fully described by what the journal records.

use std::sync::{Arc, Mutex, PoisonError};

use ant_core::{
    tools::parse_input, Agent, AgentConfig, CancellationToken, ModelClient, PermissionDecision,
    PermissionHandler, PermissionRequest, Tool, ToolContext, ToolError, ToolRegistry,
};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Decider, DeciderInfo, DecisionReply, Proposal};

pub const PROMPT_VERSION: &str = "agent-trader-v1";
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";

const SYSTEM_PROMPT: &str = "\
You are a disciplined spot trader running a paper-trading simulation for one trading pair. \
No real orders are placed.

On each message you receive the state at the close of the latest candle as JSON: recent candles \
(oldest first, the last row is the candle that just closed), indicators computed from them, your \
paper portfolio, the engine's rules and limits, and your own recent decisions with their results.

Decide exactly one action for this candle and call `submit_decision` exactly once:
- buy: `quote_amount` is how much quote currency to spend. Fees are added on top.
- sell: `fraction` is the share of the open position to sell, from 0 (exclusive) to 1.
- hold: do nothing.

Rules:
- Use only the data in the message. Never assume what happens after the latest candle.
- Long only: you cannot sell more than you hold or go short.
- Orders fill at the next candle's open with slippage and fees, so small edges lose money.
- The engine enforces the limits in `rules`: an oversized buy is reduced, an invalid order is \
rejected and counts as hold.
- Holding is a valid decision. Trade only when the data gives you a reason.
- Give a concise `reason` (one or two sentences) that names the evidence you used.

After calling the tool, reply with nothing more than a one-line acknowledgement.";

/// The model client from Ant Core settings (`~/.ant/settings.json`, a provider
/// set up in the Ant app), the system credential store or `ANTHROPIC_API_KEY`,
/// resolved as the Ant CLI does. Returns the model to use as well.
pub fn client_from_ant_settings(model: Option<String>) -> Result<(Arc<dyn ModelClient>, String)> {
    let user = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .map(|home| home.join(".ant").join("settings.json"));
    let settings = ant_core::load_settings_files(user.as_deref(), &[])
        .context("could not read Ant settings")?;
    let chosen = ant_core::default_client(&settings)
        .context("no model credentials; set ANTHROPIC_API_KEY or configure a provider in Ant")?;
    let model = model
        .filter(|m| !m.trim().is_empty())
        .or(chosen.model)
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned());
    Ok((chosen.client, model))
}

/// Ant Core agent with a single `submit_decision` tool and no file, shell or
/// network tools.
pub struct LlmDecider {
    agent: Agent,
    slot: Arc<Mutex<Option<Proposal>>>,
    model: String,
}

impl LlmDecider {
    pub fn new(client: Arc<dyn ModelClient>, model: impl Into<String>) -> Self {
        let model = model.into();
        let slot = Arc::new(Mutex::new(None));
        let mut tools = ToolRegistry::new();
        tools.register(SubmitDecision { slot: slot.clone() });
        // The tool has no side effects, so the permission handler is never
        // consulted; refuse anything that would need it.
        let cwd = std::env::temp_dir();
        let mut config = AgentConfig::new(model.clone(), &cwd);
        config.system_prompt = SYSTEM_PROMPT.to_owned();
        config.max_tokens = 2_048;
        config.max_steps = 3;
        let agent = Agent::new(
            client,
            tools,
            Arc::new(NoPrompts),
            ToolContext::new(cwd),
            config,
        );
        Self { agent, slot, model }
    }
}

#[async_trait]
impl Decider for LlmDecider {
    fn info(&self) -> DeciderInfo {
        DeciderInfo {
            kind: "ant_core_llm".into(),
            model: Some(self.model.clone()),
            prompt_version: PROMPT_VERSION.into(),
        }
    }

    async fn decide(&mut self, context: &Value) -> Result<DecisionReply> {
        self.agent.clear();
        *lock(&self.slot) = None;
        let message = serde_json::to_string(context).context("could not encode context")?;
        let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let outcome = self
            .agent
            .run_turn(&message, &events, &CancellationToken::new())
            .await;
        let usage = self.agent.total_usage();
        outcome.map_err(|e| anyhow!(ant_core::error_chain(&e)))?;
        let proposal = lock(&self.slot)
            .take()
            .ok_or_else(|| anyhow!("the model ended its turn without calling submit_decision"))?;
        Ok(DecisionReply { proposal, usage })
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct NoPrompts;

#[async_trait]
impl PermissionHandler for NoPrompts {
    async fn decide(&self, _request: &PermissionRequest) -> PermissionDecision {
        PermissionDecision::Unavailable
    }
}

struct SubmitDecision {
    slot: Arc<Mutex<Option<Proposal>>>,
}

const MAX_REASON_CHARS: usize = 1_000;

#[async_trait]
impl Tool for SubmitDecision {
    fn name(&self) -> &'static str {
        "submit_decision"
    }

    fn description(&self) -> &'static str {
        "Submit this candle's trading decision: buy (quote_amount), sell (fraction of the \
         position) or hold. Call exactly once per message."
    }

    fn input_schema(&self) -> Value {
        // Flat object: the API requires `"type": "object"` at the top level,
        // which a tagged-enum schema (`oneOf`) would not have.
        json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["buy", "sell", "hold"] },
                "quote_amount": {
                    "type": "number",
                    "description": "buy only: quote currency to spend, before fees"
                },
                "fraction": {
                    "type": "number",
                    "description": "sell only: share of the open position to sell, in (0, 1]"
                },
                "reason": {
                    "type": "string",
                    "description": "one or two sentences naming the evidence used"
                }
            },
            "required": ["action", "reason"],
            "additionalProperties": false
        })
    }

    fn operations(&self, _input: &Value, _ctx: &ToolContext) -> Vec<ant_core::policy::Operation> {
        Vec::new() // records the decision in memory only
    }

    fn summarize(&self, input: &Value) -> String {
        input
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_owned()
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<String, ToolError> {
        let proposal: Proposal = parse_input("submit_decision", input)?;
        let invalid = |message: &str| ToolError::InvalidInput {
            tool: "submit_decision",
            message: message.to_owned(),
        };
        if proposal.reason().trim().is_empty() {
            return Err(invalid("give a reason"));
        }
        if proposal.reason().chars().count() > MAX_REASON_CHARS {
            return Err(invalid("keep the reason under 1000 characters"));
        }
        let mut slot = lock(&self.slot);
        if slot.is_some() {
            return Err(invalid("a decision was already submitted for this candle"));
        }
        *slot = Some(proposal);
        Ok("Decision recorded. It will be checked against the risk limits.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ant_core::llm::mock::{text_response, tool_response, ScriptedClient};

    #[tokio::test]
    async fn submit_decision_reaches_the_engine_and_each_candle_starts_fresh() {
        let client = Arc::new(ScriptedClient::new([
            tool_response(
                "t1",
                "submit_decision",
                json!({"action": "buy", "quote_amount": 500.0, "reason": "uptrend"}),
            ),
            text_response("Done."),
            tool_response(
                "t2",
                "submit_decision",
                json!({"action": "hold", "reason": "wait"}),
            ),
            text_response("Done."),
        ]));
        let mut decider = LlmDecider::new(client.clone(), "test-model");

        let first = decider.decide(&json!({"bar": 1})).await.unwrap();
        assert_eq!(
            first.proposal,
            Proposal::Buy {
                quote_amount: 500.0,
                reason: "uptrend".into()
            }
        );
        let second = decider.decide(&json!({"bar": 2})).await.unwrap();
        assert!(matches!(second.proposal, Proposal::Hold { .. }));

        // The second candle's first request carries only its own context.
        let requests = client.requests();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[2].len(), 1);
        assert_eq!(requests[2][0].text(), r#"{"bar":2}"#);
    }

    #[tokio::test]
    async fn a_turn_without_a_decision_is_an_error() {
        let client = Arc::new(ScriptedClient::new([text_response(
            "I think we should buy.",
        )]));
        let mut decider = LlmDecider::new(client, "test-model");
        let error = decider.decide(&json!({})).await.err().unwrap();
        assert!(error
            .to_string()
            .contains("without calling submit_decision"));
    }

    #[tokio::test]
    async fn a_second_decision_in_one_turn_is_refused() {
        let client = Arc::new(ScriptedClient::new([
            tool_response(
                "t1",
                "submit_decision",
                json!({"action": "hold", "reason": "flat"}),
            ),
            tool_response(
                "t2",
                "submit_decision",
                json!({"action": "sell", "fraction": 1.0, "reason": "changed my mind"}),
            ),
            text_response("ok"),
        ]));
        let mut decider = LlmDecider::new(client.clone(), "test-model");
        let reply = decider.decide(&json!({})).await.unwrap();
        assert!(matches!(reply.proposal, Proposal::Hold { .. }));
        let last = client.requests().pop().unwrap();
        assert!(serde_json::to_string(&last)
            .unwrap()
            .contains("already submitted"));
    }
}
