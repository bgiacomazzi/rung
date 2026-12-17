// What the browser runs need and Node has: a static file server that can
// be made to fail in chosen ways, and one headless Chrome driven over its
// DevTools protocol. No package is installed for either.

import { spawn, execFileSync } from 'node:child_process';
import { createReadStream, mkdtempSync, rmSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join, normalize, sep } from 'node:path';

const TYPES = {
  '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.json': 'application/json',
  '.svg': 'image/svg+xml', '.png': 'image/png', '.webmanifest': 'application/manifest+json',
};

export const sleep = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });

// Waits until `probe()` gives something truthy, and gives that.
export async function until(what, probe, { within = 30000, every = 100 } = {}) {
  const end = Date.now() + within;
  for (;;) {
    const found = await probe();
    if (found) return found;
    if (Date.now() > end) throw new Error(`waited ${within} ms for ${what}`);
    await sleep(every);
  }
}

// ---------------------------------------------------------------- the host

// Serves `folders` (address prefix -> folder) on 127.0.0.1. `host.folders`
// may be changed while it runs, as a host is when a new build is put on
// it. `host.fault(path)` may give, for a request: { status }, to answer
// with that status; { stall: true }, to accept the request and never
// answer; { cutAfter }, to drop the connection after that many bytes.
// `host.served` counts, by path, the full answers and the bytes sent;
// `host.cut`, the answers that were cut.
export async function startHost(folders) {
  const host = { folders, fault: () => null, served: new Map(), cut: 0, port: 0, sockets: new Set(), server: null };
  const count = (path, bytes, whole) => {
    const seen = host.served.get(path) || { whole: 0, notModified: 0, bytes: 0 };
    host.served.set(path, { whole: seen.whole + (whole ? 1 : 0), notModified: seen.notModified + (whole ? 0 : 1), bytes: seen.bytes + bytes });
  };
  const answer = (request, response) => {
    const path = decodeURIComponent(new URL(request.url, 'http://host').pathname);
    const fault = host.fault(path, request) || {};
    if (fault.stall) return;
    if (fault.status) {
      response.writeHead(fault.status).end();
      return;
    }
    const prefix = Object.keys(host.folders).sort((a, b) => b.length - a.length).find((candidate) => path.startsWith(candidate));
    const below = normalize(path.slice((prefix || '').length) || 'index.html');
    const file = prefix && !below.startsWith('..') ? join(host.folders[prefix], below.endsWith(sep) ? join(below, 'index.html') : below) : null;
    let stat = null;
    try { stat = file && statSync(file); } catch { /* no such file */ }
    if (stat && stat.isDirectory()) {
      response.writeHead(404).end();
      return;
    }
    if (!stat) {
      response.writeHead(404).end();
      return;
    }
    const etag = `"${stat.size}-${stat.mtimeMs}"`;
    if (request.headers['if-none-match'] === etag && fault.cutAfter == null) {
      count(path, 0, false);
      response.writeHead(304, { ETag: etag }).end();
      return;
    }
    response.writeHead(200, { 'Content-Type': TYPES[extname(file)] || 'application/octet-stream', 'Content-Length': stat.size, ETag: etag, 'Cache-Control': 'no-cache' });
    let sent = 0;
    const stream = createReadStream(file);
    stream.on('data', (chunk) => {
      sent += chunk.length;
      if (fault.cutAfter != null && sent > fault.cutAfter) {
        stream.destroy();
        response.destroy();
        host.cut += 1;
      }
    });
    stream.on('end', () => count(path, sent, true));
    stream.pipe(response);
  };
  host.up = () => new Promise((resolve) => {
    host.server = createServer(answer);
    host.server.on('connection', (socket) => {
      host.sockets.add(socket);
      socket.on('close', () => host.sockets.delete(socket));
    });
    host.server.listen(host.port, '127.0.0.1', () => {
      host.port = host.server.address().port;
      host.url = `http://127.0.0.1:${host.port}/`;
      resolve();
    });
  });
  // The host cannot be reached: nothing listens, and what was open is cut.
  host.down = () => new Promise((resolve) => {
    for (const socket of host.sockets) socket.destroy();
    host.server.close(() => resolve());
  });
  await host.up();
  return host;
}

// ---------------------------------------------------------------- the browser

const CHROME = process.env.CHROME || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';

// What a Chrome needs besides, where it runs: on a machine with no display
// of its own, `--no-sandbox --disable-gpu`.
const CHROME_ARGS = (process.env.CHROME_ARGS || '').split(' ').filter(Boolean);

