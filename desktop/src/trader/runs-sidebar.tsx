import { LoaderCircle, Plus } from 'lucide-react';
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
} from '@/components/ui/sidebar';
import { number } from './format';
import type { RunEntry } from './types';

export function RunsSidebar({
  runs,
  activeId,
  live,
  onSelect,
  onNew,
}: {
  runs: RunEntry[];
  activeId: string | null;
  /** The run in progress, shown first. */
  live: { label: string; selected: boolean; onSelect: () => void } | null;
  onSelect: (id: string) => void;
  onNew: () => void;
}) {
  return (
    <Sidebar aria-label="Runs" className="top-11 h-[calc(100svh-2.75rem)] border-r-0">
      <SidebarHeader>
        <SidebarMenu>
          <SidebarMenuItem>
            <SidebarMenuButton onClick={onNew} className="h-8">
              <Plus aria-hidden="true" />
              <span>New run</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
        </SidebarMenu>
      </SidebarHeader>
      <SidebarContent>
        <SidebarGroup>
          <SidebarGroupLabel>Runs</SidebarGroupLabel>
          <SidebarMenu className="gap-px">
            {live && (
              <SidebarMenuItem>
                <SidebarMenuButton
                  isActive={live.selected}
                  onClick={live.onSelect}
                  className="h-auto py-1.5"
                >
                  <LoaderCircle className="animate-spin" aria-hidden="true" />
                  <span className="truncate">{live.label}</span>
                </SidebarMenuButton>
              </SidebarMenuItem>
            )}
            {runs.map((run) => {
              const pnl = run.starting_cash ? (run.equity / run.starting_cash - 1) * 100 : 0;
              return (
                <SidebarMenuItem key={run.id}>
                  <SidebarMenuButton
                    isActive={run.id === activeId}
                    onClick={() => onSelect(run.id)}
                    className="h-auto flex-col items-start gap-0 py-1.5 font-normal data-active:font-normal"
                  >
                    <span className="flex w-full items-baseline gap-2">
                      <span className="truncate">
                        {run.symbol} {run.interval}
                      </span>
                      <span
                        className={`ml-auto shrink-0 text-xs tabular-nums ${pnl >= 0 ? 'text-emerald-600 dark:text-emerald-400' : 'text-rose-600 dark:text-rose-400'}`}
                      >
                        {pnl >= 0 ? '+' : '−'}
                        {number(Math.abs(pnl))}%
                      </span>
                    </span>
                    <span className="w-full truncate text-xs text-muted-foreground">
                      {run.decider === 'ema_baseline' ? 'EMA baseline' : (run.model ?? 'AI agent')}{' '}
                      ·{' '}
                      {new Date(run.saved_ms).toLocaleString('en-GB', {
                        day: '2-digit',
                        month: 'short',
                        hour: '2-digit',
                        minute: '2-digit',
                      })}
                    </span>
                  </SidebarMenuButton>
                </SidebarMenuItem>
              );
            })}
            {!runs.length && !live && (
              <p className="px-2 py-1 text-xs text-muted-foreground">No runs yet.</p>
            )}
          </SidebarMenu>
        </SidebarGroup>
      </SidebarContent>
      <SidebarFooter>
        <p className="px-2 text-xs text-muted-foreground">Paper trading only. No real orders.</p>
      </SidebarFooter>
    </Sidebar>
  );
}
