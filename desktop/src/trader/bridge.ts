// Talks to the Rust side: Tauri commands in the desktop app, or the local
// development bridge (vite.config.ts) in the browser preview.
import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import type { AgentJournal, AgentProgress, AgentRequest, ChatEvent, RunEntry } from './types';

async function get<T>(url: string): Promise<T> {
  const response = await fetch(url);
  const body = await response.json();
  if (!response.ok) throw new Error(body.error || `Request failed: ${url}`);
  return body;
}

/** Reads newline-delimited JSON from a streaming response. */
async function* lines(response: Response): AsyncGenerator<unknown> {
  if (!response.ok || !response.body) {
    const body = await response.json().catch(() => ({}));
    throw new Error(body.error || 'The request failed.');
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = '';
  for (;;) {
    const { value, done } = await reader.read();
    buffer += value ?? '';
    const parts = buffer.split('\n');
    buffer = done ? '' : parts.pop()!;
    for (const line of parts) if (line.trim()) yield JSON.parse(line);
    if (done) return;
  }
}

export function listRuns(): Promise<RunEntry[]> {
  return isTauri() ? invoke('list_runs') : get('/api/runs');
}

export function loadRun(id: string): Promise<AgentJournal> {
  return isTauri() ? invoke('load_run', { id }) : get(`/api/runs/${encodeURIComponent(id)}`);
}

/** Runs the agent and saves the run; resolves with the saved run's id and journal.
 * Aborting `signal` cancels the run. */
export async function runAgent(
  request: AgentRequest,
  onProgress: (progress: AgentProgress) => void,
  signal: AbortSignal,
): Promise<{ id: string; journal: AgentJournal }> {
  if (isTauri()) {
    let finish: (journal: AgentJournal) => void = () => {};
    const finished = new Promise<AgentJournal>((resolve) => (finish = resolve));
    const channel = new Channel<AgentProgress>();
    channel.onmessage = (message) => {
      if (message.type === 'finished') finish(message.journal);
      else onProgress(message);
    };
    const cancel = () => void invoke('cancel_agent');
    signal.addEventListener('abort', cancel, { once: true });
    try {
      const id = await invoke<string>('run_agent', { request, onProgress: channel });
      return { id, journal: await finished };
    } finally {
      signal.removeEventListener('abort', cancel);
    }
  }
  const response = await fetch('/api/agent', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(request),
    signal,
  });
  for await (const raw of lines(response)) {
    const message = raw as AgentProgress | { type: 'error'; error: string };
    if (message.type === 'error') throw new Error(message.error);
    if (message.type === 'finished') {
      if (!message.run_id) throw new Error('The run finished but was not saved.');
      return { id: message.run_id, journal: message.journal };
    }
    onProgress(message);
  }
  throw new Error('The agent stopped without a result.');
}

/** Asks about a saved run. The desktop app keeps the conversation itself; the
 * browser preview sends it back with each question (`history`). */
export async function askRun(
  id: string,
  question: string,
  model: string | null,
  onEvent: (event: ChatEvent) => void,
  history: { current: unknown[] },
  signal: AbortSignal,
): Promise<string> {
  if (isTauri()) {
    const channel = new Channel<ChatEvent>();
    channel.onmessage = onEvent;
    const stop = () => void invoke('stop_ask');
    signal.addEventListener('abort', stop, { once: true });
    try {
      return await invoke<string>('ask_run', { id, question, model, onEvent: channel });
    } finally {
      signal.removeEventListener('abort', stop);
    }
  }
  const response = await fetch('/api/ask', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ run: id, question, model, history: history.current }),
    signal,
  });
  let answer = '';
  for await (const raw of lines(response)) {
    const message = raw as
      ChatEvent | { type: 'error'; error: string } | { type: 'history'; history: unknown[] };
    if (message.type === 'error') throw new Error(message.error);
    if (message.type === 'history') history.current = message.history;
    else {
      if (message.type === 'done') answer = message.text;
      onEvent(message);
    }
  }
  return answer;
}
