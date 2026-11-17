// Turns a run into chat messages: the agent's decisions as it made them,
// then the user's questions and the agent's answers.
import type { Message } from '@/components/chat/chat-view';
import { date, number, quoteAsset } from './format';
import type { AgentStep, DeciderInfo, Execution, Snapshot } from './types';

export interface ChatTurn {
  id: string;
  question: string;
  answer: string;
  /** The tool the agent is using right now, while it answers. */
  activity?: string;
  running: boolean;
  error?: string;
}

export interface RunView {
  snapshot: Snapshot;
  decider: DeciderInfo;
  steps: AgentStep[];
  decisions: number;
  /** Present once the run has finished. */
  result?: {
    equity: number;
    startingCash: number;
    executions: Execution[];
    tokens: number;
  };
}

const assistant = (id: string, text: string, extra: Partial<Message> = {}): Message => ({
  id,
  role: 'assistant',
  text,
  files: [],
  ...extra,
});

export function deciderName(decider: DeciderInfo) {
  return decider.kind === 'ema_baseline' ? 'EMA baseline (offline)' : (decider.model ?? 'AI agent');
}

function describe(step: AgentStep, quote: string) {
  const when = date(step.closed_at_ms);
  const { proposal, outcome } = step;
  if (!proposal) {
    return `**No decision** · ${when}\n\n${outcome.result === 'error' ? outcome.message : ''}`;
  }
  const action =
    proposal.action === 'buy'
      ? `**BUY ${number(proposal.quote_amount)} ${quote}**`
      : proposal.action === 'sell'
        ? `**SELL ${number(proposal.fraction * 100, 0)}%**`
        : '**HOLD**';
  const result =
    outcome.result === 'order'
      ? outcome.reduced_by_risk_limit
        ? 'placed, reduced by a risk limit'
        : 'order placed'
      : outcome.result === 'rejected'
        ? `rejected: ${outcome.reason}`
        : '';
  return `${action}${result ? ` · ${result}` : ''} · ${when}\n\n${proposal.reason}`;
}

const isHold = (step: AgentStep) => step.proposal?.action === 'hold';

/** One message per buy, sell or failure; consecutive holds share one message. */
export function runMessages(run: RunView, turns: ChatTurn[]): Message[] {
  const quote = quoteAsset(run.snapshot.symbol);
  const messages: Message[] = [
    assistant(
      'start',
      `Trading **${run.snapshot.symbol} ${run.snapshot.interval}** on ${
        run.snapshot.source === 'binance_th' ? 'Binance TH candles' : 'demo candles'
      } with **${deciderName(run.decider)}**. ${run.decisions || '…'} decisions, paper only.`,
    ),
  ];
  for (let i = 0; i < run.steps.length; i++) {
    const step = run.steps[i];
    if (!isHold(step)) {
      messages.push(assistant(`step-${step.bar_index}`, describe(step, quote)));
      continue;
    }
    let j = i;
    while (j + 1 < run.steps.length && isHold(run.steps[j + 1])) j++;
    const last = run.steps[j];
    messages.push(
      assistant(
        `hold-${step.bar_index}`,
        j === i
          ? describe(step, quote)
          : `**HOLD × ${j - i + 1}** · ${date(step.closed_at_ms)} → ${date(last.closed_at_ms)}\n\n${last.proposal?.reason ?? ''}`,
      ),
    );
    i = j;
  }
  if (run.result) {
    const { equity, startingCash, executions, tokens } = run.result;
    const pnl = equity - startingCash;
    const fills = executions.filter((e) => e.status === 'filled').length;
    messages.push(
      assistant(
        'finish',
        `**Finished.** Equity ${number(equity)} ${quote} (${pnl >= 0 ? '+' : '−'}${number(
          Math.abs((pnl / (startingCash || 1)) * 100),
        )}%) · ${fills} fills${tokens ? ` · ${tokens.toLocaleString('en-US')} tokens` : ''}.\n\nAsk me why I made a decision, how the run went, or what to try next.`,
      ),
    );
  } else {
    messages.push(
      assistant('live', '', {
        running: true,
        activity: `Deciding ${run.steps.length + 1} of ${run.decisions || '…'}`,
        startedMs: Date.now(),
      }),
    );
  }
  for (const turn of turns) {
    messages.push({ id: `${turn.id}-q`, role: 'user', text: turn.question, files: [] });
    messages.push(
      assistant(`${turn.id}-a`, turn.error ? `${turn.answer}\n\n_${turn.error}_` : turn.answer, {
        running: turn.running,
        activity: turn.running ? (turn.activity ?? 'Thinking') : undefined,
      }),
    );
  }
  return messages;
}
