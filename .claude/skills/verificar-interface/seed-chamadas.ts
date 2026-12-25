// Ligações fictícias para a vista "Ligações" (rode depois do seed.ts). `--muitas` soma 60 antigas, para "Mostrar mais".
// Uso (na raiz do projeto): node .claude/skills/verificar-interface/seed-chamadas.ts data [--muitas]
import { join, resolve } from "node:path";
import { Store } from "../../../server/db.ts";

const s = new Store(join(resolve(process.argv[2] ?? "data"), "inbox.db"));
const now = Date.now();
const jid = (n: number) => `551199000000${n}@s.whatsapp.net`;
const add = (chat: string, id: string, ago: number, fromMe: boolean, outcome: string, seconds: number | null, text: string) =>
  s.addMessage({
    chatJid: chat, rawJid: chat, id, fromMe, at: now - ago * 60_000, text, kind: "call",
    extra: JSON.stringify({ type: "call", video: false, outcome, seconds, group: chat.endsWith("@g.us"), outgoing: fromMe }),
  }, false);

add(jid(1), "call-1", 2, false, "missed", null, "Chamada de voz perdida");
add(jid(3), "call-2", 18, true, "connected", 184, "Chamada de voz · 3 min");
add(jid(2), "call-3", 75, false, "connected", 42, "Chamada de voz · 42 s");
add(jid(6), "call-4", 130, true, "missed", null, "Chamada de voz não atendida");
add(jid(4), "call-5", 1500, false, "rejected", null, "Chamada de voz recusada");
add("120363000000000001@g.us", "call-6", 1600, false, "missed", null, "Chamada de voz em grupo perdida");
add(jid(5), "call-7", 4400, false, "missed", null, "Chamada de voz perdida");
if (process.argv.includes("--muitas")) for (let i = 0; i < 60; i++) add(jid(2), `call-v${i}`, 6000 + i * 60, true, "connected", 30, "Chamada de voz · 30 s");
console.log("Ligações fictícias gravadas.");
