// Benchmark do servidor do Inbox (Node atual ou Rust novo) contra uma cópia do banco.
// Uso: node bench/bench.mjs <rótulo> <porta> <comando> [args...]
// O servidor precisa ler DATA_DIR e PORT do ambiente e rodar com WA_DISABLED=1.
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";

const [label, portArg, cmd, ...args] = process.argv.slice(2);
const port = Number(portArg);
const base = `http://127.0.0.1:${port}`;
const env = { ...process.env, PORT: String(port), WA_DISABLED: "1" };

const rssMb = (pid) => {
  if (process.platform !== "linux") return { rss: 0, peak: 0 };
  const status = readFileSync(`/proc/${pid}/status`, "utf8");
  const kb = (key) => Number(status.match(new RegExp(`${key}:\\s+(\\d+)`))?.[1] ?? 0);
  return { rss: kb("VmRSS") / 1024, peak: kb("VmHWM") / 1024 };
};
// Soma processos filhos (o Node não tem, mas um shell intermediário teria).
const treeRss = (pid) => {
  let total = rssMb(pid);
  try {
    const kids = readFileSync(`/proc/${pid}/task/${pid}/children`, "utf8").trim().split(/\s+/).filter(Boolean);
    for (const k of kids) {
      const r = treeRss(Number(k));
      total = { rss: total.rss + r.rss, peak: total.peak + r.peak };
    }
  } catch {}
  return total;
};

const t0 = performance.now();
const child = spawn(cmd, args, { env, stdio: ["ignore", "ignore", "inherit"] });
let startup = null;
while (startup === null) {
  try {
    const r = await fetch(`${base}/api/state`);
    if (r.ok) startup = performance.now() - t0;
  } catch {}
  if (startup === null) await new Promise((r) => setTimeout(r, 5));
  if (performance.now() - t0 > 30000) throw new Error("servidor não subiu em 30 s");
}
const idle = treeRss(child.pid);

const get = async (path) => {
  const s = performance.now();
  const r = await fetch(base + path);
  const body = await r.arrayBuffer();
  if (!r.ok) throw new Error(`${path} -> ${r.status} ${Buffer.from(body).toString().slice(0, 200)}`);
  return { ms: performance.now() - s, bytes: body.byteLength, body };
};

const chats = JSON.parse(Buffer.from((await get("/api/chats")).body).toString());
// Conversas mais movimentadas para pesar a rota de mensagens.
const busy = chats.slice(0, 20).map((c) => c.jid);
const scenarios = {
  "chats": () => "/api/chats",
  "messages(80)": (i) => `/api/chats/${encodeURIComponent(busy[i % busy.length])}/messages?limit=80`,
  "search": (i) => `/api/search?q=${["obrigado", "aeroporto", "motorista", "amanhã", "valor"][i % 5]}`,
  "contacts": () => "/api/contacts",
  "state": () => "/api/state",
  "labels": () => "/api/labels",
};
const N = Number(process.env.BENCH_N ?? 200);
const pct = (xs, p) => xs.sort((a, b) => a - b)[Math.min(xs.length - 1, Math.floor((p / 100) * xs.length))];
const results = { label, startupMs: +startup.toFixed(1), idleRssMb: +idle.rss.toFixed(1), routes: {} };
for (const [name, path] of Object.entries(scenarios)) {
  for (let i = 0; i < 10; i++) await get(path(i)); // aquecimento
  const times = [];
  let bytes = 0;
  const s = performance.now();
  for (let i = 0; i < N; i++) {
    const r = await get(path(i));
    times.push(r.ms);
    bytes = r.bytes;
  }
  const total = performance.now() - s;
  results.routes[name] = { p50: +pct(times, 50).toFixed(2), p95: +pct(times, 95).toFixed(2), rps: +((N / total) * 1000).toFixed(0), bytes };
}
// Carga concorrente: 16 clientes pedindo a lista e mensagens ao mesmo tempo.
{
  const s = performance.now();
  let n = 0;
  await Promise.all(
    Array.from({ length: 16 }, async (_, w) => {
      for (let i = 0; i < 50; i++, n++) await get(i % 2 ? scenarios["messages(80)"](w + i) : "/api/chats");
    }),
  );
  results.concurrentRps = +((n / (performance.now() - s)) * 1000).toFixed(0);
}
const after = treeRss(child.pid);
results.loadRssMb = +after.rss.toFixed(1);
results.peakRssMb = +after.peak.toFixed(1);
child.kill("SIGTERM");
console.log(JSON.stringify(results, null, 2));
process.exit(0);
