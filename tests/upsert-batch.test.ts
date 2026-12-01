import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { mock, test } from "node:test";
import type { WAMessage } from "@whiskeysockets/baileys";
import { type Chat, type Message, Store } from "../server/db.ts";
import { incomingRouter, offlineAiAllowed, type IncomingEvent } from "../server/incoming.ts";
import { UPSERT_SLICE, WhatsApp } from "../server/whatsapp.ts";

/** Caminho do `messages.upsert` (ver `open()` em whatsapp.ts): lote em fatias e fila ordenada dos eventos. */
type Inner = {
  ingestAll(list: WAMessage[], live: boolean, quiet?: boolean, offline?: boolean): number;
  ingestUpsert(list: WAMessage[], live: boolean, offline: boolean): Promise<void> | undefined;
  ordered(run: () => Promise<void> | undefined): void;
  backlog: Promise<void> | null;
};

const setup = () => {
  const dir = mkdtempSync(join(tmpdir(), "inbox-upsert-"));
  const store = new Store(join(dir, "inbox.db"));
  const wa = new WhatsApp(store, join(dir, "auth"));
  return { store, wa, inner: wa as unknown as Inner };
};

const jid = (n: number) => `551199${String(n).padStart(7, "0")}@s.whatsapp.net`;
const text = (chat: string, id: string, at: number, body = id, fromMe = false) =>
  ({ key: { remoteJid: chat, fromMe, id }, message: { conversation: body }, messageTimestamp: at, pushName: "Fulano" }) as WAMessage;
/** 2.000 mensagens da fila offline em 50 conversas, da mais antiga para a mais nova. */
const burst = (count = 2000, chats = 50) => {
  const start = Math.floor(Date.now() / 1000) - 3 * 3600;
  return Array.from({ length: count }, (_, i) => text(jid(i % chats), `M${i}`, start + i));
};

/** Conta transações de verdade (begin no banco), não os savepoints de dentro. */
const countBegins = (store: Store) => {
  let begins = 0;
  const exec = store.db.exec.bind(store.db);
  mock.method(store.db, "exec", (sql: string) => {
    if (/^begin\b/i.test(sql)) begins++;
    return exec(sql);
  });
  return () => begins;
};

const dump = (store: Store) => ({
  messages: store.db.prepare("select chat_jid, id, from_me, at, text, kind, unread, deleted_at is not null as deleted from messages order by rowid").all(),
  chats: store.db.prepare("select jid, status, unread, archived, last_at, last_text, push_name from chats order by jid").all(),
});

test("lote de 2.000 da fila offline: tudo gravado uma vez, poucas transações e o mesmo banco que mensagem a mensagem", async (t) => {
  const list = burst();
  // Duplicada no mesmo lote (o WhatsApp reentrega): não vira 2ª linha nem 2º evento.
  list.splice(1000, 0, list[10]);
  const { store, wa, inner } = setup();
  const begins = countBegins(store);
  let events = 0;
  wa.on("message", () => events++);
  const t0 = performance.now();
  await inner.ingestUpsert(list, true, true);
  const ms = performance.now() - t0;
  t.diagnostic(`2.000 mensagens em ${ms.toFixed(0)} ms, ${begins()} transações, ${events} eventos "message"`);

  assert.equal(store.db.prepare("select count(*) as n from messages").get()!.n, 2000);
  assert.equal(store.db.prepare("select count(distinct id) as n from messages").get()!.n, 2000);
  assert.equal(events, 2000, "um evento por mensagem nova, nenhum pela duplicada");
  // Até 200 por fatia (menos se a fatia passar de 50 ms): de 11 a algumas dezenas, nunca uma por mensagem.
  assert.ok(begins() >= Math.ceil(list.length / UPSERT_SLICE) && begins() <= 100, `transações por fatia, não por mensagem (${begins()})`);
  assert.equal(store.getChat(jid(0))!.unread, 40);

  // Mesmo resultado do caminho antigo (uma transação por mensagem).
  const old = setup();
  const oldBegins = countBegins(old.store);
  const t1 = performance.now();
  old.inner.ingestAll(list, true, false, true);
  t.diagnostic(`mensagem a mensagem: ${(performance.now() - t1).toFixed(0)} ms, ${oldBegins()} transações`);
  assert.ok(oldBegins() >= 2000);
  assert.deepEqual(dump(store), dump(old.store));
  mock.restoreAll();
});

