// Paridade: as mesmas rotas no servidor Node (referência) e no Rust devolvem o mesmo JSON.
// Uso: node bench/parity.mjs <porta-node> <porta-rust>
// Os dois servidores precisam estar no ar, cada um com sua cópia do mesmo banco.
import { isDeepStrictEqual } from "node:util";

const [a, b] = process.argv.slice(2).map((p) => `http://127.0.0.1:${p}`);
const get = async (base, path) => {
  const r = await fetch(base + path);
  return { status: r.status, body: await r.json().catch(() => null) };
};

const chats = (await get(a, "/api/chats")).body;
const paths = ["/api/chats", "/api/state", "/api/contacts", "/api/labels", "/api/quick-replies", "/api/starred"];
for (const q of ["obrigado", "aeroporto", "motorista amanhã", "R$ 1.500", "ção", "joão", "", "  ", "a", "guarulhos 10h"]) paths.push(`/api/search?q=${encodeURIComponent(q)}`);
for (const c of chats) {
  const jid = encodeURIComponent(c.jid);
  paths.push(`/api/chats/${jid}`, `/api/chats/${jid}/messages?limit=500`);
}
for (const c of chats.slice(0, 40)) {
  const jid = encodeURIComponent(c.jid);
  const msgs = (await get(a, `/api/chats/${jid}/messages?limit=500`)).body;
  if (msgs.length) {
    paths.push(`/api/chats/${jid}/messages?before=${msgs[0].at}&limit=80`);
    paths.push(`/api/chats/${jid}/messages?around=${encodeURIComponent(msgs[Math.floor(msgs.length / 2)].id)}`);
  }
  paths.push(`/api/chats/${jid}/search?q=ok`);
}
paths.push("/api/chats/naoexiste%40s.whatsapp.net/messages", "/api/rota-inexistente");

let fails = 0;
const diff = (x, y, at = "$") => {
  if (isDeepStrictEqual(x, y)) return null;
  if (typeof x !== "object" || typeof y !== "object" || x === null || y === null) return `${at}: ${JSON.stringify(x)?.slice(0, 120)} != ${JSON.stringify(y)?.slice(0, 120)}`;
  for (const k of new Set([...Object.keys(x), ...Object.keys(y)])) {
    const d = diff(x[k], y[k], `${at}.${k}`);
    if (d) return d;
  }
  return null;
};
for (const p of paths) {
  const [x, y] = await Promise.all([get(a, p), get(b, p)]);
  const d = x.status !== y.status ? `status ${x.status} != ${y.status}` : diff(x.body, y.body);
  if (d) {
    fails++;
    if (fails <= Number(process.env.SHOW ?? 15)) console.log(`DIFERENTE ${p}\n  ${d}`);
  }
}
console.log(`${paths.length} rotas comparadas, ${fails} diferenças`);
process.exit(fails ? 1 : 0);
