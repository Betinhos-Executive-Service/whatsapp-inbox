// Paridade de escrita: a mesma sequência de escritas (válidas e inválidas) no servidor Node (referência)
// e no Rust, comparando status e corpo de cada resposta, os eventos SSE e as leituras ao fim.
// Uso: node bench/parity-write.mjs <porta-node> <porta-rust>
// Os dois servidores sobem com WA_DISABLED=1, cada um com uma cópia nova do mesmo banco (sem chaves de IA no banco
// nem no ambiente), HOME temporário e CLAUDE_BIN apontando para `bench/claude-falso.sh` (cada um com o seu
// FAKE_CLAUDE_STATE): nada chama a rede nem o Claude Code real. Ver `bench/parity-ai-setup.sh`.
// FAST=1 não espera o timer de lembretes (30 s); SHOW=n mostra n diferenças (padrão 15).
import { createHash } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import { inflateRawSync } from "node:zlib";

const [a, b] = process.argv.slice(2).map((p) => `http://127.0.0.1:${p}`);
const bases = [a, b];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();

// ---- normalização: só o que o servidor carimba com a hora de agora
const isNow = (n) => Number.isFinite(n) && Math.abs(n - Date.now()) < 5 * 60_000 && n > 1.5e12;
const norm = (v) => {
  if (typeof v === "number") return isNow(v) ? "<agora>" : v;
  if (Array.isArray(v)) return v.map(norm);
  if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, norm(x)]));
  if (typeof v === "string") return v.replace(/\/data[NR]\//g, "/data/").replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z/g, "<iso>");
  return v;
};

// Zip: compara os arquivos (nome, tamanho e conteúdo), não os bytes da compressão.
const unzip = (buf) => {
  let eocd = buf.length - 22;
  while (eocd >= 0 && buf.readUInt32LE(eocd) !== 0x06054b50) eocd--;
  const count = buf.readUInt16LE(eocd + 10);
  let at = buf.readUInt32LE(eocd + 16);
  const files = [];
  for (let i = 0; i < count; i++) {
    const method = buf.readUInt16LE(at + 10);
    const csize = buf.readUInt32LE(at + 20);
    const nlen = buf.readUInt16LE(at + 28);
    const xlen = buf.readUInt16LE(at + 30);
    const clen = buf.readUInt16LE(at + 32);
    const local = buf.readUInt32LE(at + 42);
    const name = buf.subarray(at + 46, at + 46 + nlen).toString("utf8");
    const dataAt = local + 30 + buf.readUInt16LE(local + 26) + buf.readUInt16LE(local + 28);
    const raw = buf.subarray(dataAt, dataAt + csize);
    const data = method === 8 ? inflateRawSync(raw) : raw;
    files.push({ name, size: data.length, sha: createHash("sha256").update(data).digest("hex").slice(0, 16) });
    at += 46 + nlen + xlen + clen;
  }
  return files.sort((x, y) => (x.name < y.name ? -1 : 1));
};

const call = async (base, step) => {
  const headers = { ...(step.h ?? {}) };
  let body;
  if (step.raw !== undefined) body = step.raw;
  else if (step.b !== undefined) body = JSON.stringify(step.b);
  if (body !== undefined && !("content-type" in headers) && step.ct !== null) headers["content-type"] = step.ct ?? "application/json";
  if (step.m !== "GET" && body === undefined && step.ct !== null && !("content-type" in headers)) headers["content-type"] = "application/json";
  const r = await fetch(base + step.p, { method: step.m, headers, body });
  const buf = Buffer.from(await r.arrayBuffer());
  const type = r.headers.get("content-type") ?? "";
  let out;
  if (type.includes("json")) {
    try {
      out = norm(JSON.parse(buf.toString("utf8")));
    } catch {
      out = buf.toString("utf8");
    }
  } else if (type === "application/zip") out = unzip(buf);
  else if (type.startsWith("text/")) out = buf.toString("utf8");
  else out = `bytes:${buf.length}:${createHash("sha256").update(buf).digest("hex").slice(0, 16)}`;
  // MCP: o comando e o caminho do arquivo dependem do executável e da pasta de cada servidor; compara o resto.
  if (step.p.startsWith("/api/mcp/") && out && typeof out === "object" && "claudeFound" in out) {
    out = { claudeFound: out.claudeFound, registered: out.registered, command: typeof out.command, file: String(out.file).split("/").pop() };
  }
  return { status: r.status, type: type.split(";")[0], body: out };
};

