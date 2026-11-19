import { useEffect, useRef, useState, type PointerEvent, type WheelEvent } from 'react';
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
const AXIS = 68;
const TIME_AXIS = 22;
const VOLUME = 56;

function useSize<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const observer = new ResizeObserver(([entry]) =>
      setSize({ width: entry.contentRect.width, height: entry.contentRect.height }),
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, size] as const;
}

/** Candles, volume, EMA 9/21 and simulated fills, sized to its container.
 * Scroll to zoom, drag to pan. While an agent runs, candles after
 * `progressIndex` are dimmed; `highlight` marks one candle by close time. */
export function PriceChart({
  snapshot,
  executions,
  progressIndex,
  highlight,
  showEma,
}: {
  snapshot: Snapshot;
  executions: Execution[];
  progressIndex?: number;
  highlight?: number | null;
  showEma: boolean;
}) {
  const { candles } = snapshot;
  const [ref, { width, height }] = useSize<HTMLDivElement>();
  const [count, setCount] = useState(Math.min(120, candles.length));
  const [offset, setOffset] = useState(0);
  const [pointer, setPointer] = useState<{ x: number; y: number } | null>(null);
  const drag = useRef<{ x: number; offset: number } | null>(null);

  const total = candles.length;
  const shown = Math.max(Math.min(10, total), Math.min(count, total));
  const end = total - Math.min(offset, total - shown);
  const start = end - shown;
  const visible = candles.slice(start, end);
  const closes = candles.map((c) => c.close);
  const fast = emaSeries(closes, 9).slice(start, end);
  const slow = emaSeries(closes, 21).slice(start, end);

  const plotWidth = Math.max(0, width - AXIS);
  const priceBottom = Math.max(0, height - TIME_AXIS - VOLUME - 8);
  const step = plotWidth / Math.max(1, visible.length);
  const values = [
    ...visible.flatMap((c) => [c.high, c.low]),
    ...(showEma ? [...fast, ...slow] : []),
  ];
  const low = Math.min(...values);
  const high = Math.max(...values);
  const pad = Math.max((high - low) * 0.06, high * 0.0005);
  const floor = low - pad;
  const range = high - low + 2 * pad;
  const x = (i: number) => (i + 0.5) * step;
  const y = (v: number) => 8 + (1 - (v - floor) / range) * (priceBottom - 8);
  const priceAt = (py: number) => floor + (1 - (py - 8) / (priceBottom - 8)) * range;
  const volumeTop = height - TIME_AXIS - VOLUME;
  const volumeMax = Math.max(...visible.map((c) => c.volume), 1);
  const cursor = progressIndex === undefined ? -1 : progressIndex - start;
  const hoverIndex =
    pointer && pointer.x < plotWidth
      ? Math.min(visible.length - 1, Math.max(0, Math.floor(pointer.x / step)))
      : null;
  const last = visible.at(-1);
  const line = (series: number[]) => series.map((v, i) => `${x(i)},${y(v)}`).join(' ');
  const fills = executions.filter((e) => e.status === 'filled');
  const body = Math.max(1, step * 0.62);
  const ticks = Array.from({ length: 6 }, (_, i) => floor + pad + ((range - 2 * pad) * i) / 5);
  const timeTicks = Math.max(2, Math.floor(plotWidth / 110));

  function onWheel(event: WheelEvent) {
    const next = Math.round(shown * (event.deltaY > 0 ? 1.15 : 1 / 1.15));
    setCount(Math.max(10, Math.min(total, next)));
  }
  function onPointerDown(event: PointerEvent<SVGSVGElement>) {
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, offset };
  }
  function onPointerMove(event: PointerEvent<SVGSVGElement>) {
    const box = event.currentTarget.getBoundingClientRect();
    setPointer({ x: event.clientX - box.left, y: event.clientY - box.top });
    if (drag.current && step > 0) {
      const moved = Math.round((event.clientX - drag.current.x) / step);
      setOffset(Math.max(0, Math.min(total - shown, drag.current.offset + moved)));
    }
  }

  const hovered = hoverIndex === null ? null : visible[hoverIndex];
  const readout = hovered ?? last;

  return (
    <div ref={ref} className="relative h-full min-h-0 w-full">
      {readout && (
        <div className="pointer-events-none absolute top-1 left-2 z-10 flex flex-wrap gap-x-3 text-[11px] text-muted-foreground tabular-nums">
          <span>{date(readout.closed_at_ms)}</span>
          {(['open', 'high', 'low', 'close'] as const).map((key) => (
            <span key={key}>
              {key[0].toUpperCase()}{' '}
              <span
                className={readout.close >= readout.open ? 'text-emerald-500' : 'text-rose-500'}
              >
                {number(readout[key])}
              </span>
            </span>
          ))}
          {showEma && (
            <>
              <span style={{ color: FAST }}>
                EMA 9 {number(fast[hoverIndex ?? fast.length - 1])}
              </span>
              <span style={{ color: SLOW }}>
                EMA 21 {number(slow[hoverIndex ?? slow.length - 1])}
              </span>
            </>
          )}
        </div>
      )}
      {width > 0 && height > 0 && last && (
        <svg
          width={width}
          height={height}
          className="absolute inset-0 cursor-crosshair touch-none select-none"
          role="img"
          aria-label={`${snapshot.symbol} ${snapshot.interval} candles with simulated fills`}
          onWheel={onWheel}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={() => (drag.current = null)}
          onPointerLeave={() => {
            drag.current = null;
            setPointer(null);
          }}
        >
          {ticks.map((price) => (
            <g key={price}>
              <line
                x1={0}
                x2={plotWidth}
                y1={y(price)}
                y2={y(price)}
                className="stroke-border/60"
              />
              <text
                x={plotWidth + 8}
                y={y(price) + 4}
                className="fill-muted-foreground text-[10px] tabular-nums"
              >
                {number(price)}
              </text>
            </g>
          ))}
          {Array.from({ length: timeTicks }, (_, i) => {
            const index = Math.round(((visible.length - 1) * (i + 0.5)) / timeTicks);
            return (
              <g key={i}>
                <line
                  x1={x(index)}
                  x2={x(index)}
                  y1={0}
                  y2={height - TIME_AXIS}
                  className="stroke-border/40"
                />
                <text
                  x={x(index)}
                  y={height - 7}
                  textAnchor="middle"
                  className="fill-muted-foreground text-[10px]"
                >
                  {time(visible[index].closed_at_ms)}
                </text>
              </g>
            );
          })}
          <line x1={plotWidth} x2={plotWidth} y1={0} y2={height} className="stroke-border" />
          <line
            x1={0}
            x2={width}
            y1={height - TIME_AXIS}
            y2={height - TIME_AXIS}
            className="stroke-border"
          />
          {visible.map((c, i) => {
            const color = c.close >= c.open ? UP : DOWN;
            const v = (c.volume / volumeMax) * (VOLUME - 6);
            const dim = progressIndex !== undefined && i > cursor;
            return (
              <g key={c.closed_at_ms} opacity={dim ? 0.2 : 1}>
                {highlight === c.closed_at_ms && (
                  <rect
                    x={x(i) - step / 2}
                    width={step}
                    y={0}
                    height={height - TIME_AXIS}
                    className="fill-primary/10"
                  />
                )}
                <rect
                  x={x(i) - body / 2}
                  y={volumeTop + VOLUME - v}
                  width={body}
                  height={v}
                  fill={color}
                  opacity={0.3}
                />
                <line x1={x(i)} x2={x(i)} y1={y(c.high)} y2={y(c.low)} stroke={color} />
                <rect
                  x={x(i) - body / 2}
                  y={Math.min(y(c.open), y(c.close))}
                  width={body}
                  height={Math.max(1, Math.abs(y(c.open) - y(c.close)))}
                  fill={color}
                />
              </g>
            );
          })}
          {showEma && (
            <>
              <polyline points={line(slow)} fill="none" stroke={SLOW} strokeWidth={1.3} />
              <polyline points={line(fast)} fill="none" stroke={FAST} strokeWidth={1.3} />
            </>
          )}
          {fills.map((fill) => {
            const i = visible.findIndex((c) => c.closed_at_ms === fill.fill_candle_closed_at_ms);
            if (i < 0) return null;
            const buy = fill.side === 'buy';
            const tip = buy ? y(visible[i].low) + 4 : y(visible[i].high) - 4;
            const dir = buy ? 1 : -1;
            return (
              <g key={`${fill.signal_at_ms}-${fill.side}`}>
                <path d={`M${x(i)},${tip} l-6,${dir * 9} h12 z`} fill={buy ? UP : DOWN} />
                <text
                  x={x(i)}
                  y={tip + dir * 21}
                  textAnchor="middle"
                  className="text-[9px] font-semibold"
                  fill={buy ? UP : DOWN}
                >
                  {buy ? 'BUY' : 'SELL'}
                </text>
              </g>
            );
          })}
          {cursor >= 0 && cursor < visible.length - 1 && (
            <line
              x1={x(cursor) + step / 2}
              x2={x(cursor) + step / 2}
              y1={0}
              y2={height - TIME_AXIS}
              className="stroke-primary"
              strokeDasharray="4 3"
            />
          )}
          <line
            x1={0}
            x2={plotWidth}
            y1={y(last.close)}
            y2={y(last.close)}
            stroke={last.close >= last.open ? UP : DOWN}
            strokeDasharray="2 3"
            opacity={0.7}
          />
          <rect
            x={plotWidth}
            y={y(last.close) - 9}
            width={AXIS}
            height={18}
            fill={last.close >= last.open ? UP : DOWN}
          />
          <text
            x={plotWidth + 8}
            y={y(last.close) + 4}
            className="fill-white text-[10px] font-medium tabular-nums"
          >
            {number(last.close)}
          </text>
          {pointer && hoverIndex !== null && pointer.y < priceBottom && (
            <g className="pointer-events-none">
              <line
                x1={x(hoverIndex)}
                x2={x(hoverIndex)}
                y1={0}
                y2={height - TIME_AXIS}
                className="stroke-muted-foreground"
                strokeDasharray="3 3"
              />
              <line
                x1={0}
                x2={plotWidth}
                y1={pointer.y}
                y2={pointer.y}
                className="stroke-muted-foreground"
                strokeDasharray="3 3"
              />
              <rect
                x={plotWidth}
                y={pointer.y - 9}
                width={AXIS}
                height={18}
                className="fill-foreground"
              />
              <text
                x={plotWidth + 8}
                y={pointer.y + 4}
                className="fill-background text-[10px] tabular-nums"
              >
                {number(priceAt(pointer.y))}
              </text>
            </g>
          )}
        </svg>
      )}
    </div>
  );
}
