// Trava de paridade Node × Rust: o contrato em tests/api-contract.json lista as rotas e as chaves de topo do
// /api/state. Aqui o Node tem de bater com ele; o teste contrato_de_paridade do rust/inbox-server confere o Rust
// contra o mesmo arquivo. Rota nova só no Node (como a tradução do PR #167) quebra um dos dois.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { startApp } from "../server/app.ts";
import { Store } from "../server/db.ts";
import { createHandler } from "../server/http.ts";
import { FAKE_TOKEN, fakeApi } from "./fake-api.ts";

const contract = JSON.parse(readFileSync(new URL("./api-contract.json", import.meta.url), "utf8")) as { stateKeys: string[]; routes: string[] };
const JID = "5511900000000@s.whatsapp.net";
const concrete = (path: string) => path.replace(":jid", encodeURIComponent(JID)).replace(":id", "X1");
const routes = contract.routes.map((r) => {
  const [method, path] = r.split(" ");
  return { method, path, url: concrete(path) };
});

/**
 * Rotas que o `server/http.ts` declara, lidas do código: `path === "..."`, `action === "..."` (sob
 * /api/chats/:jid) e `xMatch = path.match(/.../)`, cada uma com os métodos da mesma linha.
 */
function declaredRoutes(): { method: string | null; test: (method: string, url: string) => boolean; label: string }[] {
  const src = readFileSync(new URL("../server/http.ts", import.meta.url), "utf8");
  const body = src.slice(src.indexOf("async function route("), src.indexOf("// Arquivos da interface"));
  const lines = body.split("\n");
  const matchers = new Map<string, RegExp>();
  for (const m of body.matchAll(/const (\w+) = path\.match\((\/\^.*?\$\/)\);/g)) matchers.set(m[1], new RegExp(m[2].slice(1, -1)));
  const out: ReturnType<typeof declaredRoutes> = [];
  const methodsOf = (line: string) => [...line.matchAll(/method === "([A-Z]+)"/g)].map((m) => m[1]);
  const chat = matchers.get("chatMatch");
  for (const line of lines) {
    const methods = methodsOf(line);
    const each = (label: string, ok: (url: string) => boolean) => {
      for (const method of methods.length ? methods : [null]) out.push({ method, label: `${method ?? "*"} ${label}`, test: (m, url) => (!method || m === method) && ok(url) });
    };
    for (const m of line.matchAll(/path === "(\/api\/[^"]+)"/g)) each(m[1], (url) => url.split("?")[0] === m[1]);
    for (const m of line.matchAll(/action === "([^"]*)"/g)) {
      each(`/api/chats/:jid${m[1]}`, (url) => {
        const hit = chat?.exec(url);
        return !!hit && (hit[2] ?? "") === m[1];
      });
    }
    for (const [name, re] of matchers) {
      if (name === "chatMatch" || !new RegExp(`\\b${name}\\b`).test(line) || line.includes("path.match(")) continue;
      each(re.source, (url) => re.test(url));
    }
  }
  return out;
}

test("toda rota declarada no server/http.ts está no contrato", () => {
  const missing = declaredRoutes().filter((d) => !routes.some((r) => d.test(r.method, r.url)));
  assert.deepEqual(missing.map((d) => d.label), [], "rota do Node fora de tests/api-contract.json: inclua no contrato e implemente no Rust");
});

test("toda rota do contrato existe no servidor Node", async () => {
  const api = fakeApi(new Store(":memory:"));
  const server = createServer(createHandler(api));
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  api.port = (server.address() as AddressInfo).port;
  try {
    const unknown: string[] = [];
    for (const r of routes) {
      const res = await fetch(`http://127.0.0.1:${api.port}${r.url}`, {
        method: r.method,
        headers: { "x-inbox-token": FAKE_TOKEN, "content-type": "application/json" },
        body: r.method === "GET" ? undefined : "{}",
        signal: AbortSignal.timeout(5000),
      });
      const text = r.path === "/api/events" ? "" : await res.text();
      if (res.status === 404 && text.includes("Rota não encontrada")) unknown.push(`${r.method} ${r.path}`);
    }
    assert.deepEqual(unknown, []);
  } finally {
    server.close();
  }
});

test("chaves de topo do /api/state são as do contrato", async () => {
  const app = await startApp({ port: 0, dataDir: mkdtempSync(join(tmpdir(), "wi-contract-")), distDir: "dist", waDisabled: true });
  try {
    const state = (await (await fetch(`http://127.0.0.1:${app.port}/api/state`)).json()) as Record<string, unknown>;
    assert.deepEqual(Object.keys(state), contract.stateKeys);
  } finally {
    await app.close();
  }
});