// ---- SSE
const sse = (base) => {
  const events = [];
  const ctl = new AbortController();
  const done = (async () => {
    try {
      const r = await fetch(base + "/api/events", { signal: ctl.signal });
      const dec = new TextDecoder();
      let buf = "";
      for await (const chunk of r.body) {
        buf += dec.decode(chunk, { stream: true });
        let i;
        while ((i = buf.indexOf("\n\n")) >= 0) {
          const block = buf.slice(0, i);
          buf = buf.slice(i + 2);
          const ev = /^event: (.*)$/m.exec(block)?.[1];
          const data = /^data: (.*)$/m.exec(block)?.[1];
          if (!ev || ev === "ping") continue;
          let parsed = data;
          try {
            parsed = norm(JSON.parse(data));
          } catch {}
          events.push({ event: ev, data: parsed });
        }
      }
    } catch {}
  })();
  return { events, stop: () => ctl.abort(), done };
};

// ---- escolha das conversas (as duas bases têm o mesmo banco)
const chats = await (await fetch(a + "/api/chats")).json();
const pick = (f) => chats.find(f);
const A = pick((c) => !c.isGroup && c.unread > 0 && c.status === "aberta")?.jid ?? chats.find((c) => !c.isGroup).jid;
const B = chats.filter((c) => !c.isGroup && c.jid !== A)[1].jid;
const G = pick((c) => c.isGroup).jid;
const D = chats.filter((c) => !c.isGroup && c.jid !== A && c.jid !== B)[2].jid; // a que será apagada
const msgsA = await (await fetch(`${a}/api/chats/${encodeURIComponent(A)}/messages?limit=50`)).json();
const msgId = msgsA[msgsA.length - 1].id;
const e = encodeURIComponent;
const FUT = Date.now() + 5 * 86_400_000;
const NO = "5599999999999@s.whatsapp.net";

const c = (jid, action = "") => `/api/chats/${e(jid)}${action}`;
const S = []; // passos
const add = (m, p, b, extra = {}) => S.push({ m, p, b, ...extra });

// 1. conversa: status, etiquetas, nota, fixar, arquivar, silenciar, adiar, transcrição, não lida
for (const patch of [
  { status: "resolvida" },
  { status: "aguardando" },
  { status: "aberta" },
  { label: "Reserva" },
  { label: null },
  { extraLabels: ["Cotação", "Pessoal"] },
  { extraLabels: [] },
  { note: "nota de teste ção" },
  { note: null },
  { pinned: true },
  { pinned: false },
  { archived: true },
  { archived: false },
  { mutedUntil: FUT },
  { mutedUntil: null },
  { snoozedUntil: FUT },
  { snoozedUntil: null },
  { autoTranscribe: "on" },
  { autoTranscribe: "off" },
  { autoTranscribe: null },
  { markedUnread: true },
  { status: "resolvida", label: "Operação", note: "tudo junto", pinned: true },
  {},
]) add("PATCH", c(A), patch);
add("PATCH", c(B), { status: "resolvida" });
add("PATCH", c(G), { label: "Financeiro", archived: true });
add("PATCH", c(G), { archived: false });
// inválidos de PATCH
for (const bad of [
  { status: "x" },
  { status: 1 },
  { label: "" },
  { label: "Inexistente" },
  { label: 5 },
  { note: "n".repeat(5001) },
  { note: 3 },
  { extraLabels: ["Inexistente"] },
  { extraLabels: [""] },
  { extraLabels: ["x".repeat(31)] },
  { extraLabels: new Array(21).fill("Cotação") },
  { extraLabels: "Cotação" },
  { pinned: "sim" },
  { archived: 1 },
  { mutedUntil: 0 },
  { mutedUntil: -5 },
  { mutedUntil: 1.5 },
  { mutedUntil: "x" },
  { snoozedUntil: 1000 },
  { snoozedUntil: 0 },
  { autoTranscribe: "talvez" },
  { markedUnread: "x" },
  [],
  null,
  "texto",
  42,
  { status: "aberta", desconhecido: true },
]) add("PATCH", c(A), bad);
add("PATCH", c(NO), { status: "aberta" });
add("PATCH", c("sem-arroba"), { status: "aberta" });
add("PATCH", c(A), undefined, { raw: "{quebrado" });
add("PATCH", c(A), undefined, { raw: "" });
add("PATCH", c(A), undefined, { raw: "x".repeat(70_000) });
add("PATCH", c(A), { status: "aberta" }, { ct: "text/plain" });
add("PATCH", "/api/chats/%E0%A4%A", { status: "aberta" });
add("PATCH", c(A), { markedUnread: false }); // precisa do WhatsApp

