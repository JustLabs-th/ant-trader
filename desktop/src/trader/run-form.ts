import type { AgentRequest } from './types';

export const INTERVALS = [
  '1m',
  '3m',
  '5m',
  '15m',
  '30m',
  '1h',
  '2h',
  '4h',
  '6h',
  '8h',
  '12h',
  '1d',
  '3d',
  '1w',
  '1M',
];

/** What the agent panel edits; `toRequest` turns it into the engine's request. */
export interface RunForm {
  source: AgentRequest['source'];
  symbol: string;
  interval: string;
  limit: number;
  decider: AgentRequest['decider'];
  model: string;
  startingCash: number;
  maxOrder: number;
  maxPositionPct: number;
  warmup: number;
  window: number;
  anonymize: boolean;
  feeBps: number;
  slippageBps: number;
}

export const defaultForm: RunForm = {
  source: 'synthetic',
  symbol: 'BTCUSDT',
  interval: '15m',
  limit: 60,
  decider: 'llm',
  model: '',
  startingCash: 10_000,
  maxOrder: 2_000,
  maxPositionPct: 50,
  warmup: 20,
  window: 30,
  anonymize: true,
  feeBps: 10,
  slippageBps: 5,
};

export function toRequest(form: RunForm): AgentRequest {
  const demo = form.source === 'synthetic';
  return {
    source: form.source,
    symbol: demo ? 'BTCUSDT' : form.symbol,
    interval: demo ? '15m' : form.interval,
    limit: form.limit,
    decider: form.decider,
    model: form.model.trim() || null,
    config: {
      warmup: form.warmup,
      window: form.window,
      anonymize: form.anonymize,
      starting_cash: form.startingCash,
      risk: {
        max_order_quote: form.maxOrder,
        min_order_quote: Math.min(10, form.maxOrder),
        max_position_fraction: form.maxPositionPct / 100,
      },
      fee_bps: form.feeBps,
      slippage_bps: form.slippageBps,
    },
  };
}

export function formProblem(form: RunForm) {
  if (form.limit <= form.warmup) return 'Choose more candles than warmup bars.';
  if (form.window < 2) return 'Context needs at least 2 bars.';
  if (form.maxPositionPct <= 0 || form.maxPositionPct > 100) return 'Max position must be 1–100%.';
  if (form.source === 'binance_th' && !/^[A-Z0-9]{1,32}$/.test(form.symbol))
    return 'Use letters and digits for the pair, e.g. BTCUSDT.';
  return '';
}
