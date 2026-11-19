import { useCallback, useEffect, useRef, useState } from 'react';
import { CandlestickChart, Moon, Settings, Sun, X } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { TooltipProvider } from '@/components/ui/tooltip';
import { useTheme } from '@/hooks/use-theme';
import { AccountPanel, type AccountView } from '@/trader/account-panel';
import { AgentPanel } from '@/trader/agent-panel';
import { DecisionsTable, FillsTable, HistoryTable } from '@/trader/blotter';
import { listRuns, loadRun, runAgent } from '@/trader/bridge';
import { number } from '@/trader/format';
import { PriceChart } from '@/trader/price-chart';
import { loadDefaults } from '@/trader/defaults';
import { toRequest, type RunForm } from '@/trader/run-form';
import { SettingsDialog } from '@/trader/settings-dialog';
import type {
  AgentJournal,
  AgentRequest,
  AgentStep,
  DeciderInfo,
  Execution,
  RunEntry,
  Snapshot,
} from '@/trader/types';

interface LiveRun {
  request: AgentRequest;
  snapshot?: Snapshot;
  decider?: DeciderInfo;
  decisions: number;
  steps: AgentStep[];
}

/** Everything the workspace shows, from the live run or an opened one. */
interface Workspace {
  snapshot: Snapshot;
  decider: DeciderInfo;
  steps: AgentStep[];
  executions: Execution[];
  account: AccountView;
  live: boolean;
}

const errorText = (failure: unknown) =>
  failure instanceof Error ? failure.message : String(failure);
const up = 'text-emerald-600 dark:text-emerald-400';
const down = 'text-rose-600 dark:text-rose-400';

function workspace(live: LiveRun | null, journal: AgentJournal | undefined): Workspace | null {
  if (live?.snapshot && live.decider) {
    const last = live.steps.at(-1)?.context.portfolio;
    const cash = live.request.config.starting_cash;
    return {
      snapshot: live.snapshot,
      decider: live.decider,
      steps: live.steps,
      executions: [],
      live: true,
      account: {
        symbol: live.snapshot.symbol,
        equity: last?.equity ?? cash,
        cash: last?.cash ?? cash,
        startingCash: cash,
        quantity: null,
        exposurePct: last?.exposure_pct ?? 0,
        executions: [],
        pending: null,
      },
    };
  }
  if (!journal) return null;
  const { run, snapshot } = journal;
  return {
    snapshot,
    decider: run.decider,
    steps: run.steps,
    executions: run.executions,
    live: false,
    account: {
      symbol: snapshot.symbol,
      equity: run.equity,
      cash: run.cash,
      startingCash: run.config.starting_cash,
      quantity: run.quantity,
      exposurePct: 0,
      executions: run.executions,
      pending: run.pending_order ? `${run.pending_order[0].side} at next open` : null,
    },
  };
}

