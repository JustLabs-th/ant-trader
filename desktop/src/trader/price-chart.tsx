import { useState } from 'react';
import { Minus, Plus } from 'lucide-react';
import { Button } from '@/components/ui/button';
import type { Execution, Snapshot } from './types';
import { date, number, time } from './format';

/** EMA seeded with the first close, matching the Rust engine. */
export function emaSeries(closes: number[], period: number): number[] {
  const weight = 2 / (period + 1);
  const values: number[] = [];
  closes.forEach((close, i) =>
    values.push(i ? values[i - 1] * (1 - weight) + close * weight : close),
  );
  return values;
}

const UP = 'var(--color-emerald-500)';
const DOWN = 'var(--color-rose-500)';
const FAST = 'var(--color-amber-500)';
const SLOW = 'var(--color-violet-500)';

/** Candles with EMA 9/21, volume and simulated fills. While an agent runs,
 * candles after `progressIndex` are dimmed. */
export function PriceChart({
  snapshot,
  executions,
  progressIndex,
}: {
  snapshot: Snapshot;
  executions: Execution[];
  progressIndex?: number;
}) {
  const { candles } = snapshot;
  const [count, setCount] = useState(Math.min(120, candles.length));
  const [hover, setHover] = useState<number | null>(null);
  const start = Math.max(0, candles.length - count);
  const visible = candles.slice(start);
  const closes = candles.map((c) => c.close);
  const fast = emaSeries(closes, 9).slice(start);
  const slow = emaSeries(closes, 21).slice(start);
  const selected = visible[hover ?? visible.length - 1];
  const values = [...visible.flatMap((c) => [c.high, c.low]), ...fast, ...slow];
  const low = Math.min(...values);
  const high = Math.max(...values);
  const pad = Math.max((high - low) * 0.08, high * 0.0005);
  const floor = low - pad;
  const range = high - low + 2 * pad;
  const width = 1000;
  const plotWidth = 930;
  const top = 8;
  const bottom = 230;
  const step = plotWidth / visible.length;
  const x = (i: number) => (i + 0.5) * step;
  const y = (v: number) => top + (1 - (v - floor) / range) * (bottom - top);
  const volumeMax = Math.max(...visible.map((c) => c.volume), 1);
  const cursor = progressIndex === undefined ? -1 : progressIndex - start;
  const line = (series: number[]) => series.map((v, i) => `${x(i)},${y(v)}`).join(' ');
  const fills = executions.filter((e) => e.status === 'filled');

  return (
    <section aria-label="Price chart" className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground tabular-nums">
        <span className="font-medium text-foreground">
          {snapshot.symbol} · {snapshot.interval}
        </span>
        <span>{date(selected.closed_at_ms)} UTC</span>
        {(['open', 'high', 'low', 'close'] as const).map((key) => (
          <span key={key}>
            {key[0].toUpperCase()} <span className="text-foreground">{number(selected[key])}</span>
          </span>
        ))}
        <span className="flex items-center gap-1">
          <i className="inline-block h-0.5 w-3" style={{ background: FAST }} /> EMA 9
        </span>
        <span className="flex items-center gap-1">
          <i className="inline-block h-0.5 w-3" style={{ background: SLOW }} /> EMA 21
        </span>
        <span className="ml-auto flex items-center gap-1">
          <Button
            variant="ghost"
            size="icon-xs"
            aria-label="Show more candles"
            disabled={count >= candles.length}
            onClick={() => setCount(Math.min(candles.length, count + 30))}
          >
            <Minus />
          </Button>
          {visible.length} bars
          <Button
            variant="ghost"
            size="icon-xs"
            aria-label="Show fewer candles"
            disabled={count <= Math.min(20, candles.length)}
            onClick={() => setCount(Math.max(Math.min(20, candles.length), count - 30))}
          >
            <Plus />
          </Button>
        </span>
      </div>
      <svg
        viewBox={`0 0 ${width} 262`}
        preserveAspectRatio="none"
        className="h-56 w-full select-none"
        role="img"
        aria-label={`${snapshot.symbol} candles with EMA 9 and 21 and simulated fills`}
        onPointerMove={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          const at = ((event.clientX - box.left) / box.width) * width;
          setHover(Math.max(0, Math.min(visible.length - 1, Math.floor(at / step))));
        }}
        onPointerLeave={() => setHover(null)}
      >
        {[0, 1, 2, 3].map((i) => {
          const price = floor + (range * (3 - i)) / 3;
          return (
            <g key={i}>
              <line
                x1="0"
                x2={plotWidth}
                y1={y(price)}
                y2={y(price)}
                className="stroke-border"
                strokeDasharray="2 4"
              />
              <text x={plotWidth + 6} y={y(price) + 3} className="fill-muted-foreground text-[9px]">
                {number(price)}
              </text>
            </g>
          );
        })}
        {[0, 1, 2, 3, 4].map((i) => {
          const index = Math.round(((visible.length - 1) * i) / 4);
          return (
            <text
              key={i}
              x={x(index)}
              y="258"
              textAnchor={i === 0 ? 'start' : i === 4 ? 'end' : 'middle'}
              className="fill-muted-foreground text-[9px]"
            >
              {time(visible[index].closed_at_ms)}
            </text>
          );
        })}
        {visible.map((c, i) => {
          const color = c.close >= c.open ? UP : DOWN;
          const volume = (c.volume / volumeMax) * 26;
          return (
            <g key={c.closed_at_ms} opacity={progressIndex !== undefined && i > cursor ? 0.25 : 1}>
              <rect
                x={x(i) - step * 0.3}
                y={246 - volume}
                width={Math.max(1, step * 0.6)}
                height={volume}
                fill={color}
                opacity="0.25"
              />
              <line x1={x(i)} x2={x(i)} y1={y(c.high)} y2={y(c.low)} stroke={color} />
              <rect
                x={x(i) - step * 0.3}
                y={Math.min(y(c.open), y(c.close))}
                width={Math.max(1, step * 0.6)}
                height={Math.max(1, Math.abs(y(c.open) - y(c.close)))}
                fill={color}
              />
            </g>
          );
        })}
        <polyline points={line(slow)} fill="none" stroke={SLOW} strokeWidth="1.4" />
        <polyline points={line(fast)} fill="none" stroke={FAST} strokeWidth="1.4" />
        {fills.map((fill) => {
          const i = visible.findIndex((c) => c.closed_at_ms === fill.fill_candle_closed_at_ms);
          if (i < 0) return null;
          const buy = fill.side === 'buy';
          const cy = buy ? y(visible[i].low) + 12 : y(visible[i].high) - 12;
          return (
            <g key={`${fill.signal_at_ms}-${fill.side}`}>
              <circle cx={x(i)} cy={cy} r="7" fill={buy ? UP : DOWN} />
              <text
                x={x(i)}
                y={cy + 3}
                textAnchor="middle"
                className="fill-white text-[8px] font-semibold"
              >
                {buy ? 'B' : 'S'}
              </text>
            </g>
          );
        })}
        {cursor >= 0 && cursor < visible.length - 1 ? (
          <line
            x1={x(cursor) + step / 2}
            x2={x(cursor) + step / 2}
            y1={top}
            y2="246"
            className="stroke-primary"
            strokeDasharray="3 3"
          />
        ) : null}
        {hover !== null ? (
          <line
            x1={x(hover)}
            x2={x(hover)}
            y1={top}
            y2="246"
            className="stroke-muted-foreground"
            strokeDasharray="2 2"
          />
        ) : null}
      </svg>
    </section>
  );
}
