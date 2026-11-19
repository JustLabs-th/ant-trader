import { useEffect, useState, type ReactNode } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import {
  CandlestickChart,
  Cpu,
  Info,
  Monitor,
  Moon,
  Palette,
  Sun,
  type LucideIcon,
} from 'lucide-react';
import { ModelSettingsPanel } from '@/components/settings/model-settings';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { ScrollArea } from '@/components/ui/scroll-area';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import type { ThemeMode } from '@/hooks/use-theme';
import { saveDefaults } from './defaults';
import { INTERVALS, defaultForm, formProblem, type RunForm } from './run-form';

function SettingRow({
  label,
  description,
  children,
}: {
  label: string;
  description?: string;
  children: ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-6 border-b py-3 last:border-b-0">
      <div className="min-w-0">
        <p className="text-sm font-medium">{label}</p>
        {description && <p className="mt-0.5 text-xs text-muted-foreground">{description}</p>}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

function NumberInput({
  value,
  onChange,
  min,
  max,
  step = 1,
  label,
}: {
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number | 'any';
  label: string;
}) {
  return (
    <Input
      type="number"
      aria-label={label}
      className="h-8 w-32 tabular-nums"
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(event) => onChange(Number(event.target.value))}
    />
  );
}

/** Starting values for the agent panel, saved on this computer. */
function TradingDefaults({
  initial,
  onSaved,
}: {
  initial: RunForm;
  onSaved: (form: RunForm) => void;
}) {
  const [form, setForm] = useState(initial);
  const [note, setNote] = useState('');
  const set = <K extends keyof RunForm>(key: K, value: RunForm[K]) => {
    setNote('');
    setForm((current) => ({ ...current, [key]: value }));
  };
  const problem = formProblem(form);
  const save = (next: RunForm) => {
    const kept = saveDefaults(next);
    setForm(next);
    onSaved(next);
    setNote(
      kept
        ? 'Saved. The agent panel uses these values now.'
        : 'Applied, but this computer would not store them.',
    );
  };

  return (
    <div>
      <SettingRow label="Decider" description="What starts selected in the agent panel.">
        <Select value={form.decider} onValueChange={(v) => set('decider', v as RunForm['decider'])}>
          <SelectTrigger className="h-8 w-40">
            <SelectValue>{(v: string) => (v === 'llm' ? 'AI model' : 'EMA baseline')}</SelectValue>
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="llm">AI model</SelectItem>
            <SelectItem value="baseline">EMA baseline</SelectItem>
          </SelectContent>
        </Select>
      </SettingRow>
      <SettingRow
        label="Data"
        description="Demo candles work offline; Binance TH uses public market data."
      >
        <Select value={form.source} onValueChange={(v) => set('source', v as RunForm['source'])}>
          <SelectTrigger className="h-8 w-40">
            <SelectValue>
              {(v: string) => (v === 'synthetic' ? 'Demo data' : 'Binance TH')}
            </SelectValue>
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="synthetic">Demo data</SelectItem>
            <SelectItem value="binance_th">Binance TH</SelectItem>
          </SelectContent>
        </Select>
      </SettingRow>
      <SettingRow label="Pair and timeframe" description="Used with Binance TH.">
        <div className="flex gap-2">
          <Input
            aria-label="Pair"
            className="h-8 w-28"
            maxLength={32}
            value={form.symbol}
            onChange={(event) => set('symbol', event.target.value.toUpperCase())}
          />
          <Select value={form.interval} onValueChange={(v) => set('interval', String(v))}>
            <SelectTrigger className="h-8 w-20" aria-label="Timeframe">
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
        </div>
      </SettingRow>
      <SettingRow label="Candles" description="Bars per run, including the warmup.">
        <NumberInput
          label="Candles"
          value={form.limit}
          min={form.warmup + 1}
          max={1000}
          onChange={(v) => set('limit', v)}
        />
      </SettingRow>
      <SettingRow label="Starting cash" description="Quote currency, e.g. USDT.">
        <NumberInput
          label="Starting cash"
          value={form.startingCash}
          min={0}
          max={1e12}
          step="any"
          onChange={(v) => set('startingCash', v)}
        />
      </SettingRow>
      <SettingRow label="Max order" description="Largest single buy, before fees.">
        <NumberInput
          label="Max order"
          value={form.maxOrder}
          min={0.000001}
          max={1e12}
          step="any"
          onChange={(v) => set('maxOrder', v)}
        />
      </SettingRow>
      <SettingRow label="Max position %" description="Largest position as a share of equity.">
        <NumberInput
          label="Max position"
          value={form.maxPositionPct}
          min={1}
          max={100}
          step="any"
          onChange={(v) => set('maxPositionPct', v)}
        />
      </SettingRow>
      <SettingRow
        label="Warmup and context bars"
        description="History before the first decision, and bars shown per decision."
      >
        <div className="flex gap-2">
          <NumberInput
            label="Warmup bars"
            value={form.warmup}
            min={0}
            max={999}
            onChange={(v) => set('warmup', v)}
          />
          <NumberInput
            label="Context bars"
            value={form.window}
            min={2}
            max={200}
            onChange={(v) => set('window', v)}
          />
        </div>
      </SettingRow>
      <SettingRow
        label="Fee and slippage (bps)"
        description="Simulation assumptions, not exchange quotes."
      >
        <div className="flex gap-2">
          <NumberInput
            label="Fee bps"
            value={form.feeBps}
            min={0}
            max={9999}
            onChange={(v) => set('feeBps', v)}
          />
          <NumberInput
            label="Slippage bps"
            value={form.slippageBps}
            min={0}
            max={9999}
            onChange={(v) => set('slippageBps', v)}
          />
        </div>
      </SettingRow>
      <SettingRow
        label="Hide prices from the model"
        description="Rebase prices and hide dates and the pair, so the model cannot recall what happened next."
      >
        <input
          type="checkbox"
          aria-label="Hide prices from the model"
          className="size-4 accent-primary"
          checked={form.anonymize}
          onChange={(event) => set('anonymize', event.target.checked)}
        />
      </SettingRow>
      <div className="flex flex-wrap items-center gap-2 pt-4">
        <Button disabled={!!problem} onClick={() => save(form)}>
          Save defaults
        </Button>
        <Button variant="ghost" onClick={() => save(defaultForm)}>
          Reset to built-in
        </Button>
        <span className={`text-xs ${problem ? 'text-destructive' : 'text-muted-foreground'}`}>
          {problem || note}
        </span>
      </div>
    </div>
  );
}

function About() {
  const [folder, setFolder] = useState<string | null>(null);
  useEffect(() => {
    if (isTauri()) void invoke<string>('runs_folder').then(setFolder, () => setFolder(null));
  }, []);
  return (
    <div>
      <SettingRow label="Version">
        <span className="text-sm text-muted-foreground">{__APP_VERSION__}</span>
      </SettingRow>
      <SettingRow
        label="Trading"
        description="Every trade is simulated. Ant Trader never connects an exchange account or sends orders."
      >
        <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-xs font-medium text-amber-600 dark:text-amber-400">
          PAPER ONLY
        </span>
      </SettingRow>
      <SettingRow
        label="Saved runs"
        description={folder ?? 'In the browser preview, the repository’s journals/ folder.'}
      >
        <span />
      </SettingRow>
      <SettingRow
        label="Agent harness"
        description="Ant Core, with the same model settings as Ant Code."
      >
        <span />
      </SettingRow>
    </div>
  );
}

interface Section {
  id: string;
  label: string;
  icon: LucideIcon;
}

const sections: Section[] = [
  { id: 'model', label: 'Model & API', icon: Cpu },
  { id: 'trading', label: 'Trading defaults', icon: CandlestickChart },
  { id: 'appearance', label: 'Appearance', icon: Palette },
  { id: 'about', label: 'About', icon: Info },
];

export function SettingsDialog({
  open,
  onOpenChange,
  theme,
  onSetTheme,
  defaults,
  onDefaultsSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  theme: ThemeMode;
  onSetTheme: (theme: ThemeMode) => void;
  defaults: RunForm;
  onDefaultsSaved: (form: RunForm) => void;
}) {
  const [activeId, setActiveId] = useState('model');
  const active = sections.find((item) => item.id === activeId) ?? sections[0];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="h-[min(80vh,640px)] max-w-4xl gap-0 overflow-hidden p-0 sm:max-w-4xl">
        <div className="border-b px-5 py-4">
          <DialogTitle>Settings</DialogTitle>
          <DialogDescription className="sr-only">Ant Trader settings</DialogDescription>
        </div>
        <div className="flex min-h-0 flex-1">
          <nav
            aria-label="Settings sections"
            className="flex w-52 shrink-0 flex-col gap-1 border-r p-3"
          >
            {sections.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-current={item.id === active.id ? 'page' : undefined}
                onClick={() => setActiveId(item.id)}
                className={`flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-muted ${item.id === active.id ? 'bg-muted font-medium' : 'text-muted-foreground'}`}
              >
                <item.icon className="size-4" aria-hidden="true" />
                {item.label}
              </button>
            ))}
          </nav>
          <ScrollArea className="min-w-0 flex-1" viewportProps={{ className: 'p-6' }}>
            <h2 className="mb-2 text-base font-semibold">{active.label}</h2>
            {active.id === 'model' && <ModelSettingsPanel />}
            {active.id === 'trading' && (
              <TradingDefaults initial={defaults} onSaved={onDefaultsSaved} />
            )}
            {active.id === 'appearance' && (
              <SettingRow label="Theme" description="Light, dark, or follow this computer.">
                <div
                  className="flex gap-1 rounded-lg bg-muted p-0.5"
                  role="group"
                  aria-label="Theme"
                >
                  {(
                    [
                      ['light', 'Light', Sun],
                      ['dark', 'Dark', Moon],
                      ['system', 'System', Monitor],
                    ] as const
                  ).map(([value, label, Icon]) => (
                    <Button
                      key={value}
                      variant={theme === value ? 'outline' : 'ghost'}
                      size="sm"
                      aria-pressed={theme === value}
                      onClick={() => onSetTheme(value)}
                    >
                      <Icon aria-hidden="true" />
                      {label}
                    </Button>
                  ))}
                </div>
              </SettingRow>
            )}
            {active.id === 'about' && <About />}
          </ScrollArea>
        </div>
      </DialogContent>
    </Dialog>
  );
}
