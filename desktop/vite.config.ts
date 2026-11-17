import { defineConfig, type Connect, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { execFile, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import type { IncomingMessage, ServerResponse } from 'node:http';
import path from 'node:path';

const execute = promisify(execFile);
const root = fileURLToPath(new URL('..', import.meta.url));
const cli = path.join(root, 'target/debug/ant-trader');
const ORIGIN = 'http://127.0.0.1:1420';

const finite = (value: unknown, name: string) => {
  const number = Number(value);
  if (!Number.isFinite(number)) throw new Error(`${name} must be a number.`);
  return String(number);
};

async function body(request: IncomingMessage) {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of request) {
    size += chunk.length;
    if (size > 256 * 1024) throw new Error('Request is too large.');
    chunks.push(Buffer.from(chunk));
  }
  return JSON.parse(Buffer.concat(chunks).toString());
}

function json(response: ServerResponse, status: number, value: unknown) {
  response.statusCode = status;
  response.setHeader('Content-Type', 'application/json');
  response.end(JSON.stringify(value));
}

/** Pipes a CLI process's JSON lines to the response; an error becomes a final
 * `{"type":"error"}` line. Closing the request stops the process. */
function stream(response: ServerResponse, args: string[], stdin: string | null, done: () => void) {
  const child = spawn(cli, args, { cwd: root });
  response.setHeader('Content-Type', 'application/x-ndjson');
  let stderr = '';
  child.stdout.pipe(response, { end: false });
  child.on('error', (error) => {
    stderr = error.message;
  });
  child.stderr.on('data', (chunk) => {
    stderr = (stderr + chunk).slice(-4000);
  });
  if (stdin !== null) child.stdin.end(stdin);
  const stop = () => child.kill();
  response.on('close', stop);
  child.on('close', (code) => {
    response.off('close', stop);
    if (code !== 0)
      response.write(
        JSON.stringify({
          type: 'error',
          error: stderr.trim().replace(/^Error: /, '') || 'Stopped.',
        }) + '\n',
      );
    response.end();
    done();
  });
}

type Handler = (request: IncomingMessage, response: ServerResponse) => Promise<void>;
const guarded =
  (method: string, handler: Handler): Connect.NextHandleFunction =>
  (request, response) => {
    response.setHeader('Cache-Control', 'no-store');
    if (request.method !== method) return json(response, 405, {});
    // Same-origin requests from the local workspace only.
    if (request.headers.origin && request.headers.origin !== ORIGIN) return json(response, 403, {});
    handler(request, response).catch((error) =>
      json(response, 400, { error: (error as Error).message }),
    );
  };

// Local development only: the browser preview runs the same Rust CLI the
// desktop app links. Runs are saved in the repository's `journals/` folder.
function rustPreview(): Plugin {
  let agentBusy = false;
  let askBusy = false;
  return {
    name: 'rust-trader-preview',
    configureServer(server) {
      server.middlewares.use(
        '/api/runs',
        guarded('GET', async (request, response) => {
          const id = decodeURIComponent((request.url ?? '/').slice(1));
          const args = id ? ['runs', '--show', id] : ['runs'];
          try {
            const { stdout } = await execute(cli, args, { cwd: root, maxBuffer: 64 * 1024 * 1024 });
            response.setHeader('Content-Type', 'application/json');
            response.end(stdout);
          } catch (error) {
            const failure = error as { stderr?: string; message?: string };
            json(response, 404, { error: failure.stderr?.trim() || failure.message });
          }
        }),
      );

      server.middlewares.use(
        '/api/agent',
        guarded('POST', async (request, response) => {
          if (agentBusy) return json(response, 409, { error: 'A run is already in progress.' });
          const input = await body(request);
          if (!['synthetic', 'binance_th'].includes(input.source))
            throw new Error('Choose a data source.');
          if (!['llm', 'baseline'].includes(input.decider)) throw new Error('Choose a decider.');
          const config = input.config;
          const args = [
            'agent',
            '--yes',
            '--events',
            'json',
            '--decider',
            input.decider,
            '--symbol',
            String(input.symbol),
            '--interval',
            String(input.interval),
            '--limit',
            finite(input.limit, 'Candles'),
            '--warmup',
            finite(config.warmup, 'Warmup'),
            '--window',
            finite(config.window, 'Context'),
            '--starting-cash',
            finite(config.starting_cash, 'Starting cash'),
            '--max-order',
            finite(config.risk.max_order_quote, 'Max order'),
            '--min-order',
            finite(config.risk.min_order_quote, 'Min order'),
            '--max-position-pct',
            finite(config.risk.max_position_fraction * 100, 'Max position'),
            '--fee-bps',
            finite(config.fee_bps, 'Fee'),
            '--slippage-bps',
            finite(config.slippage_bps, 'Slippage'),
          ];
          if (input.model) args.push('--model', String(input.model).slice(0, 100));
          if (!config.anonymize) args.push('--no-anonymize');
          if (input.source === 'synthetic') args.push('--demo');
          agentBusy = true;
          stream(response, args, null, () => (agentBusy = false));
        }),
      );

      server.middlewares.use(
        '/api/ask',
        guarded('POST', async (request, response) => {
          if (askBusy) return json(response, 409, { error: 'The agent is already answering.' });
          const input = await body(request);
          const args = ['ask', '--run', String(input.run)];
          if (input.model) args.push('--model', String(input.model).slice(0, 100));
          const stdin = JSON.stringify({
            question: String(input.question),
            history: input.history ?? [],
          });
          askBusy = true;
          stream(response, args, stdin, () => (askBusy = false));
        }),
      );
    },
  };
}

export default defineConfig({
  plugins: [react(), tailwindcss(), rustPreview()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/target/**'] },
  },
  build: { target: 'es2022' },
});