// 2. lembretes
add("POST", c(A, "/reminders"), { dueAt: FUT, text: "ligar ção" });
add("POST", c(A, "/reminders"), { dueAt: FUT + 1000 });
add("POST", c(B, "/reminders"), { dueAt: 1, text: "vencido" }); // dispara no timer de 30 s
add("POST", c(B, "/reminders"), { dueAt: FUT, text: "  com espaços  " });
add("GET", c(A, "/reminders"));
add("GET", c(B, "/reminders"));
for (const bad of [{}, { dueAt: 0 }, { dueAt: -1 }, { dueAt: 1.5 }, { dueAt: "x" }, { dueAt: FUT, text: "t".repeat(301) }, { dueAt: FUT, text: 5 }, [], null]) add("POST", c(A, "/reminders"), bad);
add("POST", c(NO, "/reminders"), { dueAt: FUT });
add("GET", c(NO, "/reminders"));
add("POST", "/api/reminders/1/done", {});
add("POST", "/api/reminders/999999/done", {});
add("DELETE", "/api/reminders/2");
add("DELETE", "/api/reminders/999999");
add("POST", "/api/reminders/abc/done", {});
add("GET", c(A, "/reminders"));

// 3. rascunho pendente
add("GET", c(A, "/pending-draft"));
add("PUT", c(A, "/pending-draft"), { text: "  rascunho da IA  ", source: "claude" });
add("GET", c(A, "/pending-draft"));
add("PUT", c(A, "/pending-draft"), { text: "outro", quotedId: msgId, source: " mcp " });
add("GET", c(A, "/pending-draft"));
add("PUT", c(A, "/pending-draft"), { quotedId: "inexistente", text: "x" });
add("PUT", c(A, "/pending-draft"), { text: "com anexo", media: { fileName: "a.txt", mimetype: "text/plain", data: Buffer.from("conteúdo do anexo").toString("base64") } });
add("GET", c(A, "/pending-draft"));
add("GET", c(A, "/pending-draft/media"));
add("PUT", c(A, "/pending-draft"), { text: "", media: { fileName: "a.png", mimetype: "image/png", data: "" } });
add("PUT", c(A, "/pending-draft"), { text: "" });
add("PUT", c(A, "/pending-draft"), { text: "   " });
add("PUT", c(A, "/pending-draft"), { text: "x", source: "" });
add("PUT", c(A, "/pending-draft"), { text: "x", source: "s".repeat(41) });
add("PUT", c(A, "/pending-draft"), { text: 5 });
add("PUT", c(A, "/pending-draft"), { text: "x", media: { fileName: "", mimetype: "a/b", data: "QQ==" } });
add("PUT", c(A, "/pending-draft"), { text: "x", media: { fileName: "a", mimetype: "a/b" } });
add("PUT", c(A, "/pending-draft"), { text: "x", media: { fileName: "a.bin", mimetype: "application/octet-stream", data: "!!!" } });
add("PUT", c(NO, "/pending-draft"), { text: "x" });
add("GET", c(NO, "/pending-draft"));
add("GET", c(B, "/pending-draft"));
add("GET", c(B, "/pending-draft/media"));
add("GET", c(A, "/pending-draft/media"));
add("POST", c(B, "/pending-draft/send"), {});
add("POST", c(A, "/pending-draft/send"), {}); // precisa do WhatsApp
add("DELETE", c(A, "/pending-draft"));
add("DELETE", c(A, "/pending-draft"));
add("GET", c(A, "/pending-draft/media"));
add("POST", c(A, "/pending-draft/send"), {});

