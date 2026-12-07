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
