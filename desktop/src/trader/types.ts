export type Side = 'buy' | 'sell';
export interface Candle {
  opened_at_ms: number;
  closed_at_ms: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}
export type Execution =
  | {
      status: 'filled';
      side: Side;
      signal_at_ms: number;
      fill_candle_closed_at_ms: number;
      price: number;
      quantity: number;
      fee: number;
    }
  | { status: 'insufficient_cash'; signal_at_ms: number; available: number; required: number };
export interface Snapshot {
  source: string;
  symbol: string;
  interval: string;
  as_of_ms: number;
  candles: Candle[];
}
export interface AgentSettings {
  warmup: number;
  window: number;
  anonymize: boolean;
  starting_cash: number;
  risk: { max_order_quote: number; min_order_quote: number; max_position_fraction: number };
  fee_bps: number;
  slippage_bps: number;
}
export interface AgentRequest {
  source: 'synthetic' | 'binance_th';
  symbol: string;
  interval: string;
  limit: number;
  decider: 'llm' | 'baseline';
  model: string | null;
  config: AgentSettings;
}
export type Proposal =
  | { action: 'buy'; quote_amount: number; reason: string }
  | { action: 'sell'; fraction: number; reason: string }
  | { action: 'hold'; reason: string };
export type Order = { side: 'buy'; quote_amount: number } | { side: 'sell'; quantity: number };
export type Outcome =
  | { result: 'hold' }
  | { result: 'order'; order: Order; reduced_by_risk_limit: boolean }
  | { result: 'rejected'; reason: string }
  | { result: 'error'; message: string };
export interface Usage {
  input_tokens: number;
  output_tokens: number;
  cache_creation_input_tokens: number;
  cache_read_input_tokens: number;
}
export interface AgentStep {
  bar_index: number;
  closed_at_ms: number;
  /** Exactly what the decider was shown. */
  context: {
    portfolio?: { cash: number; equity: number; exposure_pct: number };
    [key: string]: unknown;
  };
  proposal: Proposal | null;
  outcome: Outcome;
  usage: Usage;
}
export interface DeciderInfo {
  kind: 'ant_core_llm' | 'ema_baseline' | string;
  model: string | null;
  prompt_version: string;
}
export interface AgentJournal {
  schema_version: number;
  kind: 'agent';
  snapshot: Snapshot;
  run: {
    decider: DeciderInfo;
    config: AgentSettings;
    steps: AgentStep[];
    executions: Execution[];
    pending_order: [Order, number] | null;
    cash: number;
    quantity: number;
    equity: number;
    usage: Usage;
  };
}
export type AgentProgress =
  | { type: 'started'; snapshot: Snapshot; decisions: number; decider: DeciderInfo }
  | { type: 'step'; step: AgentStep }
  | { type: 'finished'; journal: AgentJournal; run_id: string | null };

/** A saved run in the history. */
export interface RunEntry {
  id: string;
  source: string;
  symbol: string;
  interval: string;
  decider: string;
  model: string | null;
  decisions: number;
  starting_cash: number;
  equity: number;
  saved_ms: number;
}

export type ChatEvent =
  | { type: 'delta'; text: string }
  | { type: 'tool'; name: string; summary: string }
  | { type: 'done'; text: string };