// 4. marcar, fixar mensagem, estrela etc. (várias precisam do WhatsApp)
add("POST", c(A, "/read"), {});
add("POST", c(A, "/star"), { id: msgId, starred: true });
add("POST", c(A, "/star"), { id: "inexistente", starred: true });
add("POST", c(A, "/star"), { id: msgId });
add("POST", c(A, "/star"), { id: "", starred: true });
add("POST", c(A, "/pin"), { id: msgId, seconds: 86400 });
add("POST", c(A, "/pin"), { id: msgId, seconds: 5 });
add("POST", c(A, "/pin"), { id: msgId, seconds: null });
add("POST", c(A, "/pin"), { id: "inexistente", seconds: null });
add("POST", c(A, "/ephemeral"), { seconds: 86400 });
add("POST", c(A, "/ephemeral"), { seconds: 7 });
add("POST", c(A, "/block"), { blocked: true });
add("POST", c(A, "/block"), { blocked: "x" });
add("POST", c(A, "/send"), { text: "oi" });
add("POST", c(A, "/send"), { text: "   " });
add("POST", c(A, "/send"), { text: "oi", id: "xyz" });
add("POST", c(A, "/send"), { text: "oi", mentions: ["lixo"] });
add("POST", c(A, "/send"), { text: "oi", id: "0123456789ABCDEF" });
add("POST", c(A, "/send-media"), { fileName: "a.txt", mimetype: "text/plain", data: Buffer.from("x").toString("base64") });
add("POST", c(A, "/send-media"), { fileName: "", mimetype: "text/plain", data: "QQ==" });
add("POST", c(A, "/send-media"), { fileName: "a.txt", mimetype: "text/plain", data: "QQ==", waveform: [1, 2] });
add("POST", c(A, "/send-media"), { fileName: "a.txt", mimetype: "text/plain", data: "QQ==", waveform: new Array(65).fill(1) });
add("POST", c(A, "/send-media"), { fileName: "a.txt", mimetype: "text/plain", data: "QQ==", waveform: new Array(64).fill(101) });
add("POST", c(A, "/album"), { files: [{ fileName: "a.png", mimetype: "image/png", data: "QQ==" }] });
add("POST", c(A, "/album"), { files: [{ fileName: "a.png", mimetype: "image/png", data: "QQ==" }, { fileName: "b.png", mimetype: "image/png", data: "QQ==" }] });
add("POST", c(A, "/poll"), { question: "Q?", options: ["a", "b"], multiple: false });
add("POST", c(A, "/poll"), { question: "Q?", options: ["a", "A"], multiple: false });
add("POST", c(A, "/poll"), { question: "", options: ["a", "b"], multiple: false });
add("POST", c(A, "/poll"), { question: "Q?", options: ["a"], multiple: false });
add("POST", c(A, "/vote"), { id: msgId, options: ["a"] });
add("POST", c(A, "/location"), { lat: 1, lng: 2 });
add("POST", c(A, "/location"), { lat: 91, lng: 2 });
add("POST", c(A, "/sticker"), { data: "QQ==" });
add("POST", c(A, "/send-contacts"), { contacts: [] });
add("POST", c(A, "/edit"), { id: msgId, text: "novo" });
add("POST", c(A, "/edit"), { id: msgId, text: "" });
add("POST", c(A, "/forward"), { id: msgId, to: [B] });
add("POST", c(A, "/forward"), { id: msgId, to: [] });
add("POST", c(A, "/react"), { id: msgId, emoji: "👍" });
add("POST", c(A, "/react"), { id: msgId, emoji: "" });
add("POST", c(A, "/typing"), { on: true });
add("POST", c(A, "/watch"), {});
add("POST", c(A, "/history"), {});
add("POST", c(A, "/delete"), { id: msgId });
add("POST", c(A, "/delete"), { id: msgId, everyone: true });
add("GET", c(A, "/info"));
add("GET", c(A, "/participants"));
add("GET", c(G, "/participants"));
add("POST", c(G, "/participants"), { action: "add", participants: [NO] });
add("POST", c(G, "/participants"), { action: "add", participants: [] });
add("POST", c(G, "/group-info"), { subject: "Novo nome" });
add("POST", c(G, "/photo"), { data: "QQ==" });
add("DELETE", c(G, "/photo"));
add("POST", c(A, "/photo"), { data: "QQ==" });
add("DELETE", c(A, "/photo"));
add("POST", c(G, "/leave"), {});
add("POST", c(A, "/leave"), {});
add("POST", c(A, "/accept-invite"), {});
add("GET", c(A, "/media?id=inexistente"));
add("GET", c(A, "/media"));

