// Gera os esperados da paridade Rust x TS da camada de IA e vigilância.
// Uso: node bench/ai-fixtures.ts   (Node 26; escreve rust/inbox-ai/tests/fixtures/ai-cases.json e ai-expected.json)
// Nenhuma chamada real: Jev, Anthropic e o redator falam com um servidor local; DeepSeek e Groq usam um fetch falso.
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import http from "node:http";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const AGORA = Date.UTC(2026, 11, 3, 15, 0, 0);
const RealDate = Date;
// Relógio fixo: os prompts levam a data de agora.
globalThis.Date = class extends RealDate {
  constructor(...a: unknown[]) {
    if (a.length === 0) super(AGORA);
    else super(...(a as [number]));
  }
  static now() {
    return AGORA;
  }
} as DateConstructor;

type Req = { method: string; url: string; headers: Record<string, string>; body: unknown };
type Reply = { status: number; body: unknown; headers?: Record<string, string> };
const HEADERS = ["authorization", "x-api-key", "anthropic-version", "anthropic-beta", "content-type"];
let queue: Reply[] = [];
let seen: Req[] = [];
const server = http.createServer((req, res) => {
  let raw = "";
  req.on("data", (c) => (raw += c));
  req.on("end", () => {
    const headers: Record<string, string> = {};
    for (const h of HEADERS) if (req.headers[h]) headers[h] = String(req.headers[h]);
    seen.push({ method: req.method ?? "", url: req.url ?? "", headers, body: raw ? JSON.parse(raw) : null });
    const r = queue.shift() ?? { status: 500, body: { error: "fila vazia" } };
    res.writeHead(r.status, { "content-type": "application/json", ...(r.headers ?? {}) });
    res.end(typeof r.body === "string" ? r.body : JSON.stringify(r.body));
  });
});
await new Promise<void>((ok) => server.listen(0, "127.0.0.1", ok));
const base = `http://127.0.0.1:${(server.address() as { port: number }).port}`;
process.env.TYPESAFE_BASE_URL = base;
process.env.ANTHROPIC_BASE_URL = base;
process.env.ANTHROPIC_API_KEY = "";

const { Jev } = await import("../server/jev.ts");
const { DeepSeekAI, deepseekOptionsSchema } = await import("../server/deepseek.ts");
const { ClaudePlanAI, claudeOptionsSchema } = await import("../server/claude.ts");
const { transcribeAudio, GROQ_TRANSCRIBE_MODEL } = await import("../server/groq.ts");
const reg = await import("../server/vigilancia/regras.ts");
const msg = await import("../server/vigilancia/mensagem.ts");

// ---- entradas compartilhadas
const jid = "5511999990000@s.whatsapp.net";
const m = (id: string, fromMe: boolean, minutes: number, text: string, kind = "text", media: unknown = null) =>
  ({ chatJid: jid, id, fromMe, at: AGORA - minutes * 60_000, text, kind, media });
const messages = [
  m("1", false, 600, "Bom dia! Preciso de um carro amanhã às 7h para Guarulhos."),
  m("2", true, 590, "Bom dia, Ana! Posso confirmar o valor em instantes."),
  m("3", false, 300, "Qual o valor para 3 pessoas? Mais 2 malas grandes."),
  m("4", false, 120, "[Áudio] pode ser as 7h30 então, no Hotel Unique", "text"),
  m("5", true, 60, "Combinado. Saímos 7h30 do Hotel Unique."),
  m("6", false, 30, "", "image", { type: "image" }),
  m("7", false, 10, "Perfeito, obrigada! Ação rápida: confirma a placa 'ABC1D23' por favor? É urgente 🚗" + "x".repeat(1100)),
];
const labels = [
  { name: "Cotação", description: "Pedidos de preço", waId: null },
  { name: "Reserva", description: "", waId: null },
  { name: "Operação", description: "Corridas em andamento", waId: null },
];
const examples = [{ label: "Reserva", snippet: "confirma o carro de amanhã" }];
const audioText = "Oi, aqui é a Ana. Preciso remarcar o transfer de sexta para sábado às 9h, mesmo hotel, e incluir mais um passageiro.";
const cases = { messages, labels, examples, audioText, jid, agora: AGORA, contact: "Ana Souza" };

