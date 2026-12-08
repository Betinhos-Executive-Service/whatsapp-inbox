import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import type { Chat, Message } from "../server/db.ts";
import { Store } from "../server/db.ts";
import { incomingRouter } from "../server/incoming.ts";
import {
  cachedTranslation,
  cachedTranslations,
  detectLanguage,
  dominantLanguage,
  isLanguage,
  LANGUAGE_CODES,
  LANGUAGES,
  parseTranslation,
  saveTranslation,
  shouldTranslate,
  translateIncomingPrompt,
  translatableText,
  translateOutgoingPrompt,
} from "../server/translate.ts";

test("detecta português, inglês, espanhol, francês, italiano e alemão", () => {
  assert.equal(detectLanguage("Bom dia, preciso de um carro amanhã para o aeroporto, obrigado"), "pt");
  assert.equal(detectLanguage("Hello, I need a car tomorrow at the airport please, thank you"), "en");
  assert.equal(detectLanguage("Hola, necesito un coche para mañana en el aeropuerto, gracias"), "es");
  assert.equal(detectLanguage("Bonjour, je voudrais une voiture demain pour aller à l'aéroport, merci"), "fr");
  assert.equal(detectLanguage("Ciao, vorrei una macchina domani per l'aeroporto, grazie"), "it");
  assert.equal(detectLanguage("Guten Morgen, ich brauche morgen ein Auto zum Flughafen, bitte"), "de");
});

test("português de agenda com nomes estrangeiros não vira inglês (do, no, hotel)", () => {
  assert.equal(detectLanguage("Joaquin agenda: 7h sairá do hotel, Said e Sarah no carro do motorista, depois do check-in vai para o evento"), "pt");
  assert.equal(detectLanguage("Do you need the driver at the hotel tomorrow?"), "en");
});

test("detecta pela escrita: cirílico, chinês, japonês e árabe", () => {
  assert.equal(detectLanguage("Здравствуйте, мне нужна машина завтра"), "ru");
  assert.equal(detectLanguage("你好，我明天需要一辆去机场的车"), "zh");
  assert.equal(detectLanguage("こんにちは、明日空港まで車が必要です"), "ja");
  assert.equal(detectLanguage("مرحبا أحتاج سيارة غدا إلى المطار"), "ar");
});

test("texto curto, emoji e link não têm idioma", () => {
  assert.equal(detectLanguage("ok"), null);
  assert.equal(detectLanguage("ok obrigado"), null);
  assert.equal(detectLanguage("👍👍🙏"), null);
  assert.equal(detectLanguage("https://exemplo.com/abc/def"), null);
});

test("shouldTranslate: curto, emoji, link e idioma alvo não chamam a IA", () => {
  assert.equal(shouldTranslate("Thanks a lot!", "pt"), false);
  assert.equal(shouldTranslate("👍👍🙏🙏👍👍🙏🙏👍👍🙏🙏👍", "pt"), false);
  assert.equal(shouldTranslate("https://exemplo.com/um/caminho/bem/longo/aqui", "pt"), false);
  assert.equal(shouldTranslate("Preciso de um carro amanhã às oito horas", "pt"), false);
  assert.equal(shouldTranslate("Hello, I need a car tomorrow at the airport please", "en"), false);
  assert.equal(shouldTranslate("Pode confirmar o horário?", "pt"), false);
  assert.equal(shouldTranslate("Xyzzy plugh frobnicate quux", "pt"), false);
});

test("shouldTranslate: outro idioma traduz; incerto com texto longo deixa a IA decidir", () => {
  assert.equal(shouldTranslate("Hello, I need a car tomorrow at the airport please", "pt"), true);
  assert.equal(shouldTranslate("Здравствуйте, мне нужна машина завтра", "pt"), true);
  assert.equal(shouldTranslate("你好，我明天需要接机", "pt"), true);
  assert.equal(shouldTranslate("Xyzzy plugh frobnicate quux wibble wobble", "pt"), true);
});

test("idioma dominante das últimas mensagens", () => {
  assert.equal(dominantLanguage(["Hello, how are you today", "ok", "Thanks for the update please"]), "en");
  assert.equal(dominantLanguage(["ok", "👍"]), null);
});

test("lista de idiomas aceitos", () => {
  assert.deepEqual([...LANGUAGE_CODES], ["pt", "en", "es", "fr", "it", "de", "zh", "ja", "ar", "ru"]);
  assert.equal(LANGUAGES.en, "inglês");
  assert.equal(isLanguage("ja"), true);
  assert.equal(isLanguage("xx"), false);
  assert.equal(isLanguage("toString"), false);
});

