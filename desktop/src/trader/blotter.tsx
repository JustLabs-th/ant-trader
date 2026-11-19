import { useEffect, useRef } from 'react';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { date, number, quoteAsset } from './format';
import type { AgentStep, Execution, Outcome, RunEntry } from './types';

const up = 'text-emerald-600 dark:text-emerald-400';
const down = 'text-rose-600 dark:text-rose-400';

function result(outcome: Outcome) {
  switch (outcome.result) {
    case 'hold':
      return { text: 'Hold', className: 'text-muted-foreground' };
    case 'order':
      return outcome.reduced_by_risk_limit
        ? { text: 'Placed (reduced)', className: 'text-amber-600 dark:text-amber-400' }
        : { text: 'Placed', className: up };
    case 'rejected':
      return { text: 'Rejected', className: down };
    case 'error':
      return { text: 'Error', className: down };
  }
}

function Empty({ children }: { children: string }) {
  return <p className="p-4 text-xs text-muted-foreground">{children}</p>;
}

/** The agent's decision log, newest first. Clicking a row marks its candle on the chart. */
export function DecisionsTable({
  steps,
  symbol,
  selected,
  onSelect,
  hideHolds,
}: {
  steps: AgentStep[];
  symbol: string;
  selected: number | null;
  onSelect: (closedAtMs: number) => void;
  hideHolds: boolean;
}) {
  const quote = quoteAsset(symbol);
  const rows = [...steps].reverse().filter((s) => !hideHolds || s.proposal?.action !== 'hold');
  const top = useRef<HTMLTableRowElement>(null);
  useEffect(() => {
    top.current?.scrollIntoView({ block: 'nearest' });
  }, [steps.length]);
  if (!rows.length)
    return (
      <Empty>
        {steps.length ? 'Only holds so far.' : 'Decisions appear here as the agent makes them.'}
      </Empty>
    );
  return (
    <Table className="text-xs">
      <TableHeader className="sticky top-0 z-10 bg-background">
        <TableRow>
          <TableHead className="w-32">Time (UTC)</TableHead>
          <TableHead className="w-16">Side</TableHead>
          <TableHead className="w-32 text-right">Size</TableHead>
          <TableHead className="w-32">Engine</TableHead>
          <TableHead>Reason</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((step, index) => {
          const p = step.proposal;
          const r = result(step.outcome);
          const reason =
            step.outcome.result === 'rejected'
              ? `${p?.reason ?? ''} — ${step.outcome.reason}`
              : step.outcome.result === 'error'
                ? step.outcome.message
                : (p?.reason ?? '');
          return (
            <TableRow
              key={step.bar_index}
              ref={index === 0 ? top : undefined}
              data-state={selected === step.closed_at_ms ? 'selected' : undefined}
              className="cursor-pointer"
              onClick={() => onSelect(step.closed_at_ms)}
            >
              <TableCell className="tabular-nums">{date(step.closed_at_ms)}</TableCell>
              <TableCell
                className={`font-medium ${p?.action === 'buy' ? up : p?.action === 'sell' ? down : 'text-muted-foreground'}`}
              >
                {p ? p.action.toUpperCase() : '—'}
              </TableCell>
              <TableCell className="text-right tabular-nums">
                {p?.action === 'buy'
                  ? `${number(p.quote_amount)} ${quote}`
                  : p?.action === 'sell'
                    ? `${number(p.fraction * 100, 0)}%`
                    : '—'}
              </TableCell>
              <TableCell className={r.className}>{r.text}</TableCell>
              <TableCell className="max-w-0 truncate text-muted-foreground" title={reason}>
                {reason}
              </TableCell>
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}

export function FillsTable({ executions, symbol }: { executions: Execution[]; symbol: string }) {
  const quote = quoteAsset(symbol);
  if (!executions.length) return <Empty>No fills yet. They appear when a run finishes.</Empty>;
  return (
    <Table className="text-xs">
      <TableHeader className="sticky top-0 z-10 bg-background">
        <TableRow>
          <TableHead>Filled (UTC)</TableHead>
          <TableHead>Side</TableHead>
          <TableHead className="text-right">Price</TableHead>
          <TableHead className="text-right">Quantity</TableHead>
          <TableHead className="text-right">Value ({quote})</TableHead>
          <TableHead className="text-right">Fee</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {[...executions].reverse().map((e) =>
          e.status === 'filled' ? (
            <TableRow key={`${e.signal_at_ms}-${e.side}`}>
              <TableCell className="tabular-nums">{date(e.fill_candle_closed_at_ms)}</TableCell>
              <TableCell className={`font-medium ${e.side === 'buy' ? up : down}`}>
                {e.side.toUpperCase()}
              </TableCell>
              <TableCell className="text-right tabular-nums">{number(e.price)}</TableCell>
              <TableCell className="text-right tabular-nums">{number(e.quantity, 6)}</TableCell>
              <TableCell className="text-right tabular-nums">
                {number(e.price * e.quantity)}
              </TableCell>
              <TableCell className="text-right tabular-nums">{number(e.fee, 4)}</TableCell>
            </TableRow>
          ) : (
            <TableRow key={`${e.signal_at_ms}-cash`}>
              <TableCell className="tabular-nums">{date(e.signal_at_ms)}</TableCell>
              <TableCell className={down}>REJECTED</TableCell>
              <TableCell colSpan={4} className="text-muted-foreground">
                Insufficient cash: needed {number(e.required)}, had {number(e.available)}
              </TableCell>
            </TableRow>
          ),
        )}
      </TableBody>
    </Table>
  );
}

export function HistoryTable({
  runs,
  activeId,
  onOpen,
}: {
  runs: RunEntry[];
  activeId: string | null;
  onOpen: (id: string) => void;
}) {
  if (!runs.length) return <Empty>Finished runs are saved here.</Empty>;
  return (
    <Table className="text-xs">
      <TableHeader className="sticky top-0 z-10 bg-background">
        <TableRow>
          <TableHead>Saved</TableHead>
          <TableHead>Market</TableHead>
          <TableHead>Decider</TableHead>
          <TableHead className="text-right">Decisions</TableHead>
          <TableHead className="text-right">Equity</TableHead>
          <TableHead className="text-right">P&L</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {runs.map((run) => {
          const pnl = run.starting_cash ? (run.equity / run.starting_cash - 1) * 100 : 0;
          return (
            <TableRow
              key={run.id}
              data-state={run.id === activeId ? 'selected' : undefined}
              className="cursor-pointer"
              onClick={() => onOpen(run.id)}
            >
              <TableCell className="tabular-nums">
                {new Date(run.saved_ms).toLocaleString('en-GB', {
                  day: '2-digit',
                  month: 'short',
                  hour: '2-digit',
                  minute: '2-digit',
                })}
              </TableCell>
              <TableCell>
                {run.symbol} {run.interval}
                <span className="ml-1 text-muted-foreground">
                  {run.source === 'binance_th' ? 'Binance TH' : 'demo'}
                </span>
              </TableCell>
              <TableCell>
                {run.decider === 'ema_baseline' ? 'EMA baseline' : (run.model ?? 'AI model')}
              </TableCell>
              <TableCell className="text-right tabular-nums">{run.decisions}</TableCell>
              <TableCell className="text-right tabular-nums">{number(run.equity)}</TableCell>
              <TableCell className={`text-right tabular-nums ${pnl >= 0 ? up : down}`}>
                {pnl >= 0 ? '+' : '−'}
                {number(Math.abs(pnl))}%
              </TableCell>
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}
