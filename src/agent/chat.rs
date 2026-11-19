//! Talking to the agent about a finished run. An Ant Core agent answers
//! questions using read-only tools over the run's journal, so every claim it
//! makes can come from the recorded data.

use std::sync::Arc;

use ant_core::{
    tools::parse_input, Agent, AgentConfig, AgentEvent, CancellationToken, Message, ModelClient,
    Tool, ToolContext, ToolError, ToolRegistry,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

pub const CHAT_PROMPT_VERSION: &str = "run-chat-v1";

const SYSTEM_PROMPT: &str = "\
You are the trading agent's analyst inside Ant Trader, a paper-trading workspace. The user is \
looking at one completed (or cancelled) historical run in which an agent, or an offline EMA rule, \
decided buy, sell or hold on each closed candle. No real orders were ever placed.

Answer questions about that run: why a decision was made, how the portfolio developed, what went \
well or badly, how the risk limits affected orders, and what to try next. Use the tools to look \
things up; never guess numbers. Times are UTC. Refer to a decision by its candle time and bar index.

The decider saw anonymized data when `anonymize` is true (prices rebased to 100, no dates or \
symbol); the tools return real prices. Orders fill at the next candle's open.

Be concise. Use short paragraphs or a small table. Answer in the user's language. Do not give \
personalized financial advice; this is a simulation for understanding a strategy.";

/// A conversation about one run. Keep it alive to ask follow-up questions.
pub struct RunChat {
    agent: Agent,
}

/// What a chat turn reports while it runs.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    Delta { text: String },
    Tool { name: String, summary: String },
    Done { text: String },
}

impl RunChat {
    /// `journal` is an agent or replay journal as saved to disk.
    pub fn new(client: Arc<dyn ModelClient>, model: impl Into<String>, journal: Value) -> Self {
        let journal = Arc::new(journal);
        let mut tools = ToolRegistry::new();
        tools.register(RunSummary(journal.clone()));
        tools.register(Decisions(journal.clone()));
        tools.register(DecisionContext(journal.clone()));
        tools.register(Candles(journal));
        let cwd = std::env::temp_dir();
        let mut config = AgentConfig::new(model, &cwd);
        config.system_prompt = SYSTEM_PROMPT.to_owned();
        config.max_tokens = 4_096;
        config.max_steps = 12;
        let agent = Agent::new(
            client,
            tools,
            Arc::new(super::llm::NoPrompts),
            ToolContext::new(cwd),
            config,
        );
        Self { agent }
    }

    pub fn history(&self) -> &[Message] {
        self.agent.history()
    }

    pub fn set_history(&mut self, history: Vec<Message>) {
        self.agent.set_history(history);
    }

    /// Ask one question; `on_event` receives the answer as it streams.
    pub async fn ask(
        &mut self,
        question: &str,
        on_event: &mut (dyn FnMut(ChatEvent) + Send),
        cancel: &CancellationToken,
    ) -> Result<String> {
        let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let outcome = {
            let turn = self.agent.run_turn(question, &events, cancel);
            tokio::pin!(turn);
            loop {
                tokio::select! {
                    outcome = &mut turn => break outcome,
                    Some(event) = receiver.recv() => forward(event, on_event),
                }
            }
        };
        while let Ok(event) = receiver.try_recv() {
            forward(event, on_event);
        }
        outcome.map_err(|e| anyhow!(ant_core::error_chain(&e)))?;
        let text = self.agent.last_reply().unwrap_or_default();
        on_event(ChatEvent::Done { text: text.clone() });
        Ok(text)
    }
}

fn forward(event: AgentEvent, on_event: &mut (dyn FnMut(ChatEvent) + Send)) {
    match event {
        AgentEvent::TextDelta { text } => on_event(ChatEvent::Delta { text }),
        AgentEvent::ToolCallStarted { name, summary, .. } => {
            on_event(ChatEvent::Tool { name, summary });
        }
        _ => {}
    }
}

