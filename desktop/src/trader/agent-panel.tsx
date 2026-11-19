import { useState, type ReactNode } from 'react';
import { Bot, ChevronRight, Square } from 'lucide-react';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { quoteAsset } from './format';
import { INTERVALS, formProblem, type RunForm } from './run-form';

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="flex min-w-0 flex-col gap-1 text-[11px] text-muted-foreground">
      {label}
      {children}
    </label>
  );
}

function NumberField({
  label,
  value,
  onChange,
  min,
  max,
  step = 1,
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number | 'any';
}) {
  return (
    <Field label={label}>
      <Input
        type="number"
        required
        min={min}
        max={max}
        step={step}
        value={value}
        className="h-8 tabular-nums"
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </Field>
  );
}

/** Like an order ticket: what the agent trades, its limits, and Start/Stop. */
export function AgentPanel({
  form,
  onChange,
  running,
  progress,
  onStart,
  onStop,
}: {
  form: RunForm;
  onChange: (form: RunForm) => void;
  running: boolean;
  progress: { done: number; total: number } | null;
  onStart: () => void;
  onStop: () => void;
}) {
  const [advanced, setAdvanced] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const set = <K extends keyof RunForm>(key: K, value: RunForm[K]) =>
    onChange({ ...form, [key]: value });
  const decisions = Math.max(0, form.limit - form.warmup);
  const problem = formProblem(form);
  const quote = quoteAsset(form.source === 'synthetic' ? 'BTCUSDT' : form.symbol);
  const llm = form.decider === 'llm';

  return (
    <section aria-label="Agent" className="flex flex-col gap-3 p-3">
      <div className="flex items-center justify-between">
        <h2 className="flex items-center gap-1.5 text-xs font-semibold tracking-wide uppercase">
          <Bot className="size-3.5" aria-hidden="true" /> Agent
        </h2>
        <span className="text-[11px] text-muted-foreground">
          {running ? 'Running' : llm ? `~${decisions} model requests` : 'Offline'}
        </span>
      </div>
      <fieldset disabled={running} className="flex flex-col gap-3 disabled:opacity-60">
        <Tabs
          value={form.decider}
          onValueChange={(value) => set('decider', value as RunForm['decider'])}
        >
          <TabsList className="w-full">
            <TabsTrigger value="llm">AI model</TabsTrigger>
            <TabsTrigger value="baseline">EMA baseline</TabsTrigger>
          </TabsList>
        </Tabs>
        <Tabs
          value={form.source}
          onValueChange={(value) => set('source', value as RunForm['source'])}
        >
          <TabsList className="w-full">
            <TabsTrigger value="synthetic">Demo data</TabsTrigger>
            <TabsTrigger value="binance_th">Binance TH</TabsTrigger>
          </TabsList>
        </Tabs>
        {form.source === 'binance_th' && (
          <div className="grid grid-cols-2 gap-2">
            <Field label="Pair">
              <Input
                required
                className="h-8"
                value={form.symbol}
                maxLength={32}
                onChange={(event) => set('symbol', event.target.value.toUpperCase())}
              />
            </Field>
            <Field label="Timeframe">
              <Select
                value={form.interval}
                onValueChange={(value) => set('interval', String(value))}
              >
                <SelectTrigger className="h-8 w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {INTERVALS.map((interval) => (
                    <SelectItem key={interval} value={interval}>
                      {interval}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
          </div>
        )}
        <div className="grid grid-cols-2 gap-2">
          <NumberField
            label="Candles"
            value={form.limit}
            min={form.warmup + 1}
            max={1000}
            onChange={(v) => set('limit', v)}
          />
          <NumberField
            label={`Cash (${quote})`}
            value={form.startingCash}
            min={0}
            max={1e12}
            step="any"
            onChange={(v) => set('startingCash', v)}
          />
          <NumberField
            label={`Max order (${quote})`}
            value={form.maxOrder}
            min={0.000001}
            max={1e12}
            step="any"
            onChange={(v) => set('maxOrder', v)}
          />
          <NumberField
            label="Max position %"
            value={form.maxPositionPct}
            min={1}
            max={100}
            step="any"
            onChange={(v) => set('maxPositionPct', v)}
          />
        </div>
        <button
          type="button"
          onClick={() => setAdvanced(!advanced)}
          aria-expanded={advanced}
          className="flex w-fit items-center gap-1 text-[11px] text-muted-foreground hover:text-foreground"
        >
          Advanced
          <ChevronRight
            className={`size-3 transition-transform ${advanced ? 'rotate-90' : ''}`}
            aria-hidden="true"
          />
        </button>
        {advanced && (
          <div className="flex flex-col gap-2">
            {llm && (
              <Field label="Model">
                <Input
                  className="h-8"
                  placeholder="Ant settings default"
                  maxLength={100}
                  value={form.model}
                  onChange={(event) => set('model', event.target.value)}
                />
              </Field>
            )}
            <div className="grid grid-cols-2 gap-2">
              <NumberField
                label="Warmup bars"
                value={form.warmup}
                min={0}
                max={999}
                onChange={(v) => set('warmup', v)}
              />
              <NumberField
                label="Context bars"
                value={form.window}
                min={2}
                max={200}
                onChange={(v) => set('window', v)}
              />
              <NumberField
                label="Fee bps"
                value={form.feeBps}
                min={0}
                max={9999}
                onChange={(v) => set('feeBps', v)}
              />
              <NumberField
                label="Slippage bps"
                value={form.slippageBps}
                min={0}
                max={9999}
                onChange={(v) => set('slippageBps', v)}
              />
            </div>
            <label className="flex items-center gap-2 text-[11px] text-muted-foreground">
              <input
                type="checkbox"
                className="size-3.5 accent-primary"
                checked={form.anonymize}
                onChange={(event) => set('anonymize', event.target.checked)}
              />
              Hide prices, dates and pair from the model
            </label>
          </div>
        )}
      </fieldset>
      {problem && <p className="text-[11px] text-destructive">{problem}</p>}
      {running ? (
        <div className="flex flex-col gap-2">
          <div
            className="h-1 overflow-hidden rounded bg-muted"
            role="progressbar"
            aria-label="Agent decisions"
            aria-valuenow={progress?.done ?? 0}
            aria-valuemax={progress?.total || 1}
          >
            <div
              className="h-full bg-primary transition-[width]"
              style={{ width: `${progress?.total ? (progress.done / progress.total) * 100 : 0}%` }}
            />
          </div>
          <Button variant="destructive" onClick={onStop}>
            <Square className="size-3" fill="currentColor" aria-hidden="true" /> Stop agent
            {progress?.total ? ` · ${progress.done}/${progress.total}` : ''}
          </Button>
        </div>
      ) : (
        <Button
          disabled={!!problem}
          className="bg-emerald-600 text-white hover:bg-emerald-600/90"
          onClick={() => (llm ? setConfirming(true) : onStart())}
        >
          Start agent
        </Button>
      )}
      <AlertDialog open={confirming} onOpenChange={setConfirming}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Start the AI agent?</AlertDialogTitle>
            <AlertDialogDescription>
              It makes about {decisions} model requests, one or more per candle, to{' '}
              {form.model.trim() || 'your default Ant model'}. Your provider bills them. All trades
              are simulated.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction
              onClick={() => {
                setConfirming(false);
                onStart();
              }}
            >
              Start
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  );
}