const out: Record<string, unknown> = {};
const run = async (group: string, name: string, replies: Reply[], fn: () => Promise<unknown>) => {
  queue = [...replies];
  seen = [];
  let r: { result?: unknown; error?: string };
  try {
    r = { result: await fn() };
  } catch (e) {
    r = { error: (e as Error).message };
  }
  ((out[group] ??= []) as unknown[]).push({ name, replies, requests: seen, ...r });
};

// ---- Jev
const okJev = (label: string, extra = {}) => ({
  status: 200,
  body: { answers: { etiqueta: { type: "choice", choice: label, confidence: 0.82 }, responder: { type: "noul", noul: 0.9 }, urgente: { type: "noul", noul: 0.7 }, prioridade: { type: "choice", choice: "baixa" } }, usage: { input_tokens: 321, output_tokens: 12 }, ...extra },
});
const jev = new Jev();
for (const [name, replies, group] of [
  ["ok", [okJev("Cotação")], false],
  ["grupo", [okJev("Reserva")], true],
  ["etiqueta desconhecida", [okJev("Outra")], false],
  ["401", [{ status: 401, body: { error: { message: "Invalid API key" } } }], false],
  ["400", [{ status: 400, body: { message: "pedido ruim" } }], false],
  ["500 e depois ok", [{ status: 500, body: { error: "falhou" } }, okJev("Operação")], false],
] as [string, Reply[], boolean][]) {
  await run("jev", name, replies, async () => {
    const r = await jev.classify("jev-key", cases.contact, messages as never, labels as never, examples as never, 30, group);
    return r;
  });
}
await run("jev", "sem texto", [], () => jev.classify("jev-key", "X", [m("9", false, 1, "", "image")] as never, labels as never, [], 30, false));
await run("jev", "uma etiqueta", [], () => jev.classify("jev-key", "X", messages as never, [labels[0]] as never, [], 30, false));

// ---- DeepSeek (fetch falso)
type FetchCall = { url: string; init: { method: string; headers: Record<string, string>; body: unknown } };
const dsCalls: FetchCall[] = [];
let dsReplies: { status: number; body: unknown }[] = [];
const dsFetch = (async (url: string, init: { method: string; headers: Record<string, string>; body: string }) => {
  dsCalls.push({ url, init: { method: init.method, headers: init.headers, body: JSON.parse(init.body) } });
  const r = dsReplies.shift() ?? { status: 500, body: {} };
  return new Response(JSON.stringify(r.body), { status: r.status, headers: { "content-type": "application/json" } });
}) as unknown as typeof fetch;
const dsOk = (content: string) => ({ status: 200, body: { choices: [{ message: { content } }], usage: { prompt_tokens: 900, completion_tokens: 80, prompt_cache_hit_tokens: 400 } } });
const dsOpts = {
  padrao: {},
  off: { thinking: "off", contextMessages: 20, messageChars: 300, draft: { maxTokens: 700, temperature: 0.9 }, summary: { maxTokens: 500, temperature: 0 }, classify: { maxTokens: 250, temperature: 0.3 } },
  high: { thinking: "high" },
  max: { thinking: "max", contextMessages: 40 },
} as Record<string, unknown>;
const summaryText = "RESUMO: Ana quer carro amanhã às 7h30.\nPEDIDO: valor para 3 pessoas\nPROXIMO PASSO: enviar cotação";
const audioJson = '{"assunto":"Remarcar transfer","pontos":["Sexta para sábado 9h","Mais um passageiro"],"tratativa":"Confirmar disponibilidade","prioridade":"media","motivo":"Pedido de mudança"}';
const personaJson = JSON.stringify({ resumo: "Cliente executiva", trabalho: "Viaja a trabalho", comportamento: "Objetiva", personalidade: "Cordial", pagamento: "Fatura mensal", atencao: "Pede nota" });
const classJson = '{"etiqueta":"Reserva","confianca":0.77,"responder":0.8,"urgente":0.2,"prioridade":"media","motivo":"Pede confirmação"}';
const ds = (o: string) => new DeepSeekAI(dsFetch, () => "deepseek-v4-pro" as never, () => deepseekOptionsSchema.parse(dsOpts[o]));
const runDs = async (name: string, replies: typeof dsReplies, fn: () => Promise<unknown>) => {
  dsReplies = [...replies];
  dsCalls.length = 0;
  let r: { result?: unknown; error?: string };
  try {
    r = { result: await fn() };
  } catch (e) {
    r = { error: (e as Error).message };
  }
  ((out.deepseek ??= []) as unknown[]).push({ name, replies, requests: [...dsCalls], ...r });
};
for (const o of Object.keys(dsOpts)) {
  const d = ds(o);
  await runDs(`rascunho ${o}`, [dsOk("Bom dia, Ana! Posso confirmar o valor e já retorno.")], () => d.draft("k", cases.contact, messages as never, "Responda curto.", ""));
  await runDs(`rascunho com preço ${o}`, [dsOk('"O valor é R$ 300,00 às 7h30."')], () => d.draft("k", cases.contact, messages as never, "Responda curto.", ""));
  await runDs(`polir ${o}`, [dsOk("Olá Ana, confirmado.")], () => d.draft("k", cases.contact, messages as never, "x", "ola ana confirmado"));
  await runDs(`resumo ${o}`, [dsOk(summaryText)], () => d.summarize("k", cases.contact, messages as never));
  await runDs(`resumo de áudio ${o}`, [dsOk(audioJson)], () => d.summarizeAudio("k", cases.contact, audioText));
  await runDs(`perfil ${o}`, [dsOk(personaJson)], () => d.persona("k", cases.contact, messages as never));
  await runDs(`classificar ${o}`, [dsOk(classJson)], () => d.classify("k", cases.contact, messages as never, labels as never, examples as never, o === "high"));
}
const d0 = ds("padrao");
for (const [s, body] of [[401, { error: { message: "bad" } }], [402, {}], [429, {}], [500, { error: { message: "boom" } }], [503, null]] as [number, unknown][]) {
  await runDs(`erro ${s}`, [{ status: s, body }], () => d0.summarize("k", cases.contact, messages as never));
}
await runDs("resposta vazia", [{ status: 200, body: { choices: [{ message: { content: "  " } }] } }], () => d0.summarize("k", cases.contact, messages as never));
await runDs("resumo sem rótulos", [dsOk("texto solto sem rótulos")], () => d0.summarize("k", cases.contact, messages as never));
await runDs("áudio sem json", [dsOk("sem json")], () => d0.summarizeAudio("k", cases.contact, audioText));
await runDs("classificar etiqueta desconhecida", [dsOk('{"etiqueta":"Nada","confianca":0.5,"responder":0.5,"urgente":0.5,"prioridade":"alta"}')], () => d0.classify("k", cases.contact, messages as never, labels as never, [], false));
await runDs("classificar com uma etiqueta", [], () => d0.classify("k", cases.contact, messages as never, [labels[0]] as never, [], false));