fn steps(journal: &Value) -> &[Value] {
    journal
        .pointer("/run/steps")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn candles(journal: &Value) -> &[Value] {
    journal
        .pointer("/snapshot/candles")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// `YYYY-MM-DD HH:MM` in UTC, so the model can quote times without converting.
pub fn utc(ms: u64) -> String {
    let secs = ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let minutes = secs % 86_400 / 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}

fn time_of(value: &Value) -> Value {
    value.as_u64().map_or(Value::Null, |ms| json!(utc(ms)))
}

/// A decision without the bulky context, plus the portfolio it saw.
fn brief(step: &Value) -> Value {
    json!({
        "bar_index": step["bar_index"],
        "closed_at_utc": time_of(&step["closed_at_ms"]),
        "proposal": step["proposal"],
        "outcome": step["outcome"],
        "portfolio_before": step.pointer("/context/portfolio"),
        "indicators": step.pointer("/context/indicators"),
    })
}

fn text(value: &Value) -> Result<String, ToolError> {
    serde_json::to_string(value).map_err(|e| ToolError::Failed(e.to_string()))
}

macro_rules! read_only_tool {
    ($name:ident, $tool:literal, $description:literal, $schema:expr) => {
        struct $name(Arc<Value>);

        impl $name {
            const NAME: &'static str = $tool;
        }

        #[async_trait]
        impl Tool for $name {
            fn name(&self) -> &'static str {
                Self::NAME
            }
            fn description(&self) -> &'static str {
                $description
            }
            fn input_schema(&self) -> Value {
                $schema
            }
            fn operations(
                &self,
                _input: &Value,
                _ctx: &ToolContext,
            ) -> Vec<ant_core::policy::Operation> {
                Vec::new() // reads the in-memory journal only
            }
            fn is_read_only(&self) -> bool {
                true
            }
            fn summarize(&self, input: &Value) -> String {
                input.to_string()
            }
            async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<String, ToolError> {
                self.run(input)
            }
        }
    };
}

read_only_tool!(
    RunSummary,
    "run_summary",
    "The run's settings, decider, market, final portfolio, P&L, decision counts and all fills.",
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
);

impl RunSummary {
    fn run(&self, _input: Value) -> Result<String, ToolError> {
        let j = &*self.0;
        let run = &j["run"];
        let start = run
            .pointer("/config/starting_cash")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let equity = run["equity"].as_f64().unwrap_or(0.0);
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        for step in steps(j) {
            let action = step
                .pointer("/proposal/action")
                .and_then(Value::as_str)
                .unwrap_or("none");
            let result = step
                .pointer("/outcome/result")
                .and_then(Value::as_str)
                .unwrap_or("?");
            *counts.entry(format!("{action} → {result}")).or_default() += 1;
        }
        let candles = candles(j);
        text(&json!({
            "market": {
                "source": j.pointer("/snapshot/source"),
                "symbol": j.pointer("/snapshot/symbol"),
                "interval": j.pointer("/snapshot/interval"),
                "candles": candles.len(),
                "first_close": candles.first().map(|c| &c["close"]),
                "last_close": candles.last().map(|c| &c["close"]),
            },
            "decider": run["decider"],
            "config": run["config"],
            "decisions": steps(j).len(),
            "decision_counts": counts,
            "executions": run["executions"].as_array().map(|rows| rows.iter().map(|e| {
                let mut e = e.clone();
                for key in ["signal_at_ms", "fill_candle_closed_at_ms"] {
                    if let Some(ms) = e.get(key).and_then(Value::as_u64) {
                        e[key.replace("_ms", "_utc")] = json!(utc(ms));
                    }
                }
                e
            }).collect::<Vec<_>>()),
            "pending_order": run["pending_order"],
            "final": {
                "cash": run["cash"],
                "quantity": run["quantity"],
                "equity": equity,
                "pnl": equity - start,
                "pnl_pct": if start > 0.0 { (equity / start - 1.0) * 100.0 } else { 0.0 },
            },
            "usage": run["usage"],
        }))
    }
}