export function App() {
  const theme = useTheme();
  const [form, setForm] = useState<RunForm>(loadDefaults);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [runs, setRuns] = useState<RunEntry[]>([]);
  const [openId, setOpenId] = useState<string | null>(null);
  const [journals, setJournals] = useState<Record<string, AgentJournal>>({});
  const [live, setLive] = useState<LiveRun | null>(null);
  const [tab, setTab] = useState('decisions');
  const [hideHolds, setHideHolds] = useState(false);
  const [showEma, setShowEma] = useState(true);
  const [highlight, setHighlight] = useState<number | null>(null);
  const [error, setError] = useState('');
  const abort = useRef<AbortController | null>(null);

  const refresh = useCallback(
    () => listRuns().then(setRuns, (failure) => setError(errorText(failure))),
    [],
  );
  useEffect(() => {
    void refresh();
  }, [refresh]);
  // Open the newest run on start so the workspace is not empty.
  useEffect(() => {
    if (!openId && !live && runs[0]) setOpenId(runs[0].id);
  }, [runs, openId, live]);
  useEffect(() => {
    if (!openId || journals[openId]) return;
    loadRun(openId).then(
      (journal) => setJournals((all) => ({ ...all, [openId]: journal })),
      (failure) => setError(errorText(failure)),
    );
  }, [openId, journals]);

  async function start() {
    setError('');
    setHighlight(null);
    setTab('decisions');
    const request = toRequest(form);
    const controller = new AbortController();
    abort.current = controller;
    setLive({ request, decisions: 0, steps: [] });
    try {
      const { id, journal } = await runAgent(
        request,
        (progress) =>
          setLive((current) => {
            if (!current) return current;
            if (progress.type === 'started')
              return {
                ...current,
                snapshot: progress.snapshot,
                decider: progress.decider,
                decisions: progress.decisions,
              };
            if (progress.type === 'step')
              return { ...current, steps: [...current.steps, progress.step] };
            return current;
          }),
        controller.signal,
      );
      setJournals((all) => ({ ...all, [id]: journal }));
      setOpenId(id);
      void refresh();
    } catch (failure) {
      setError(
        controller.signal.aborted ? 'Agent stopped. The run was not saved.' : errorText(failure),
      );
    } finally {
      setLive(null);
      abort.current = null;
    }
  }

  const view = workspace(live, live ? undefined : openId ? journals[openId] : undefined);
  const candles = view?.snapshot.candles ?? [];
  const lastCandle =
    view && (view.live ? candles[view.steps.at(-1)?.bar_index ?? 0] : candles.at(-1));
  const first = candles[0];
  const change = lastCandle && first ? (lastCandle.close / first.open - 1) * 100 : 0;
  const dark =
    theme.mode === 'dark' ||
    (theme.mode === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
  const decider = view
    ? view.decider.kind === 'ema_baseline'
      ? 'EMA baseline'
      : (view.decider.model ?? 'AI model')
    : null;

  return (
    <TooltipProvider>
      <div className="flex h-svh min-h-0 flex-col bg-background text-foreground">
        {/* Ticker bar */}
        <header className="flex h-12 shrink-0 items-center gap-5 border-b px-3 text-xs">
          <span className="flex items-center gap-1.5 text-sm font-semibold">
            <CandlestickChart className="size-4 text-emerald-500" aria-hidden="true" /> ant trader
          </span>
          {view && lastCandle ? (
            <>
              <span className="text-sm font-semibold">
                {view.snapshot.symbol}
                <span className="ml-1.5 rounded bg-muted px-1.5 py-0.5 text-[11px] font-normal">
                  {view.snapshot.interval}
                </span>
              </span>
              <span
                className={`text-base font-semibold tabular-nums ${lastCandle.close >= lastCandle.open ? up : down}`}
              >
                {number(lastCandle.close)}
              </span>
              <Stat
                label="Change"
                value={`${change >= 0 ? '+' : '−'}${number(Math.abs(change))}%`}
                className={change >= 0 ? up : down}
              />
              <Stat label="High" value={number(Math.max(...candles.map((c) => c.high)))} />
              <Stat label="Low" value={number(Math.min(...candles.map((c) => c.low)))} />
              <Stat
                label="Source"
                value={view.snapshot.source === 'binance_th' ? 'Binance TH' : 'Demo data'}
              />
              <Stat label="Decider" value={decider ?? ''} />
            </>
          ) : (
            <span className="text-muted-foreground">
              {live ? 'Fetching candles…' : 'No run open'}
            </span>
          )}
          <div className="ml-auto flex items-center gap-2">
            <span
              className={`flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ${live ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400' : 'bg-muted text-muted-foreground'}`}
            >
              <span
                className={`size-1.5 rounded-full ${live ? 'animate-pulse bg-emerald-500' : 'bg-muted-foreground'}`}
              />
              {live ? 'Agent running' : 'Agent idle'}
            </span>
            <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[11px] font-medium text-amber-600 dark:text-amber-400">
              PAPER
            </span>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={dark ? 'Use light theme' : 'Use dark theme'}
              onClick={() => theme.choose(dark ? 'light' : 'dark')}
            >
              {dark ? <Sun /> : <Moon />}
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Settings"
              onClick={() => setSettingsOpen(true)}
            >
              <Settings />
            </Button>
          </div>
        </header>
        {error && (
          <div
            role="alert"
            className="flex items-center gap-3 border-b bg-destructive/10 px-3 py-1.5 text-xs text-destructive"
          >
            <span className="min-w-0 flex-1 truncate" title={error}>
              {error}
            </span>
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label="Dismiss error"
              onClick={() => setError('')}
            >
              <X />
            </Button>
          </div>
        )}
        <div className="flex min-h-0 flex-1">
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            {/* Chart */}
            <div className="flex h-8 shrink-0 items-center gap-1 border-b px-2 text-[11px] text-muted-foreground">
              <Button
                variant={showEma ? 'secondary' : 'ghost'}
                size="xs"
                aria-pressed={showEma}
                onClick={() => setShowEma(!showEma)}
              >
                EMA 9 / 21
              </Button>
              <span className="ml-2">Scroll to zoom · drag to pan</span>
              {view?.live && (
                <span className="ml-auto text-emerald-600 dark:text-emerald-400">
                  Deciding {Math.min(view.steps.length + 1, live?.decisions ?? 0)} of{' '}
                  {live?.decisions}
                </span>
              )}
            </div>
            <main className="min-h-0 flex-1 p-1" aria-label="Chart">
              {view ? (
                <PriceChart
                  key={view.live ? 'live' : (openId ?? '')}
                  snapshot={view.snapshot}
                  executions={view.executions}
                  progressIndex={view.live ? (view.steps.at(-1)?.bar_index ?? -1) : undefined}
                  highlight={highlight}
                  showEma={showEma}
                />
              ) : (
                <div className="flex h-full items-center justify-center text-sm text-muted-foreground">
                  {live
                    ? 'Fetching candles and connecting to the model…'
                    : 'Set up the agent on the right and press Start agent.'}
                </div>
              )}
            </main>
            {/* Blotter */}
            <section aria-label="Blotter" className="flex h-64 shrink-0 flex-col border-t">
              <div className="flex h-9 shrink-0 items-center gap-2 border-b px-2">
                <Tabs value={tab} onValueChange={(value) => setTab(String(value))}>
                  <TabsList variant="line">
                    <TabsTrigger value="decisions">
                      Decisions {view ? `(${view.steps.length})` : ''}
                    </TabsTrigger>
                    <TabsTrigger value="fills">
                      Fills {view ? `(${view.executions.length})` : ''}
                    </TabsTrigger>
                    <TabsTrigger value="history">History ({runs.length})</TabsTrigger>
                  </TabsList>
                </Tabs>
                {tab === 'decisions' && (
                  <label className="ml-auto flex items-center gap-1.5 text-[11px] text-muted-foreground">
                    <input
                      type="checkbox"
                      className="size-3 accent-primary"
                      checked={hideHolds}
                      onChange={(e) => setHideHolds(e.target.checked)}
                    />
                    Hide holds
                  </label>
                )}
              </div>
              <div className="min-h-0 flex-1 overflow-auto">
                {tab === 'decisions' ? (
                  <DecisionsTable
                    steps={view?.steps ?? []}
                    symbol={view?.snapshot.symbol ?? form.symbol}
                    selected={highlight}
                    onSelect={(at) => setHighlight(at === highlight ? null : at)}
                    hideHolds={hideHolds}
                  />
                ) : tab === 'fills' ? (
                  <FillsTable
                    executions={view?.executions ?? []}
                    symbol={view?.snapshot.symbol ?? form.symbol}
                  />
                ) : (
                  <HistoryTable
                    runs={runs}
                    activeId={live ? null : openId}
                    onOpen={(id) => {
                      if (live) return;
                      setOpenId(id);
                      setHighlight(null);
                      setTab('decisions');
                    }}
                  />
                )}
              </div>
            </section>
          </div>
          {/* Order ticket and account */}
          <aside className="flex w-72 shrink-0 flex-col overflow-y-auto border-l">
            <AgentPanel
              form={form}
              onChange={setForm}
              running={!!live}
              progress={live ? { done: live.steps.length, total: live.decisions } : null}
              onStart={() => void start()}
              onStop={() => abort.current?.abort()}
            />
            <div className="border-t">
              <AccountPanel view={view?.account ?? null} />
            </div>
          </aside>
        </div>
      </div>
      {settingsOpen && (
        <SettingsDialog
          open={settingsOpen}
          onOpenChange={setSettingsOpen}
          theme={theme.mode}
          onSetTheme={theme.choose}
          defaults={loadDefaults()}
          onDefaultsSaved={(next) => {
            if (!live) setForm(next);
          }}
        />
      )}
    </TooltipProvider>
  );
}

function Stat({
  label,
  value,
  className = '',
}: {
  label: string;
  value: string;
  className?: string;
}) {
  return (
    <span className="hidden flex-col leading-tight lg:flex">
      <span className="text-[10px] text-muted-foreground">{label}</span>
      <span className={`tabular-nums ${className}`}>{value}</span>
    </span>
  );
}