// ---- Claude pela API da Anthropic (SDK real contra o servidor local)
const anthOk = (text: string, usage = {}) => ({
  status: 200,
  body: { id: "msg_1", type: "message", role: "assistant", model: "claude-x", content: [{ type: "text", text }], stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 700, output_tokens: 60, cache_read_input_tokens: 200, cache_creation_input_tokens: 100, ...usage } },
});
const anthErr = (status: number, type: string, message: string) => ({ status, headers: { "x-should-retry": "false" }, body: { type: "error", error: { type, message } } });
const cl = (model: string, effort: string, key: string | null = "sk-ant-test") =>
  new ClaudePlanAI("/tmp/claude-x", () => model as never, () => null, async () => "", () => claudeOptionsSchema.parse({ backend: "api", effort, contextMessages: 20, messageChars: 400 }), () => key);
for (const [model, effort] of [["sonnet", "default"], ["haiku", "low"], ["opus", "high"], ["sonnet", "xhigh"], ["opus", "max"]] as const) {
  const c = cl(model, effort);
  const tag = `${model}/${effort}`;
  await run("claude", `rascunho ${tag}`, [anthOk("Bom dia, Ana! Já confirmo o valor.")], () => c.draft(cases.contact, messages as never, "Responda curto.", ""));
  await run("claude", `polir ${tag}`, [anthOk("Olá Ana, confirmado.")], () => c.draft(cases.contact, messages as never, "x", "ola ana confirmado"));
  await run("claude", `resumo ${tag}`, [anthOk(summaryText)], () => c.summarize(cases.contact, messages as never));
  await run("claude", `resumo de áudio ${tag}`, [anthOk(audioJson)], () => c.summarizeAudio(cases.contact, audioText));
  await run("claude", `perfil ${tag}`, [anthOk(personaJson)], () => c.persona(cases.contact, messages as never));
}
const c0 = cl("sonnet", "default");
await run("claude", "erro 401", [anthErr(401, "authentication_error", "invalid x-api-key")], () => c0.summarize(cases.contact, messages as never));
await run("claude", "erro 429", [anthErr(429, "rate_limit_error", "slow down")], () => c0.summarize(cases.contact, messages as never));
await run("claude", "erro 400", [anthErr(400, "invalid_request_error", "campo inválido")], () => c0.summarize(cases.contact, messages as never));
await run("claude", "recusa", [{ status: 200, body: { ...anthOk("x").body, stop_reason: "refusal" } }], () => c0.summarize(cases.contact, messages as never));
await run("claude", "vazio", [anthOk("  ")], () => c0.summarize(cases.contact, messages as never));
await run("claude", "sem chave", [], () => cl("sonnet", "default", null).summarize(cases.contact, messages as never));