test("apagada e editada no mesmo lote da original: valem como mensagem a mensagem", async () => {
  const start = Math.floor(Date.now() / 1000) - 3600;
  const list = burst(450, 3);
  const chat = jid(1);
  // A apagada e a editada referem mensagens que estão em fatias anteriores do mesmo lote.
  list.push({ key: { remoteJid: chat, fromMe: false, id: "R1" }, message: { protocolMessage: { type: 0, key: { remoteJid: chat, id: "M1" } } }, messageTimestamp: start } as WAMessage);
  list.push({ key: { remoteJid: chat, fromMe: false, id: "E1" }, message: { protocolMessage: { type: 14, key: { remoteJid: chat, id: "M4" }, editedMessage: { conversation: "corrigida" } } }, messageTimestamp: start } as WAMessage);
  const a = setup();
  await a.inner.ingestUpsert(list, true, true);
  const b = setup();
  b.inner.ingestAll(list, true, false, true);
  assert.equal(a.store.getMessage(chat, "M1")!.deleted, true);
  assert.equal(a.store.getMessage(chat, "M4")!.text, "corrigida");
  assert.deepEqual(dump(a.store), dump(b.store));
});

test("durante a rajada de 2.000, outro pedido ao servidor responde em menos de 300 ms", async (t) => {
  const { store, inner } = setup();
  // Servidor mínimo que lê o banco como a lista da tela.
  const server = createServer((_req, res) => res.end(JSON.stringify(store.listChats(100).length)));
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
  await fetch(url).then((r) => r.text()); // aquece a conexão e o servidor

  let maxGap = 0;
  let last = performance.now();
  const tick = setInterval(() => {
    const now = performance.now();
    maxGap = Math.max(maxGap, now - last);
    last = now;
  }, 1);
  let done = false;
  last = performance.now();
  const ingest = inner.ingestUpsert(burst(), true, true)!.then(() => (done = true));
  const asked = performance.now();
  const timer = await new Promise<number>((r) => setTimeout(() => r(performance.now() - asked), 0));
  const answer = await fetch(url).then((r) => r.text());
  const took = performance.now() - asked;
  const answeredDuring = !done;
  await ingest;
  clearInterval(tick);
  server.close();
  t.diagnostic(`setTimeout(0) em ${timer.toFixed(0)} ms; pedido HTTP em ${took.toFixed(0)} ms (${answeredDuring ? "durante" : "depois de"} a gravação); maior trava do loop ${maxGap.toFixed(0)} ms`);
  assert.ok(Number(answer) >= 0);
  assert.ok(timer < 300, `setTimeout(0) esperou ${timer} ms`);
  assert.ok(took < 300, `pedido levou ${took} ms`);
  assert.ok(maxGap < 300, `loop travado por ${maxGap} ms`);
  assert.equal(store.db.prepare("select count(*) as n from messages").get()!.n, 2000);
});

test("lote que chega enquanto outro grava espera a vez; recibo também; o stop() espera terminar de gravar", async () => {
  const { store, wa, inner } = setup();
  const big = burst(1000, 5);
  const late = [text(jid(0), "TARDE", Math.floor(Date.now() / 1000))];
  const seen: boolean[] = [];
  inner.ordered(() => inner.ingestUpsert(big, true, true));
  inner.ordered(() => inner.ingestUpsert(late, true, false));
  // Recibo do último do lote grande: só roda depois que ele foi gravado.
  inner.ordered(() => void seen.push(!!store.getMessage(jid(999 % 5), "M999")));
  assert.ok(inner.backlog, "há lote em andamento");
  // Queda/encerramento no meio: o que já chegou termina de gravar e nada quebra.
  await wa.stop();
  assert.deepEqual(seen, [true]);
  assert.equal(inner.backlog, null);
  const ids = store.db.prepare("select id from messages order by rowid").all().map((r) => String(r.id));
  assert.equal(ids.length, 1001);
  assert.equal(ids.at(-1), "TARDE", "o 2º lote entrou depois do 1º inteiro");
});

