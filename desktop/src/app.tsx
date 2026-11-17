import { useCallback, useEffect, useRef, useState } from 'react';
import { Moon, PanelRight, Plus, Square, Sun } from 'lucide-react';
import { ChatView } from '@/components/chat/chat-view';
import { ResizeHandle, usePanelWidth } from '@/components/layout/resize-handle';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { SidebarInset, SidebarProvider, SidebarTrigger } from '@/components/ui/sidebar';
import { TooltipProvider } from '@/components/ui/tooltip';
import { useTheme } from '@/hooks/use-theme';
import { askRun, listRuns, loadRun, runAgent } from '@/trader/bridge';
import { runMessages, deciderName, type ChatTurn, type RunView } from '@/trader/messages';
import { NewRunDialog, defaultForm, toRequest, type RunForm } from '@/trader/new-run-dialog';
import { PortfolioPanel, type PortfolioView } from '@/trader/portfolio-panel';
import { PriceChart } from '@/trader/price-chart';
import { RunsSidebar } from '@/trader/runs-sidebar';
import type {
  AgentJournal,
  AgentRequest,
  AgentStep,
  DeciderInfo,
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

type Selection = { kind: 'live' } | { kind: 'run'; id: string } | null;

const errorText = (failure: unknown) =>
  failure instanceof Error ? failure.message : String(failure);

export function App() {
  const theme = useTheme();
  const [runs, setRuns] = useState<RunEntry[]>([]);
  const [journals, setJournals] = useState<Record<string, AgentJournal>>({});
  const [selection, setSelection] = useState<Selection>(null);
  const [live, setLive] = useState<LiveRun | null>(null);
  const [turns, setTurns] = useState<Record<string, ChatTurn[]>>({});
  const [dialogOpen, setDialogOpen] = useState(false);
  const [form, setForm] = useState<RunForm>(defaultForm);
  const [panelOpen, setPanelOpen] = useState(true);
  const [error, setError] = useState('');
  const [asking, setAsking] = useState(false);
  const runAbort = useRef<AbortController | null>(null);
  const askAbort = useRef<AbortController | null>(null);
  const histories = useRef<Record<string, { current: unknown[] }>>({});
  const [panelWidth, setPanelWidth] = usePanelWidth('ant-trader-panel', 300, 240, 480);

  const refresh = useCallback(
    () => listRuns().then(setRuns, (failure) => setError(errorText(failure))),
    [],
  );
  useEffect(() => {
    void refresh();
  }, [refresh]);

  const selectedId = selection?.kind === 'run' ? selection.id : null;
  useEffect(() => {
    if (!selectedId || journals[selectedId]) return;
    loadRun(selectedId).then(
      (journal) => setJournals((all) => ({ ...all, [selectedId]: journal })),
      (failure) => setError(errorText(failure)),
    );
  }, [selectedId, journals]);

  async function start(next: RunForm) {
    setForm(next);
    setDialogOpen(false);
    setError('');
    const request = toRequest(next);
    const controller = new AbortController();
    runAbort.current = controller;
    setLive({ request, decisions: 0, steps: [] });
    setSelection({ kind: 'live' });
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
      setSelection((current) => (current?.kind === 'live' ? { kind: 'run', id } : current));
      void refresh();
    } catch (failure) {
      setError(
        controller.signal.aborted ? 'The run was cancelled and not saved.' : errorText(failure),
      );
      setSelection((current) => (current?.kind === 'live' ? null : current));
    } finally {
      setLive(null);
      runAbort.current = null;
    }
  }

  async function ask(question: string) {
    if (!selectedId || asking) return false;
    const id = `turn-${Date.now()}`;
    const update = (change: (turn: ChatTurn) => ChatTurn) =>
      setTurns((all) => ({
        ...all,
        [selectedId]: (all[selectedId] ?? []).map((turn) => (turn.id === id ? change(turn) : turn)),
      }));
    setTurns((all) => ({
      ...all,
      [selectedId]: [...(all[selectedId] ?? []), { id, question, answer: '', running: true }],
    }));
    const controller = new AbortController();
    askAbort.current = controller;
    histories.current[selectedId] ??= { current: [] };
    setAsking(true);
    try {
      await askRun(
        selectedId,
        question,
        form.model.trim() || null,
        (event) => {
          if (event.type === 'delta')
            update((turn) => ({ ...turn, answer: turn.answer + event.text, activity: 'Writing' }));
          else if (event.type === 'tool')
            update((turn) => ({
              ...turn,
              activity: `Reading the journal (${event.name.replace(/_/g, ' ')})`,
            }));
          else update((turn) => ({ ...turn, answer: event.text || turn.answer }));
        },
        histories.current[selectedId],
        controller.signal,
      );
      update((turn) => ({ ...turn, running: false }));
    } catch (failure) {
      update((turn) => ({
        ...turn,
        running: false,
        error: controller.signal.aborted ? 'Stopped.' : errorText(failure),
      }));
    } finally {
      setAsking(false);
      askAbort.current = null;
    }
    return true;
  }

  // What the window shows: the run in progress, or a saved run.
  const journal = selectedId ? journals[selectedId] : undefined;
  let view: RunView | null = null;
  let portfolio: PortfolioView | null = null;
  if (selection?.kind === 'live' && live?.snapshot && live.decider) {
    const last = live.steps.at(-1)?.context.portfolio;
    const cash0 = live.request.config.starting_cash;
    view = {
      snapshot: live.snapshot,
      decider: live.decider,
      steps: live.steps,
      decisions: live.decisions,
    };
    portfolio = {
      symbol: live.snapshot.symbol,
      equity: last?.equity ?? cash0,
      cash: last?.cash ?? cash0,
      startingCash: cash0,
      quantity: null,
      exposurePct: last?.exposure_pct ?? 0,
      executions: [],
      pending: null,
      config: live.request.config,
      live: true,
    };
  } else if (journal) {
    const { run, snapshot } = journal;
    const tokens =
      run.usage.input_tokens +
      run.usage.output_tokens +
      run.usage.cache_read_input_tokens +
      run.usage.cache_creation_input_tokens;
    view = {
      snapshot,
      decider: run.decider,
      steps: run.steps,
      decisions: run.steps.length,
      result: {
        equity: run.equity,
        startingCash: run.config.starting_cash,
        executions: run.executions,
        tokens,
      },
    };
    portfolio = {
      symbol: snapshot.symbol,
      equity: run.equity,
      cash: run.cash,
      startingCash: run.config.starting_cash,
      quantity: run.quantity,
      exposurePct: 0,
      executions: run.executions,
      pending: run.pending_order ? `${run.pending_order[0].side} at next open` : null,
      config: run.config,
      live: false,
    };
  }
  const preparing = selection?.kind === 'live' && !view;
  const messages = view ? runMessages(view, selectedId ? (turns[selectedId] ?? []) : []) : [];
  const dark =
    theme.mode === 'dark' ||
    (theme.mode === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);

  return (
    <TooltipProvider>
      <SidebarProvider className="h-svh min-h-0 flex-col overflow-hidden">
        <header className="flex h-11 shrink-0 items-center gap-2 border-b bg-background px-2">
          <SidebarTrigger aria-label="Toggle runs" className="size-8" />
          <span className="text-sm font-medium">ant trader</span>
          {view && (
            <span className="truncate text-sm text-muted-foreground">
              {view.snapshot.symbol} {view.snapshot.interval} · {deciderName(view.decider)}
            </span>
          )}
          <div className="ml-auto flex items-center gap-1">
            {live && (
              <Button variant="outline" size="sm" onClick={() => runAbort.current?.abort()}>
                <Square className="size-3" fill="currentColor" aria-hidden="true" /> Stop run
              </Button>
            )}
            <Badge variant="outline">Paper only</Badge>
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
              aria-label="Toggle portfolio"
              aria-pressed={panelOpen}
              onClick={() => setPanelOpen(!panelOpen)}
            >
              <PanelRight />
            </Button>
          </div>
        </header>
        <div className="flex min-h-0 flex-1">
          <RunsSidebar
            runs={runs}
            activeId={selectedId}
            live={
              live
                ? {
                    label: `${live.request.symbol} ${live.request.interval} · ${live.steps.length}/${live.decisions || '…'}`,
                    selected: selection?.kind === 'live',
                    onSelect: () => setSelection({ kind: 'live' }),
                  }
                : null
            }
            onSelect={(id) => setSelection({ kind: 'run', id })}
            onNew={() => setDialogOpen(true)}
          />
          <SidebarInset className="min-h-0 min-w-0">
            <div className="flex min-h-0 min-w-0 flex-1">
              <main className="flex min-h-0 min-w-0 flex-1 flex-col" aria-labelledby="page-title">
                {view && (
                  <div className="shrink-0 border-b px-4 pt-3 pb-1">
                    <PriceChart
                      key={selectedId ?? 'live'}
                      snapshot={view.snapshot}
                      executions={view.result?.executions ?? []}
                      progressIndex={view.result ? undefined : (view.steps.at(-1)?.bar_index ?? -1)}
                    />
                  </div>
                )}
                <ChatView
                  title={
                    preparing ? 'Preparing the run…' : 'Watch an AI agent trade, then ask it why'
                  }
                  detail={
                    preparing
                      ? 'Fetching candles and connecting to the model.'
                      : selection
                        ? undefined
                        : 'Start a run on demo or Binance TH candles. The agent decides on each closed candle, the engine enforces your limits, and every fill is simulated.'
                  }
                  messages={messages}
                  onSend={(text) => ask(text)}
                  onResolveConfirmation={() => {}}
                  running={asking}
                  onStop={() => askAbort.current?.abort()}
                  allowFiles={false}
                  placeholder={
                    selectedId
                      ? 'Ask about this run, e.g. "Why did you sell at 14:30?"'
                      : 'Finish or open a run to ask about it'
                  }
                  notice={
                    !selection && (
                      <div className="mb-3 flex justify-center">
                        <Button onClick={() => setDialogOpen(true)}>
                          <Plus aria-hidden="true" /> New run
                        </Button>
                      </div>
                    )
                  }
                  connection={{
                    status: selectedId && journal ? 'ready' : 'idle',
                    error,
                    label: 'Paper trading only. Answers come from this run’s journal.',
                    onReconnect: () => {
                      setError('');
                      void refresh();
                    },
                    onDismiss: () => setError(''),
                  }}
                />
              </main>
              {panelOpen && portfolio && (
                <>
                  <ResizeHandle
                    width={panelWidth}
                    onResize={setPanelWidth}
                    initial={300}
                    edge="left"
                    label="Resize portfolio"
                  />
                  <PortfolioPanel
                    view={portfolio}
                    width={panelWidth}
                    onClose={() => setPanelOpen(false)}
                  />
                </>
              )}
            </div>
          </SidebarInset>
        </div>
        {dialogOpen && (
          <NewRunDialog
            open={dialogOpen}
            onOpenChange={setDialogOpen}
            initial={form}
            onStart={(next) => void start(next)}
          />
        )}
      </SidebarProvider>
    </TooltipProvider>
  );
}
