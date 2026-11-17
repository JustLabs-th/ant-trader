import { useState, type FormEvent, type ReactNode } from 'react';
import { ChevronRight, Play } from 'lucide-react';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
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
import type { AgentRequest } from './types';

const INTERVALS = [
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
  return {
    source: form.source,
    symbol: form.source === 'synthetic' ? 'BTCUSDT' : form.symbol,
    interval: form.source === 'synthetic' ? '15m' : form.interval,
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

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="flex min-w-0 flex-col gap-1.5 text-xs font-medium">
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
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </Field>
  );
}

function problem(form: RunForm) {
  if (form.limit <= form.warmup) return 'Choose more candles than warmup bars.';
  if (form.window < 2) return 'Context needs at least 2 bars.';
  if (form.source === 'binance_th' && !/^[A-Z0-9]{1,32}$/.test(form.symbol))
    return 'Use letters and digits for the pair, e.g. BTCUSDT.';
  return '';
}

export function NewRunDialog({
  open,
  onOpenChange,
  initial,
  onStart,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initial: RunForm;
  onStart: (form: RunForm) => void;
}) {
  const [form, setForm] = useState(initial);
  const [advanced, setAdvanced] = useState(false);
  const set = <K extends keyof RunForm>(key: K, value: RunForm[K]) =>
    setForm((current) => ({ ...current, [key]: value }));
  const decisions = Math.max(0, form.limit - form.warmup);
  const invalid = problem(form);
  const quote = quoteAsset(form.source === 'synthetic' ? 'BTCUSDT' : form.symbol);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!invalid) onStart(form);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <form onSubmit={submit} className="flex flex-col gap-4">
          <DialogHeader>
            <DialogTitle>New run</DialogTitle>
            <DialogDescription>
              The agent decides buy, sell or hold on each closed candle. Fills are simulated.
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-4 px-4">
            <Tabs
              value={form.decider}
              onValueChange={(value) => set('decider', value as RunForm['decider'])}
            >
              <TabsList className="w-full">
                <TabsTrigger value="llm">AI agent</TabsTrigger>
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
              <div className="grid grid-cols-2 gap-3">
                <Field label="Pair">
                  <Input
                    required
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
                    <SelectTrigger className="w-full">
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
            <div className="grid grid-cols-2 gap-3">
              <NumberField
                label="Candles"
                value={form.limit}
                min={form.warmup + 1}
                max={1000}
                onChange={(v) => set('limit', v)}
              />
              <NumberField
                label={`Starting cash (${quote})`}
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
                label="Max position (%)"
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
              className="flex w-fit items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
            >
              Advanced
              <ChevronRight
                className={`size-3.5 transition-transform ${advanced ? 'rotate-90' : ''}`}
                aria-hidden="true"
              />
            </button>
            {advanced && (
              <div className="flex flex-col gap-3">
                {form.decider === 'llm' && (
                  <Field label="Model">
                    <Input
                      placeholder="Default from Ant settings"
                      maxLength={100}
                      value={form.model}
                      onChange={(event) => set('model', event.target.value)}
                    />
                  </Field>
                )}
                <div className="grid grid-cols-2 gap-3">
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
                    label="Fee (bps)"
                    value={form.feeBps}
                    min={0}
                    max={9999}
                    onChange={(v) => set('feeBps', v)}
                  />
                  <NumberField
                    label="Slippage (bps)"
                    value={form.slippageBps}
                    min={0}
                    max={9999}
                    onChange={(v) => set('slippageBps', v)}
                  />
                </div>
                <label className="flex items-center gap-2 text-xs">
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
            {invalid && <p className="text-xs text-destructive">{invalid}</p>}
          </div>
          <DialogFooter className="items-center">
            <span className="mr-auto text-xs text-muted-foreground">
              {form.decider === 'llm'
                ? `About ${decisions} model requests`
                : `${decisions} decisions, no model requests`}
            </span>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!!invalid}>
              <Play aria-hidden="true" /> Start
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