// ---- Groq (fetch falso; o multipart é lido como FormData)
const groqCalls: unknown[] = [];
let groqReply = { status: 200, body: {} as unknown };
const groqFetch = (async (url: string, init: { method: string; headers: Record<string, string>; body: FormData }) => {
  const form: Record<string, unknown> = {};
  for (const [k, v] of init.body.entries()) form[k] = typeof v === "string" ? v : { filename: (v as File).name, type: (v as File).type, size: (v as File).size };
  groqCalls.push({ url, method: init.method, headers: init.headers, form });
  return new Response(JSON.stringify(groqReply.body), { status: groqReply.status, headers: { "content-type": "application/json" } });
}) as unknown as typeof fetch;
for (const [name, mime, status, body] of [
  ["ogg", "audio/ogg; codecs=opus", 200, { text: "  olá mundo  " }],
  ["mp3", "audio/mpeg", 200, { text: "" }],
  ["m4a", "audio/mp4", 200, {}],
  ["webm", "audio/webm", 200, { text: "x" }],
  ["sem mimetype", "", 200, { text: "y" }],
  ["401", "audio/ogg", 401, { error: { message: "x" } }],
  ["429", "audio/ogg", 429, {}],
  ["500", "audio/ogg", 500, { error: { message: "caiu" } }],
  ["502 sem corpo", "audio/ogg", 502, null],
] as [string, string, number, unknown][]) {
  groqCalls.length = 0;
  groqReply = { status, body };
  let r: { result?: unknown; error?: string };
  try {
    r = { result: await transcribeAudio(groqFetch, "groq-key", Buffer.from("áudio-fake-123"), mime) };
  } catch (e) {
    r = { error: (e as Error).message };
  }
  ((out.groq ??= []) as unknown[]).push({ name, mime, reply: { status, body }, calls: [...groqCalls], ...r });
}
(out.groqMeta as unknown) = { model: GROQ_TRANSCRIBE_MODEL, cacheName: createHash("sha256").update(`${jid}|AUD1`).digest("hex").slice(0, 32) };