test("prompts pedem JSON e preservam formatação", () => {
  const incoming = translateIncomingPrompt("Hello *world*", "pt");
  assert.match(incoming.system, /português/);
  assert.match(incoming.system, /"from"/);
  assert.match(incoming.system, /\*negrito\*/);
  assert.equal(incoming.user, "Hello *world*");
  const outgoing = translateOutgoingPrompt("Bom dia", "en");
  assert.match(outgoing.system, /inglês/);
  assert.match(outgoing.system, /tom/);
});

test("parseTranslation lê JSON puro, com cerca e com texto extra", () => {
  assert.deepEqual(parseTranslation('{"from":"en","text":"Olá"}'), { from: "en", text: "Olá" });
  assert.deepEqual(parseTranslation('```json\n{"from":"EN","text":"Olá\\nmundo"}\n```'), { from: "en", text: "Olá\nmundo" });
  assert.deepEqual(parseTranslation('Claro! Aqui está: {"from":"es","text":"Oi"} Espero ter ajudado.'), { from: "es", text: "Oi" });
  assert.deepEqual(parseTranslation('{"from":"pt","text":""}'), { from: "pt", text: "" });
  assert.throws(() => parseTranslation("sem json"), /legível/);
  assert.throws(() => parseTranslation('{"from":"en"}'), /legível/);
});

test("cache de tradução guarda também o 'não precisa' e não sai da pasta", async () => {
  const dir = join(mkdtempSync(join(tmpdir(), "translate-")), "translations");
  assert.equal(await cachedTranslation(dir, "55@s.whatsapp.net", "A1"), null);
  await saveTranslation(dir, "55@s.whatsapp.net", "A1", { from: "en", to: "pt", text: "Olá" });
  assert.deepEqual(await cachedTranslation(dir, "55@s.whatsapp.net", "A1"), { from: "en", to: "pt", text: "Olá" });
  await saveTranslation(dir, "55@s.whatsapp.net", "A2", { from: "pt", to: "pt", text: "" });
  assert.deepEqual(await cachedTranslation(dir, "55@s.whatsapp.net", "A2"), { from: "pt", to: "pt", text: "" });
  assert.deepEqual(await cachedTranslations(dir, "55@s.whatsapp.net", "pt"), { A1: { from: "en", text: "Olá" } });
  assert.deepEqual(await cachedTranslations(dir, "outra", "pt"), {});
  await saveTranslation(dir, "..", "../../x", { from: "en", to: "pt", text: "ok" });
  assert.equal((await cachedTranslation(dir, "..", "../../x"))?.text, "ok");
});

test("escolhas da conversa (tradução automática e idioma) persistem", () => {
  const store = new Store(":memory:");
  const jid = "5511999999999@s.whatsapp.net";
  store.ensureChat(jid);
  assert.equal(store.getChat(jid)?.autoTranslate, null);
  assert.equal(store.getChat(jid)?.translateLang, null);
  assert.equal(store.updateChat(jid, { autoTranslate: "off" })?.autoTranslate, "off");
  assert.equal(store.updateChat(jid, { translateLang: "en" })?.translateLang, "en");
  assert.equal(store.updateChat(jid, { autoTranslate: null, translateLang: null })?.translateLang, null);
});

const msg = (id: string, over: Partial<Message> = {}) => ({ id, fromMe: false, kind: "text", text: "Hello there my friend", media: null, ...over }) as Message;
const chat = (jid: string) => ({ jid, archived: false, mutedUntil: null }) as Chat;

test("fluxo: texto recebido ao vivo chama a tradução, uma por vez; áudio e mídia não", async () => {
  const seen: string[] = [];
  const router = incomingRouter({
    classify: () => undefined,
    audio: async () => undefined,
    text: async (_chat, message) => void seen.push(message.id),
    notify: () => undefined,
    syncing: () => false,
  });
  router.message({ message: msg("T1"), chat: chat("a"), live: true });
  router.message({ message: msg("T2", { fromMe: true }), chat: chat("a"), live: true });
  router.message({ message: msg("T3", { media: { type: "image" } as Message["media"] }), chat: chat("a"), live: true });
  router.message({ message: msg("T4", { media: { type: "audio" } as Message["media"] }), chat: chat("a"), live: true });
  router.message({ message: msg("T5"), chat: chat("a"), live: true });
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(seen, ["T1", "T5"]);
});

