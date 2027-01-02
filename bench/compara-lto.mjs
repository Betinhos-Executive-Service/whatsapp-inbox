// TEMPORÁRIO: roda bench.mjs e o exemplo "abertura" alternando fat, thin e fat2 (o fat de novo, para medir o ruído).
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, rmSync } from "node:fs";
import { resolve } from "node:path";

const ROUNDS = 8;
const ext = process.platform === "win32" ? ".exe" : "";
const dir = { fat: "alvo-fat", thin: "alvo-thin", fat2: "alvo-fat" };
const bin = (v, name) => resolve(dir[v], "release", name + ext);
const run = (cmd, args, env = {}) => execFileSync(cmd, args, { encoding: "utf8", env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1e8 });

const model = resolve("modelo.db");
run(bin("fat", "examples/abertura"), ["gera", model]);
run(bin("fat", "examples/abertura"), ["mede", model]);

const data = {};
const add = (metric, v, n) => (((data[metric] ??= {})[v] ??= []).push(n));
const versions = Object.keys(dir);
for (let r = 0; r < ROUNDS; r++) {
  // A ordem gira a cada rodada, para nenhuma versão pegar sempre a máquina mais quente.
  for (let k = 0; k < versions.length; k++) {
    const v = versions[(r + k) % versions.length];
    const folder = resolve("dados");
    rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
    mkdirSync(folder);
    const db = resolve(folder, "inbox.db");
    copyFileSync(model, db);
    for (const line of run(bin(v, "examples/abertura"), ["mede", db]).trim().split(/\r?\n/)) {
      const [step, ms] = line.split("\t");
      add(`banco: ${step} (ms)`, v, Number(ms));
    }
    copyFileSync(model, db);
    for (const s of ["-wal", "-shm"]) rmSync(db + s, { force: true });
    const out = JSON.parse(run(process.execPath, ["bench/bench.mjs", v, String(38600 + r * 3 + k), bin(v, "inbox-server")], { DATA_DIR: folder, INBOX_ROOT: resolve("."), BENCH_N: "400" }));
    add("servidor: subir (ms)", v, out.startupMs);
    add("servidor: RAM parado (MB)", v, out.idleRssMb);
    add("servidor: 16 clientes (pedidos/s)", v, out.concurrentRps);
    for (const [route, m] of Object.entries(out.routes)) {
      add(`rota ${route} p50 (ms)`, v, m.p50);
      add(`rota ${route} p95 (ms)`, v, m.p95);
    }
  }
}
const median = (xs) => { const s = [...xs].sort((a, b) => a - b), m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
const pct = (a, b) => (b ? `${((a / b - 1) * 100).toFixed(1)}%` : "-");
for (const [metric, x] of Object.entries(data)) {
  const [fat, thin, fat2] = versions.map((v) => median(x[v]));
  console.log(`MEDIDA | ${metric} | ${fat} | ${thin} | ${fat2} | thin ${pct(thin, fat)} | ruído ${pct(fat2, fat)}`);
}