// 5. contatos, grupos, abrir conversa
add("POST", "/api/open-chat", { phone: "+55 (11) 99999-0000" });
add("POST", "/api/open-chat", { phone: "abc" });
add("POST", "/api/open-chat", { phone: "" });
add("POST", "/api/open-chat", { jid: A });
add("POST", "/api/open-chat", { jid: "lixo" });
add("POST", "/api/open-chat", {});
add("POST", "/api/open-chat", { phone: "", jid: "lixo" });
add("POST", "/api/open-chat", { phone: 5 });
add("POST", "/api/open-chat", { jid: 5 });
add("POST", "/api/open-chat", { phone: "x".repeat(41) });
add("POST", "/api/open-chat", "texto");
add("POST", "/api/contacts", { phone: "11999990000", firstName: "Fulano", lastName: "Teste" });
add("POST", "/api/contacts", { phone: "", firstName: "F" });
add("POST", "/api/contacts", { phone: "1", firstName: "" });
add("GET", "/api/contacts/check?phone=11999990000");
add("GET", "/api/contacts/check");
add("DELETE", `/api/contacts/${e(B)}`);
add("DELETE", "/api/contacts/lixo");
add("POST", "/api/groups", { subject: "Grupo novo", participants: [B] });
add("POST", "/api/groups", { subject: "", participants: [B] });
add("POST", "/api/groups", { subject: "x", participants: [] });

// 6. etiquetas
add("PUT", "/api/labels", [
  { name: "Cotação", description: "Pedido de preço" },
  { name: "Reserva", description: "Agendamento" },
  { name: "Nova etiqueta", description: "  com espaços  " },
]);
add("GET", "/api/labels");
add("PATCH", c(A), { label: "Nova etiqueta" });
add("PATCH", c(A), { label: "Operação" }); // saiu do cadastro
add("PUT", "/api/labels", [
  { name: "Cotação", description: "x", waId: "7" },
  { name: "Reserva", description: "y", waId: null },
]);
add("GET", "/api/labels");
for (const bad of [
  [],
  [{ name: "A", description: "" }],
  [{ name: "A", description: "" }, { name: "a", description: "" }],
  [{ name: " ", description: "" }, { name: "B", description: "" }],
  [{ name: "A", description: "x".repeat(301) }, { name: "B", description: "" }],
  [{ name: "A".repeat(41), description: "" }, { name: "B", description: "" }],
  [{ name: "A", description: "", waId: "" }, { name: "B", description: "" }],
  [{ name: "A" }, { name: "B", description: "" }],
  new Array(31).fill(0).map((_, i) => ({ name: "L" + i, description: "" })),
  {},
  "x",
  null,
]) add("PUT", "/api/labels", bad);
add("PUT", "/api/labels", [
  { name: "Cotação", description: "Pedido de preço, orçamento ou proposta de serviço." },
  { name: "Reserva", description: "Agendamento, confirmação ou alteração de um serviço." },
  { name: "Operação", description: "Serviço em andamento: motorista, horário, local, atraso." },
  { name: "Financeiro", description: "Pagamento, cobrança, nota fiscal ou comprovante." },
  { name: "Pessoal", description: "Assunto pessoal, sem relação com trabalho." },
  { name: "Outros", description: "Assunto claramente fora das demais etiquetas." },
]);
add("POST", "/api/labels/import", {});

// 7. respostas rápidas
add("PUT", "/api/quick-replies", [
  { shortcut: "bom-dia", text: "Bom dia! Como posso ajudar?" },
  { shortcut: "obrigado", text: "  Obrigado pelo contato.  " },
]);
add("GET", "/api/quick-replies");
add("PUT", "/api/quick-replies", []);
add("PUT", "/api/quick-replies", [{ shortcut: "x1", text: "t" }]);
for (const bad of [
  [{ shortcut: "Bom Dia", text: "t" }],
  [{ shortcut: "", text: "t" }],
  [{ shortcut: "ok", text: "" }],
  [{ shortcut: "ok", text: "   " }],
  [{ shortcut: "ok", text: "t" }, { shortcut: "ok", text: "u" }],
  [{ shortcut: "a".repeat(31), text: "t" }],
  [{ shortcut: "ok", text: "t".repeat(4097) }],
  new Array(101).fill(0).map((_, i) => ({ shortcut: "s" + i, text: "t" })),
  [{ shortcut: "ok" }],
  {},
  null,
  "x",
]) add("PUT", "/api/quick-replies", bad);
add("POST", "/api/quick-replies/import", {});
add("GET", "/api/quick-replies");