test("fluxo: fila offline só traduz depois do fim e só nas conversas que a IA pode tocar", async () => {
  const seen: string[] = [];
  let syncing = true;
  const router = incomingRouter({
    classify: () => undefined,
    audio: async () => undefined,
    text: async (_chat, message) => void seen.push(message.id),
    notify: () => undefined,
    syncing: () => syncing,
  });
  const open = { lastAt: 1, status: "aberta", archived: false } as const;
  const resolved = { lastAt: 1, status: "resolvida", archived: false } as const;
  router.message({ message: msg("O1"), chat: chat("a"), live: true, offline: true, before: open });
  router.message({ message: msg("O2"), chat: chat("b"), live: true, offline: true, before: resolved });
  assert.deepEqual(seen, []);
  syncing = false;
  await router.flush();
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(seen, ["O1"]);
});

test("botão Traduzir: rota traduz a recebida antiga, grava no cache e registra o uso", async () => {
  const { startApp } = await import("../server/app.ts");
  const jid = "5511999999999@s.whatsapp.net";
  const dataDir = mkdtempSync(join(tmpdir(), "wi-translate-"));
  const seed = new Store(join(dataDir, "inbox.db"));
  seed.addMessage({ chatJid: jid, id: "OLD1", rawJid: jid, fromMe: false, at: 1, text: "Hello, I need a car tomorrow at the airport please", kind: "text" }, false);
  seed.addMessage({ chatJid: jid, id: "MINE", rawJid: jid, fromMe: true, at: 2, text: "Claro, confirmo o carro amanhã", kind: "text" }, false);
  seed.db.close();
  const real = globalThis.fetch;
  const asked: string[] = [];
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    if (new URL(url instanceof Request ? url.url : String(url)).hostname !== "api.deepseek.com") return real(url, init);
    asked.push(JSON.parse(String(init?.body)).messages[1].content);
    const content = JSON.stringify({ from: "en", text: "Olá, preciso de um carro amanhã no aeroporto, por favor" });
    return new Response(JSON.stringify({ choices: [{ message: { content } }], usage: { prompt_tokens: 50, completion_tokens: 20 } }), { status: 200 });
  }) as typeof fetch;
  const app = await startApp({ port: 0, dataDir, distDir: "dist", waDisabled: true });
  const call = (method: string, path: string, body?: unknown) =>
    real(`http://127.0.0.1:${app.port}${path}`, { method, headers: { "x-inbox-token": app.token, "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  const path = (id: string) => `/api/translations/${encodeURIComponent(jid)}/${id}`;
  try {
    const noAi = await call("POST", path("OLD1"));
    assert.equal(noAi.status, 502);
    assert.match(await noAi.text(), /Configure a IA/);
    await call("PUT", "/api/settings", { deepseekApiKey: "sk-teste-0123456789" });
    assert.equal((await call("POST", path("NAOEXISTE"))).status, 404);
    assert.equal((await call("POST", path("MINE"))).status, 502);
    const ok = await call("POST", path("OLD1"));
    assert.equal(ok.status, 200, await ok.clone().text());
    assert.deepEqual(await ok.json(), { from: "en", text: "Olá, preciso de um carro amanhã no aeroporto, por favor" });
    // Segunda vez vem do cache: a IA não é chamada de novo.
    assert.equal((await call("POST", path("OLD1"))).status, 200);
    assert.equal(asked.length, 1);
    assert.deepEqual(await (await call("GET", `/api/translations/${encodeURIComponent(jid)}`)).json(), { OLD1: { from: "en", text: "Olá, preciso de um carro amanhã no aeroporto, por favor" } });
    const usage = (await (await call("GET", "/api/ai/usage?days=all")).json()) as { byKind?: Record<string, unknown> } & Record<string, unknown>;
    assert.match(JSON.stringify(usage), /traduzir/);
  } finally {
    globalThis.fetch = real;
    await app.close();
  }
});

test("texto traduzível: legenda da mídia sem rótulo nem nome do arquivo; enviada, apagada e chamada ficam de fora", () => {
  const base = { fromMe: false, deleted: false, kind: "text", text: "", media: null };
  assert.equal(translatableText({ ...base, text: " Good morning, see you at the hotel " }), "Good morning, see you at the hotel");
  assert.equal(translatableText({ ...base, kind: "image", text: "[Imagem] Thank you! The payment was executed", media: { fileName: null } }), "Thank you! The payment was executed");
  assert.equal(translatableText({ ...base, kind: "document", text: "[Documento] invoice.pdf Please check the invoice", media: { fileName: "invoice.pdf" } }), "Please check the invoice");
  assert.equal(translatableText({ ...base, kind: "image", text: "[Imagem]", media: { fileName: null } }), "");
  assert.equal(translatableText({ ...base, fromMe: true, text: "Good morning" }), "");
  assert.equal(translatableText({ ...base, deleted: true, text: "Good morning" }), "");
  assert.equal(translatableText({ ...base, kind: "call", text: "Chamada de voz perdida" }), "");
});