#[derive(Deserialize)]
struct DecisionQuery {
    from_bar: Option<u64>,
    to_bar: Option<u64>,
    /// buy, sell, hold or none (no decision because of an error)
    action: Option<String>,
    limit: Option<usize>,
}

read_only_tool!(
    Decisions,
    "get_decisions",
    "Decisions with their proposal, reason, engine outcome, the portfolio and indicators the \
     decider saw. Filter by bar range and action. At most 50 per call.",
    json!({
        "type": "object",
        "properties": {
            "from_bar": { "type": "integer", "minimum": 0 },
            "to_bar": { "type": "integer", "minimum": 0 },
            "action": { "type": "string", "enum": ["buy", "sell", "hold", "none"] },
            "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
        },
        "additionalProperties": false
    })
);

impl Decisions {
    fn run(&self, input: Value) -> Result<String, ToolError> {
        let q: DecisionQuery = parse_input(Self::NAME, input)?;
        let limit = q.limit.unwrap_or(20).clamp(1, 50);
        let matching: Vec<Value> = steps(&self.0)
            .iter()
            .filter(|s| {
                let bar = s["bar_index"].as_u64().unwrap_or(0);
                let action = s
                    .pointer("/proposal/action")
                    .and_then(Value::as_str)
                    .unwrap_or("none");
                q.from_bar.is_none_or(|f| bar >= f)
                    && q.to_bar.is_none_or(|t| bar <= t)
                    && q.action.as_deref().is_none_or(|a| a == action)
            })
            .map(brief)
            .collect();
        let total = matching.len();
        text(&json!({
            "total_matching": total,
            "returned": total.min(limit),
            "decisions": matching.into_iter().take(limit).collect::<Vec<_>>(),
        }))
    }
}

#[derive(Deserialize)]
struct BarInput {
    bar_index: u64,
}

read_only_tool!(
    DecisionContext,
    "get_decision_context",
    "The exact context the decider was shown for one decision, by bar index.",
    json!({
        "type": "object",
        "properties": { "bar_index": { "type": "integer", "minimum": 0 } },
        "required": ["bar_index"],
        "additionalProperties": false
    })
);

impl DecisionContext {
    fn run(&self, input: Value) -> Result<String, ToolError> {
        let q: BarInput = parse_input(Self::NAME, input)?;
        let step = steps(&self.0)
            .iter()
            .find(|s| s["bar_index"].as_u64() == Some(q.bar_index))
            .ok_or_else(|| ToolError::Failed(format!("no decision at bar {}", q.bar_index)))?;
        text(&step["context"])
    }
}

#[derive(Deserialize)]
struct CandleRange {
    from_bar: u64,
    to_bar: u64,
}

read_only_tool!(
    Candles,
    "get_candles",
    "Real OHLCV candles by bar index range (inclusive, at most 200), with close times in ms.",
    json!({
        "type": "object",
        "properties": {
            "from_bar": { "type": "integer", "minimum": 0 },
            "to_bar": { "type": "integer", "minimum": 0 }
        },
        "required": ["from_bar", "to_bar"],
        "additionalProperties": false
    })
);

