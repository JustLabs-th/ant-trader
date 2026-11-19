import { number, quoteAsset } from './format';
import type { Execution } from './types';

export interface AccountView {
  symbol: string;
  equity: number;
  cash: number;
  startingCash: number;
  /** Base asset held; null while a run is in progress (the agent sees exposure only). */
  quantity: number | null;
  exposurePct: number;
  executions: Execution[];
  pending: string | null;
}

const tone = (value: number) =>
  value >= 0 ? 'text-emerald-600 dark:text-emerald-400' : 'text-rose-600 dark:text-rose-400';

function Row({
  label,
  value,
  className = '',
}: {
  label: string;
  value: string;
  className?: string;
}) {
  return (
    <div className="flex items-baseline justify-between gap-2 text-xs">
      <span className="text-muted-foreground">{label}</span>
      <span className={`tabular-nums ${className}`}>{value}</span>
    </div>
  );
}

export function AccountPanel({ view }: { view: AccountView | null }) {
  if (!view) {
    return (
      <section aria-label="Account" className="p-3 text-xs text-muted-foreground">
        <h2 className="mb-2 text-xs font-semibold tracking-wide text-foreground uppercase">
          Account
        </h2>
        Start the agent or open a run from History.
      </section>
    );
  }
  const quote = quoteAsset(view.symbol);
  const base = view.symbol.replace(new RegExp(`${quote}$`), '') || 'base';
  const pnl = view.equity - view.startingCash;
  const pct = view.startingCash ? (pnl / view.startingCash) * 100 : 0;
  const fills = view.executions.filter((e) => e.status === 'filled');
  const fees = fills.reduce((sum, fill) => sum + fill.fee, 0);
  return (
    <section aria-label="Account" className="flex flex-col gap-2 p-3">
      <div className="flex items-center justify-between">
        <h2 className="text-xs font-semibold tracking-wide uppercase">Account</h2>
        <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-600 dark:text-amber-400">
          PAPER
        </span>
      </div>
      <div>
        <p className="text-[11px] text-muted-foreground">Equity ({quote})</p>
        <p className="text-xl font-semibold tabular-nums">{number(view.equity)}</p>
        <p className={`text-xs tabular-nums ${tone(pnl)}`}>
          {pnl >= 0 ? '+' : '−'}
          {number(Math.abs(pnl))} ({pnl >= 0 ? '+' : '−'}
          {number(Math.abs(pct))}%)
        </p>
      </div>
      <div className="flex flex-col gap-1.5 border-t pt-2">
        <Row label="Available cash" value={number(view.cash)} />
        <Row
          label="Position"
          value={
            view.quantity === null
              ? `${number(view.exposurePct, 1)}% of equity`
              : `${number(view.quantity, 6)} ${base}`
          }
          className={
            (view.quantity ?? view.exposurePct) > 0 ? 'text-emerald-600 dark:text-emerald-400' : ''
          }
        />
        <Row label="Fills" value={String(fills.length)} />
        <Row label="Fees" value={number(fees)} />
        {view.pending && <Row label="Pending" value={view.pending} />}
      </div>
    </section>
  );
}
