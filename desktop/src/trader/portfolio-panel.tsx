import { X } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { ScrollArea } from '@/components/ui/scroll-area';
import { date, number, quoteAsset } from './format';
import type { AgentSettings, Execution } from './types';

export interface PortfolioView {
  symbol: string;
  equity: number | null;
  cash: number | null;
  startingCash: number;
  /** Base asset held; unknown while a run is in progress. */
  quantity: number | null;
  exposurePct: number;
  executions: Execution[];
  pending: string | null;
  config: AgentSettings;
  live: boolean;
}

function Row({ label, value, tone }: { label: string; value: string; tone?: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3 py-1 text-sm">
      <span className="text-muted-foreground">{label}</span>
      <span className={`tabular-nums ${tone ?? ''}`}>{value}</span>
    </div>
  );
}

export function PortfolioPanel({
  view,
  width,
  onClose,
}: {
  view: PortfolioView;
  width: number;
  onClose: () => void;
}) {
  const quote = quoteAsset(view.symbol);
  const base = view.symbol.replace(new RegExp(`${quote}$`), '') || 'base';
  const pnl = view.equity === null ? null : view.equity - view.startingCash;
  const tone =
    pnl === null
      ? ''
      : pnl >= 0
        ? 'text-emerald-600 dark:text-emerald-400'
        : 'text-rose-600 dark:text-rose-400';
  const fills = view.executions.filter((e) => e.status === 'filled');
  const fees = fills.reduce((sum, fill) => sum + fill.fee, 0);
  const { risk } = view.config;

  return (
    <aside
      aria-label="Portfolio"
      className="flex min-h-0 shrink-0 flex-col border-l bg-background"
      style={{ width }}
    >
      <div className="flex h-11 items-center justify-between border-b px-4">
        <h2 className="text-sm font-medium">Portfolio</h2>
        <Button variant="ghost" size="icon-sm" aria-label="Close portfolio" onClick={onClose}>
          <X />
        </Button>
      </div>
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-5 p-4">
          <section>
            <p className="text-xs text-muted-foreground">Equity {view.live ? '(live)' : ''}</p>
            <p className="text-2xl font-medium tabular-nums">
              {view.equity === null ? '—' : number(view.equity)}{' '}
              <span className="text-sm text-muted-foreground">{quote}</span>
            </p>
            {pnl !== null && (
              <p className={`text-sm tabular-nums ${tone}`}>
                {pnl >= 0 ? '+' : '−'}
                {number(Math.abs(pnl))} ({number(Math.abs((pnl / (view.startingCash || 1)) * 100))}
                %)
              </p>
            )}
          </section>
          <section className="divide-y">
            <Row label="Cash" value={view.cash === null ? '—' : `${number(view.cash)} ${quote}`} />
            <Row
              label="Position"
              value={
                view.quantity === null
                  ? `${number(view.exposurePct, 1)}% of equity`
                  : `${number(view.quantity, 6)} ${base}`
              }
            />
            <Row label="Fees" value={`${number(fees, 2)} ${quote}`} />
            {view.pending && <Row label="Pending" value={view.pending} />}
          </section>
          <section>
            <h3 className="mb-1 text-xs font-medium text-muted-foreground">Fills</h3>
            {fills.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                {view.live ? 'Shown when the run finishes.' : 'None.'}
              </p>
            ) : (
              <ul className="divide-y text-sm">
                {fills.map((fill) => (
                  <li
                    key={`${fill.signal_at_ms}-${fill.side}`}
                    className="flex items-baseline gap-2 py-1.5 tabular-nums"
                  >
                    <span
                      className={`w-9 text-xs font-medium ${fill.side === 'buy' ? 'text-emerald-600 dark:text-emerald-400' : 'text-rose-600 dark:text-rose-400'}`}
                    >
                      {fill.side.toUpperCase()}
                    </span>
                    <span className="text-muted-foreground">
                      {date(fill.fill_candle_closed_at_ms)}
                    </span>
                    <span className="ml-auto">{number(fill.price)}</span>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section className="divide-y">
            <h3 className="pb-1 text-xs font-medium text-muted-foreground">Limits</h3>
            <Row label="Max order" value={`${number(risk.max_order_quote)} ${quote}`} />
            <Row label="Max position" value={`${number(risk.max_position_fraction * 100, 0)}%`} />
            <Row
              label="Fee / slippage"
              value={`${view.config.fee_bps} / ${view.config.slippage_bps} bps`}
            />
            <Row label="Prices hidden from model" value={view.config.anonymize ? 'Yes' : 'No'} />
          </section>
        </div>
      </ScrollArea>
    </aside>
  );
}