test("banco fechado no meio do lote (stop() passou do teto e o app fechou o banco): o laço das fatias termina", async () => {
  const { store, wa, inner } = setup();
  const diag: string[] = [];
  wa.on("diag", (l: string) => diag.push(l));
  let done = false;
  const rest = inner.ingestUpsert(burst(3000), true, true);
  assert.ok(rest, "lote em fatias");
  void rest.then(() => (done = true));
  store.db.close();
  await new Promise((r) => setTimeout(r, 300));
  const failed = diag.filter((l) => l.startsWith("fatia de 0")).length;
  assert.ok(done, `laço preso: ${failed} linhas "fatia de 0" no log em 300 ms`);
  assert.ok(failed <= 1, `${failed} linhas de fatia que não gravou`);
});

// ---- IA da fila offline (incoming.ts)

const fakeMessage = (id: string, extra: Partial<Message> = {}) => ({ id, fromMe: false, kind: "text", media: null, ...extra }) as Message;
const fakeChat = (jid: string, extra: Partial<Chat> = {}) => ({ jid, archived: false, mutedUntil: null, ...extra }) as Chat;

const fakeActions = () => {
  const calls = { classify: [] as string[], audio: [] as { jid: string; id: string; ai: boolean }[], notify: [] as string[], busy: 0, maxBusy: 0 };
  let syncing = true;
  const router = incomingRouter({
    classify: (jid) => calls.classify.push(jid),
    audio: async (chat, message, ai) => {
      calls.busy++;
      calls.maxBusy = Math.max(calls.maxBusy, calls.busy);
      calls.audio.push({ jid: chat.jid, id: message.id, ai });
      await new Promise((r) => setTimeout(r, 5));
      calls.busy--;
    },
    notify: (chat) => calls.notify.push(chat.jid),
    syncing: () => syncing,
  });
  return { calls, router, setSyncing: (v: boolean) => (syncing = v) };
};

test("regra da IA da fila: conversa resolvida ou arquivada antes da fila fica de fora; aberta, aguardando e nova entram", () => {
  assert.equal(offlineAiAllowed({ lastAt: 1, status: "resolvida", archived: false }), false);
  assert.equal(offlineAiAllowed({ lastAt: 1, status: "aberta", archived: true }), false);
  assert.equal(offlineAiAllowed({ lastAt: 1, status: "aberta", archived: false }), true);
  assert.equal(offlineAiAllowed({ lastAt: 1, status: "aguardando", archived: false }), false);
  assert.equal(offlineAiAllowed(null), true);
});