// 8. configurações e preferências
add("PUT", "/api/settings", { prefs: { theme: "dark", notifySound: false, quietStart: "22:00", quietEnd: "07:30" } });
add("GET", "/api/state");
add("PUT", "/api/settings", { prefs: { theme: "light", useStatus: true, useLabels: true, sendTyping: true } });
add("PUT", "/api/settings", { prefs: { quietStart: null, quietEnd: null } });
add("PUT", "/api/settings", { autoTranscribe: false, autoSummarize: false, autoClassify: false });
add("PUT", "/api/settings", { autoTranscribe: true, autoSummarize: true, autoClassify: true, classifyProvider: "jev" });
add("PUT", "/api/settings", { classifyProvider: "deepseek" });
add("PUT", "/api/settings", { jevApiKey: "chave-de-teste-123456" });
add("PUT", "/api/settings", { jevApiKey: null });
add("PUT", "/api/settings", { groqApiKey: "chave-groq-123456" });
add("PUT", "/api/settings", { groqApiKey: null });
add("PUT", "/api/settings", {});
add("GET", "/api/state");
for (const bad of [
  { prefs: { theme: "roxo" } },
  { prefs: { quietStart: "25:00" } },
  { prefs: { quietStart: "7:00" } },
  { prefs: { notifySound: "sim" } },
  { prefs: { desconhecido: 1 } },
  { prefs: "x" },
  { prefs: null },
  { jevApiKey: "curta" },
  { jevApiKey: "x".repeat(501) },
  { deepseekApiKey: 5 },
  { classifyProvider: "outro" },
  { autoTranscribe: "sim" },
  [],
  null,
  "x",
]) add("PUT", "/api/settings", bad);
add("PUT", "/api/ai/usage/rate", { usdBrl: 5.9 });
add("GET", "/api/ai/usage");
add("PUT", "/api/ai/usage/rate", { usdBrl: 0 });
add("PUT", "/api/ai/usage/rate", { usdBrl: "x" });
add("PUT", "/api/ai/usage/rate", {});
add("PUT", "/api/ai/usage/rate", { usdBrl: 5.5 });