// One headless Chrome and the protocol to it. It has a profile of its own,
// which goes when it stops; given `profile`, a folder, it uses that and
// leaves it, as a person's browser keeps theirs from one start to the next.
export async function startChrome({ profile: kept = null } = {}) {
  const profile = kept || mkdtempSync(join(tmpdir(), 'rung-browser-'));
  const child = spawn(CHROME, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--no-first-run',
    '--no-default-browser-check', '--disable-extensions', '--window-size=1400,900', ...CHROME_ARGS, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
  const address = await new Promise((resolve, reject) => {
    let text = '';
    child.stderr.on('data', (chunk) => {
      text += chunk;
      const found = /DevTools listening on (ws:\/\/\S+)/.exec(text);
      if (found) resolve(found[1]);
    });
    child.on('exit', () => reject(new Error(`Chrome did not start: ${text}`)));
  });
  const socket = new WebSocket(address);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  let nextId = 1;
  const waiting = new Map();
  const listeners = new Set();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id) {
      const asked = waiting.get(message.id);
      waiting.delete(message.id);
      if (message.error) asked.reject(new Error(`${asked.method}: ${message.error.message}`));
      else asked.resolve(message.result);
    } else {
      for (const listener of listeners) listener(message);
    }
  };
  const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
    const id = nextId++;
    waiting.set(id, { resolve, reject, method });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });

  // Resident memory of this Chrome and every process it started, in MB.
  const memory = () => {
    const rows = execFileSync('ps', ['-axo', 'pid=,ppid=,rss=']).toString().trim().split('\n').map((row) => row.trim().split(/\s+/).map(Number));
    const family = new Set([child.pid]);
    for (let grew = true; grew;) {
      grew = false;
      for (const [pid, parent] of rows) if (family.has(parent) && !family.has(pid)) { family.add(pid); grew = true; }
    }
    return Math.round(rows.filter(([pid]) => family.has(pid)).reduce((sum, row) => sum + row[2], 0) / 1024);
  };

  // A tab. Its workers are attached to as they start, so that a run can
  // count them and reach into one.
  async function openPage(url) {
    const { targetId } = await send('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
    const page = { workers: new Map(), errors: [], console: [] };
    const listener = (message) => {
      if (message.method === 'Target.attachedToTarget' && message.sessionId === sessionId) {
        const { sessionId: worker, targetInfo } = message.params;
        page.workers.set(worker, targetInfo.url.split('/').pop());
        send('Runtime.runIfWaitingForDebugger', {}, worker).catch(() => {});
      } else if (message.method === 'Target.detachedFromTarget') {
        page.workers.delete(message.params.sessionId);
      } else if (message.sessionId === sessionId && message.method === 'Runtime.exceptionThrown') {
        page.errors.push(message.params.exceptionDetails.exception?.description || message.params.exceptionDetails.text);
      } else if (message.sessionId === sessionId && message.method === 'Runtime.consoleAPICalled') {
        page.console.push(message.params.args.map((arg) => arg.value ?? arg.description).join(' '));
      }
    };
    listeners.add(listener);
    page.send = (method, params) => send(method, params, sessionId);
    await page.send('Page.enable');
    await page.send('Runtime.enable');
    await page.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
    // Runs `source`, an expression or the body of an async function, in the page.
    page.run = async (source) => {
      const expression = `(async () => { ${source.includes('return') ? source : `return (${source})`} })()`;
      const { result, exceptionDetails } = await page.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description || exceptionDetails.text);
      return result.value;
    };
    // Runs an expression in every worker of the page that runs `script`.
    page.inWorkers = async (script, expression) => {
      const chosen = [...page.workers].filter(([, name]) => name === script).map(([worker]) => worker);
      return Promise.all(chosen.map((worker) => send('Runtime.evaluate', { expression, returnByValue: true }, worker).then(({ result }) => result.value, () => null)));
    };
    page.workerCount = (script) => [...page.workers.values()].filter((name) => name === script).length;
    page.go = async (address) => {
      page.workers.clear();
      await page.send('Page.navigate', { url: address });
    };
    page.shot = async (file) => {
      const { data } = await page.send('Page.captureScreenshot', { format: 'png' });
      (await import('node:fs')).writeFileSync(file, Buffer.from(data, 'base64'));
    };
    page.close = async () => {
      listeners.delete(listener);
      await send('Target.closeTarget', { targetId });
    };
    if (url) await page.go(url);
    return page;
  }

  const exited = new Promise((resolve) => { child.on('exit', resolve); });
  const stop = async () => {
    socket.close();
    child.kill();
    await exited;
    // Chrome's other processes may still be writing as they end.
    if (!kept) rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  };
  // Quits as a person quits their browser: Chrome is asked to close, and
  // writes down what it keeps before it goes.
  const quit = async () => {
    await send('Browser.close').catch(() => {});
    await Promise.race([exited, sleep(10000)]);
    await stop();
  };
  return { openPage, memory, stop, quit, send };
}