test("fila offline: nada de IA durante a fila; no fim, só as abertas classificam e transcrevem, um áudio por vez", async () => {
  const { calls, router, setSyncing } = fakeActions();
  const audio = (id: string) => fakeMessage(id, { media: { type: "audio" } as Message["media"] });
  const ev = (chatJid: string, message: Message, before: IncomingEvent["before"]): IncomingEvent => ({ message, chat: fakeChat(chatJid), live: true, offline: true, before });
  const open = { lastAt: 1, status: "aberta" as const, archived: false };
  router.message(ev("aberta", fakeMessage("a1"), open));
  router.message(ev("aberta", audio("a2"), { ...open, lastAt: 2 }));
  router.message(ev("resolvida", fakeMessage("r1"), { ...open, status: "resolvida" }));
  // A 1ª da fila reabriu a conversa; a 2ª já a vê aberta, mas vale o estado de antes da fila.
  router.message(ev("resolvida", audio("r2"), open));
  router.message(ev("arquivada", fakeMessage("x1"), { ...open, archived: true }));
  router.message(ev("arquivada", audio("x2"), { ...open, archived: true }));
  router.message(ev("nova", fakeMessage("n1"), null));
  assert.deepEqual(calls, { classify: [], audio: [], notify: [], busy: 0, maxBusy: 0 }, "nada durante a fila");

  setSyncing(false);
  router.connection({ syncing: false });
  await router.flush();
  assert.deepEqual(calls.classify, ["aberta", "nova"]);
  assert.deepEqual(calls.audio, [
    { jid: "aberta", id: "a2", ai: true },
    { jid: "resolvida", id: "r2", ai: false },
    { jid: "arquivada", id: "x2", ai: false },
  ], "áudio de resolvida/arquivada só é baixado, sem transcrever");
  assert.equal(calls.maxBusy, 1, "um áudio por vez");
  assert.deepEqual(calls.notify, [], "fila offline não notifica");
});

test("fila offline de verdade (WhatsApp → roteador): a conversa resolvida e a arquivada não pedem classificação", async () => {
  const { store, wa, inner } = setup();
  const { calls, router, setSyncing } = fakeActions();
  wa.on("message", (e) => router.message(e));
  store.ensureChat(jid(1), { status: "resolvida" });
  store.ensureChat(jid(2), { status: "aberta" });
  store.updateChat(jid(2), { archived: true });
  store.ensureChat(jid(3), { status: "aberta" });
  const at = Math.floor(Date.now() / 1000) - 3600;
  await inner.ingestUpsert([text(jid(1), "R", at), text(jid(1), "R2", at + 1), text(jid(2), "X", at), text(jid(3), "A", at), text(jid(4), "N", at)], true, true);
  // As mensagens reabrem a resolvida (não lida, como sempre), mas a IA olha o estado de antes da fila.
  assert.equal(store.getChat(jid(1))!.status, "aberta");
  assert.equal(store.getChat(jid(1))!.unread, 2);
  assert.deepEqual(calls.classify, []);
  setSyncing(false);
  router.connection({ syncing: false });
  assert.deepEqual(calls.classify.sort(), [jid(3), jid(4)]);
});

test("mensagem ao vivo (notify) segue igual: não lida, notificação, classificação e áudio na hora, mesmo durante a fila", async () => {
  const { store, wa, inner } = setup();
  const { calls, router } = fakeActions(); // a fila offline ainda está chegando
  const events: { live: boolean; offline?: boolean }[] = [];
  wa.on("message", (e) => {
    events.push({ live: e.live, offline: e.offline });
    router.message(e);
  });
  const now = Math.floor(Date.now() / 1000);
  assert.equal(inner.ingestUpsert([text(jid(7), "V1", now)], true, false), undefined, "lote pequeno grava na hora, sem esperar");
  assert.deepEqual(events, [{ live: true, offline: false }]);
  assert.equal(store.getChat(jid(7))!.unread, 1);
  assert.deepEqual(calls.notify, [jid(7)]);
  assert.deepEqual(calls.classify, [jid(7)]);
  router.message({ message: fakeMessage("au", { media: { type: "audio" } as Message["media"] }), chat: fakeChat(jid(7)), live: true, offline: false });
  assert.deepEqual(calls.audio, [{ jid: jid(7), id: "au", ai: true }]);
  assert.deepEqual(calls.classify, [jid(7), jid(7)]);
  // Ligação não pede classificação; minha mensagem não classifica nem notifica.
  router.message({ message: fakeMessage("c", { kind: "call" }), chat: fakeChat(jid(7)), live: true });
  router.message({ message: fakeMessage("m", { fromMe: true }), chat: fakeChat(jid(7)), live: true });
  assert.deepEqual(calls.classify, [jid(7), jid(7)]);
  assert.deepEqual(calls.notify, [jid(7), jid(7), jid(7)]);
});