impl Candles {
    fn run(&self, input: Value) -> Result<String, ToolError> {
        let q: CandleRange = parse_input(Self::NAME, input)?;
        let all = candles(&self.0);
        let from = usize::try_from(q.from_bar)
            .unwrap_or(usize::MAX)
            .min(all.len());
        let to = usize::try_from(q.to_bar)
            .unwrap_or(usize::MAX)
            .min(all.len().saturating_sub(1));
        if from > to {
            return Err(ToolError::Failed(format!(
                "the run has bars 0–{}",
                all.len().saturating_sub(1)
            )));
        }
        let to = to.min(from + 199);
        let rows: Vec<Value> = all[from..=to]
            .iter()
            .enumerate()
            .map(|(i, c)| {
                json!({
                    "bar_index": from + i,
                    "closed_at_utc": time_of(&c["closed_at_ms"]),
                    "open": c["open"], "high": c["high"], "low": c["low"],
                    "close": c["close"], "volume": c["volume"],
                })
            })
            .collect();
        text(&json!(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ant_core::llm::mock::{text_response, tool_response, ScriptedClient};

    fn journal() -> Value {
        json!({
            "snapshot": { "source": "synthetic", "symbol": "BTCUSDT", "interval": "15m",
                "candles": [
                    {"closed_at_ms": 1, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 3.0},
                    {"closed_at_ms": 2, "open": 1.5, "high": 2.5, "low": 1.0, "close": 2.0, "volume": 4.0}
                ] },
            "run": {
                "decider": {"kind": "ema_baseline"},
                "config": {"starting_cash": 100.0},
                "steps": [
                    {"bar_index": 0, "closed_at_ms": 1, "context": {"portfolio": {"cash": 100.0}},
                     "proposal": {"action": "buy", "quote_amount": 50.0, "reason": "trend up"},
                     "outcome": {"result": "order"}},
                    {"bar_index": 1, "closed_at_ms": 2, "context": {},
                     "proposal": {"action": "hold", "reason": "wait"}, "outcome": {"result": "hold"}}
                ],
                "executions": [], "pending_order": null, "cash": 50.0, "quantity": 0.0, "equity": 110.0
            }
        })
    }

    #[test]
    fn utc_times_are_readable() {
        assert_eq!(utc(0), "1970-01-01 00:00");
        assert_eq!(utc(1_794_806_099_999), "2026-11-16 05:14");
        assert_eq!(utc(951_782_400_000), "2000-02-29 00:00");
    }

    #[test]
    fn tools_read_the_journal() {
        let j = Arc::new(journal());
        let summary: Value =
            serde_json::from_str(&RunSummary(j.clone()).run(json!({})).unwrap()).unwrap();
        assert_eq!(summary["final"]["pnl"], 10.0);
        assert_eq!(summary["decision_counts"]["buy → order"], 1);

        let buys: Value =
            serde_json::from_str(&Decisions(j.clone()).run(json!({"action": "buy"})).unwrap())
                .unwrap();
        assert_eq!(buys["total_matching"], 1);
        assert_eq!(buys["decisions"][0]["proposal"]["reason"], "trend up");
        assert!(buys["decisions"][0].get("context").is_none());

        let rows: Value = serde_json::from_str(
            &Candles(j.clone())
                .run(json!({"from_bar": 1, "to_bar": 9}))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert!(DecisionContext(j).run(json!({"bar_index": 7})).is_err());
    }

    #[tokio::test]
    async fn answers_stream_and_follow_ups_keep_history() {
        let client = Arc::new(ScriptedClient::new([
            tool_response("t1", "run_summary", json!({})),
            text_response("Up 10%."),
            text_response("Because of the buy at bar 0."),
        ]));
        let mut chat = RunChat::new(client.clone(), "test", journal());
        let mut seen = Vec::new();
        let answer = chat
            .ask(
                "How did it go?",
                &mut |e| seen.push(e),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(answer, "Up 10%.");
        assert!(seen
            .iter()
            .any(|e| matches!(e, ChatEvent::Tool { name, .. } if name == "run_summary")));
        assert!(matches!(seen.last(), Some(ChatEvent::Done { .. })));

        chat.ask("Why?", &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap();
        // The follow-up request carries the earlier question and answer.
        let last = client.requests().pop().unwrap();
        assert!(last.len() >= 5);
        assert_eq!(chat.history().len(), last.len() + 1);
    }
}