// ---- Vigilância (funções puras e redator)
const cfg = { margemMin: 10, rotaAteMin: 60, paradoAteMin: 30, paradoDistKm: 1, paradoMin: 10, semSinalMin: 10 };
const agora = AGORA;
const osBase = { id: "guid-1", numero: "OS-1234", endereco: "Hotel Unique, São Paulo", cliente: "Ana Souza", passageiros: "Ana e Beto", motorista: "João", placa: "ABC1D23" };
const osVars = [{}, { motorista: null }, { placa: "" }, { motorista: "", placa: null, numero: null, endereco: null, cliente: null, passageiros: null }];
const saidas = [-5, 20, 45, 120];
const embarque = { lat: -23.5505, lon: -46.6333 };
const pos = (extra = {}) => ({ placa: "ABC1D23", lat: -23.5505, lon: -46.6333, endereco: "Av. Paulista, 1000", velocidadeKmh: 40, ignicao: true, fixAt: agora - 60_000, motorista: "João", ...extra });
const posVars = [null, pos(), pos({ lat: -23.4356, lon: -46.4731, endereco: null }), pos({ fixAt: agora - 25 * 60_000 }), pos({ lat: -23.4356, lon: -46.4731, velocidadeKmh: 0, ignicao: false }), pos({ lat: -23.4356, lon: -46.4731, fixAt: agora - 25 * 60_000, endereco: "Rod. Ayrton Senna, km 20" })];
const rotaVars = [null, { minutos: 25, km: 18.4, semTransito: false }, { minutos: 70, km: 40.2, semTransito: true }, { minutos: 15, km: 9.9, semTransito: false }];
const paradaVars = [null, { lat: -23.4356, lon: -46.4731, desdeAt: agora - 16 * 60_000 }];
const avaliar: unknown[] = [];
const avaliarCases: unknown[] = [];
for (const ov of osVars) for (const s of saidas) for (const p of posVars) for (const r of rotaVars) for (const pa of paradaVars) {
  const input = { os: { ...osBase, ...ov, saidaAt: agora + s * 60_000 }, posicao: p, rota: r, embarque: p ? embarque : null, parada: pa, agora, cfg };
  const av = reg.avaliar(input as never);
  avaliarCases.push(input);
  avaliar.push({ av, template: msg.templateReserva(av) });
}
const niveis = [null, "ok", "sem_programacao", "sem_sinal", "parado", "atraso", "atencao"];
const deveEnviar = niveis.flatMap((a) => niveis.slice(1).map((b) => ({ anterior: a, atual: b, envia: reg.deveEnviar(a as never, b as never) })));
const pontos = [[-23.5505, -46.6333], [-23.4356, -46.4731], [-22.9068, -43.1729], [0, 0], [-23.5505, -46.6333]];
const distancias = pontos.flatMap((a) => pontos.map((b) => ({ a, b, km: reg.distanciaKm({ lat: a[0], lon: a[1] }, { lat: b[0], lon: b[1] }) })));
const paradas = [undefined, { lat: -23.5, lon: -46.6, desdeAt: agora - 600_000 }].flatMap((ant) =>
  [pos({ velocidadeKmh: 0, ignicao: false, lat: -23.5, lon: -46.6 }), pos({ velocidadeKmh: 0, ignicao: false, lat: -23.5001, lon: -46.6 }), pos({ velocidadeKmh: 0, ignicao: false, lat: -23.51, lon: -46.6 }), pos({ velocidadeKmh: 5, ignicao: false, lat: -23.5, lon: -46.6 }), pos({ velocidadeKmh: 0, ignicao: true, lat: -23.5, lon: -46.6 })].map((atual) => ({ anterior: ant ?? null, atual, resultado: reg.marcarParada(ant as never, atual as never) })),
);
out.vigilancia = { avaliar, deveEnviar, distancias, paradas, hora: [agora, agora + 3 * 3600_000, 1_700_000_000_000].map((t) => ({ t, texto: msg.hora(t) })) };

// Redator: um aviso de cada nível + respostas problemáticas
const redator = new msg.Redator(() => "sk-ant-test");
const redInputs: unknown[] = [];
const porNivel = new Map<string, unknown>();
avaliar.forEach((a, i) => {
  const nivel = (a as { av: { nivel: string } }).av.nivel;
  if (!porNivel.has(nivel)) porNivel.set(nivel, i);
});
for (const i of porNivel.values()) redInputs.push(i);
for (const i of redInputs as number[]) {
  const av = (avaliar[i] as { av: unknown }).av;
  await run("redator", `ok ${(av as { nivel: string }).nivel}`, [anthOk("*⚠️ Risco de atraso — OS-1234*\n• Cliente: Ana")], () => redator.redigir(av as never));
}
const avRed = (avaliar[redInputs[0] as number] as { av: unknown }).av;
await run("redator", "recusa", [{ status: 200, body: { ...anthOk("x").body, stop_reason: "refusal" } }], () => redator.redigir(avRed as never));
await run("redator", "vazio", [anthOk(" ")], () => redator.redigir(avRed as never));
await run("redator", "longo", [anthOk(Array.from({ length: 13 }, (_, i) => `linha ${i}`).join("\n"))], () => redator.redigir(avRed as never));
await run("redator", "erro 401", [anthErr(401, "authentication_error", "invalid x-api-key")], () => redator.redigir(avRed as never));
await run("redator", "sem chave", [], () => new msg.Redator(() => null).redigir(avRed as never));
out.redatorInputs = redInputs.map((i) => ({ index: i }));

const dir = join(dirname(fileURLToPath(import.meta.url)), "..", "rust", "inbox-ai", "tests", "fixtures");
mkdirSync(dir, { recursive: true });
writeFileSync(join(dir, "ai-cases.json"), JSON.stringify({ ...cases, avaliar: avaliarCases, redator: redInputs }, null, 1));
writeFileSync(join(dir, "ai-expected.json"), JSON.stringify(out, null, 1));
server.close();
const resumo = Object.fromEntries(Object.entries(out).map(([k, v]) => [k, Array.isArray(v) ? v.length : "obj"]));
console.log(JSON.stringify(resumo));