// 9. vigilância e rotas globais que dependem de WhatsApp ou de IA (mesmo erro nos dois)
add("GET", "/api/vigilancia");
add("PUT", "/api/vigilancia", { margemMin: 0 });
add("PUT", "/api/vigilancia", { grupoJid: "x@s.whatsapp.net" });
add("PUT", "/api/vigilancia", { dvEnvironmentUrl: "http://x.com" });
add("PUT", "/api/vigilancia", { dvEnvironmentUrl: "lixo" });
add("PUT", "/api/vigilancia", { cadenciaMin: 31 });
add("PUT", "/api/vigilancia", { janelaMin: 29 });
add("PUT", "/api/vigilancia", { dvTenantId: "ab" });
add("PUT", "/api/vigilancia", { ensaio: "x" });
// 9b. IA, agente, MCP e vigilância sem chave nem rede: estado, ajustes, validação e os erros de "sem chave"
add("GET", "/api/ai");
add("GET", "/api/agent");
for (const bad of [{ provider: "claude" }, { provider: "deepseek" }, { provider: "x" }, {}, null, []]) add("PUT", "/api/ai/provider", bad);
for (const bad of [{ model: "deepseek-flash" }, { model: "deepseek-v4-pro" }, { model: "gpt" }, {}, null]) add("PUT", "/api/ai/deepseek-model", bad);
for (const bad of [{ model: "opus" }, { model: "sonnet" }, { model: "x" }, {}, { model: 5 }]) add("PUT", "/api/ai/claude-model", bad);
for (const bad of [
  {},
  { provider: "claude" },
  { provider: "same", deepseekModel: "deepseek-flash", claudeModel: "haiku" },
  { provider: "x" },
  { deepseekModel: "x" },
  { claudeModel: 5 },
  null,
]) add("PUT", "/api/ai/summary-model", bad);
for (const bad of [
  { options: { backend: "plan", effort: "high", contextMessages: 50, messageChars: 500 } },
  { options: { effort: "x", contextMessages: 5, messageChars: 99999, backend: 1 } },
  { options: {} },
  { options: null },
  {},
  { options: "x" },
  { options: [] },
]) add("PUT", "/api/ai/claude-options", bad);
for (const bad of [
  { options: { thinking: "high", contextMessages: 200, messageChars: 800, draft: { maxTokens: 500, temperature: 0.3 } } },
  { options: { thinking: "x", contextMessages: 5, summary: "x", classify: { temperature: 9 } } },
  { options: {} },
  { options: null },
  {},
  { options: 3 },
]) add("PUT", "/api/ai/deepseek-options", bad);
for (const bad of [{ messages: 50 }, { messages: 9 }, { messages: 101 }, { messages: 50.5 }, { messages: null }, {}, { messages: "x" }]) add("PUT", "/api/ai/jev-context", bad);
for (const bad of [{ text: "Seja breve ção" }, { text: "  " }, { text: null }, { text: "x".repeat(2001) }, {}, { text: 5 }]) add("PUT", "/api/ai/instructions", bad);
add("GET", "/api/ai");
// Chat sem chave de IA: o erro vem da própria chamada (nenhuma rede).
add("POST", c(A, "/draft"), {});
add("POST", c(A, "/draft"), { text: "oi" });
add("POST", c(A, "/draft"), { text: "x".repeat(10001) });
add("POST", c(A, "/draft"), { text: 5 });
add("POST", c(A, "/summary"), {});
add("GET", c(A, "/persona"));
add("POST", c(A, "/persona"), {});
add("POST", c(A, "/classify"), {});
add("POST", c(NO, "/classify"), {});
add("POST", c(A, "/agent"), { step: "x" });
add("POST", c(A, "/agent"), {});
add("DELETE", c(A, "/agent"));
add("DELETE", c(NO, "/agent"));
add("PUT", "/api/settings", { prefs: { useClaudeAgent: false } });
add("POST", c(A, "/agent"), { step: "analisar" }); // desligado em Configurações: recusa sem chamar o Claude
add("PUT", "/api/settings", { prefs: { useClaudeAgent: true } });
add("GET", "/api/agent");
add("GET", `/api/transcribe/${e(A)}/${e(msgId)}`);
add("POST", `/api/transcribe/${e(A)}/${e(msgId)}`, {});
add("POST", `/api/transcribe/${e(A)}/${e(msgId)}/summary`, {});
add("POST", `/api/transcribe/${e(A)}/${e(msgId)}/summary`, { force: true });
add("POST", `/api/transcribe/${e(A)}/${e(msgId)}/summary`, { force: "x" });
add("POST", "/api/transcribe-recording", { data: "QQ==", mimetype: "audio/ogg" });
// MCP: o claude falso guarda o registro num arquivo.
add("GET", "/api/mcp/status");
add("POST", "/api/mcp/register", {});
add("GET", "/api/mcp/status");
add("POST", "/api/mcp/register", {});
add("POST", "/api/mcp/unregister", {});
add("GET", "/api/mcp/status");
add("POST", "/api/mcp/unregister", {});
// Vigilância sem configuração: ajustes válidos, estado e o ciclo recusado (409).
add("PUT", "/api/vigilancia", { margemMin: 10, janelaMin: 60, cadenciaMin: 5, ensaio: true });
add("GET", "/api/vigilancia");
add("PUT", "/api/vigilancia", { grupoJid: G });
add("GET", "/api/vigilancia");
add("POST", "/api/vigilancia/ciclo", {});
add("PUT", "/api/vigilancia", { grupoJid: null, ativa: false, ensaio: false });
add("GET", "/api/vigilancia");
add("GET", "/api/ai");
add("POST", "/api/reconnect", {});
add("GET", "/api/send-log");
add("GET", "/api/stickers");
add("GET", "/api/link-preview");
add("GET", "/api/link-preview?url=lixo");
add("GET", "/api/link-preview?url=http://127.0.0.1:1/x");
add("POST", "/api/transcribe-recording", {});
add("POST", "/api/transcribe-recording", { data: "", mimetype: "audio/ogg" });
add("POST", "/api/transcribe-recording", { data: "QQ==", mimetype: "audio/mp3" });
add("GET", "/api/rota-que-nao-existe");
add("POST", "/api/rota-que-nao-existe", {});
add("PUT", "/api/chats", {});
add("GET", "/api/chats/", undefined);
add("DELETE", "/api/state");
add("GET", c(A, "/exportar"));
add("GET", c(NO));
add("GET", c(NO, "/messages"));
add("GET", "/api/chats/%E0%A4%A/messages");

// 10. exportação (texto e com mídia) e backup
add("GET", c(A, "/export"));
add("GET", c(A, "/export?media=1"));
add("GET", c(G, "/export"));
add("GET", c(NO, "/export"));

// 11. apagar conversa (precisa do WhatsApp para sincronizar?) e reset
add("DELETE", c(D));
add("DELETE", c(NO));
add("GET", c(D));

// ---- execução
const sseA = sse(a);
const sseB = sse(b);
await wait(300);
let fails = 0;
const show = Number(process.env.SHOW ?? 15);
const report = (what, x, y) => {
  fails++;
  if (fails <= show) console.log(`DIFERENTE ${what}\n  node: ${JSON.stringify(x)?.slice(0, 400)}\n  rust: ${JSON.stringify(y)?.slice(0, 400)}`);
};
const same = (what, x, y) => {
  if (!isDeepStrictEqual(x, y)) report(what, x, y);
};
const readers = (path) => ({ m: "GET", p: path });
const watch = [`/api/chats`, c(A), c(B), c(G), c(A, "/messages?limit=80"), c(B, "/messages?limit=80"), c(G, "/messages?limit=80")];

let n = 0;
for (const step of S) {
  const [x, y] = await Promise.all(bases.map((base) => call(base, step)));
  same(`${step.m} ${step.p} ${JSON.stringify(step.b)?.slice(0, 80) ?? step.raw?.slice(0, 40) ?? ""}`, x, y);
  n++;
  // Lê a lista e as conversas de novo: exercita o cache incremental depois de cada escrita.
  if (step.m !== "GET" && step.p !== "/api/reset") {
    for (const p of watch) {
      const [rx, ry] = await Promise.all(bases.map((base) => call(base, readers(p))));
      same(`(leitura ${p}) depois de ${step.m} ${step.p}`, rx, ry);
    }
  }
  await wait(15);
}

// Lembrete vencido: o timer de 30 s dispara nos dois.
if (process.env.FAST !== "1") await wait(32_000);
await wait(300);

// ---- leituras finais
const finals = [
  "/api/chats",
  "/api/state",
  "/api/labels",
  "/api/quick-replies",
  "/api/starred",
  "/api/contacts",
  "/api/ai/usage",
  "/api/ai",
  "/api/agent",
  "/api/mcp/status",
  "/api/send-log",
  "/api/vigilancia",
  ...[A, B, G, D].flatMap((j) => [c(j), c(j, "/messages?limit=500"), c(j, "/reminders"), c(j, "/pending-draft")]),
];
for (const p of finals) {
  const [x, y] = await Promise.all(bases.map((base) => call(base, { m: "GET", p })));
  same(`leitura final ${p}`, x, y);
}

// Por último, apagar tudo (reset) e reler.
for (const step of [{ m: "POST", p: "/api/reset", b: {} }, readers("/api/chats"), readers("/api/state"), readers("/api/labels")]) {
  const [x, y] = await Promise.all(bases.map((base) => call(base, step)));
  same(`${step.m} ${step.p}`, x, y);
}
await wait(300);

// ---- eventos SSE
sseA.stop();
sseB.stop();
await Promise.all([sseA.done, sseB.done]);
const ea = sseA.events;
const eb = sseB.events;
if (ea.length !== eb.length) report(`SSE: quantidade (node ${ea.length}, rust ${eb.length})`, ea.map((x) => x.event), eb.map((x) => x.event));
for (let i = 0; i < Math.min(ea.length, eb.length); i++) same(`SSE #${i} ${ea[i].event}`, ea[i], eb[i]);
const kinds = {};
for (const x of ea) kinds[x.event] = (kinds[x.event] ?? 0) + 1;

console.log(`${n} escritas, ${finals.length} leituras finais, ${ea.length} eventos SSE (${JSON.stringify(kinds)}), ${fails} diferenças, ${((Date.now() - t0) / 1000).toFixed(0)} s`);
process.exit(fails ? 1 : 0);
