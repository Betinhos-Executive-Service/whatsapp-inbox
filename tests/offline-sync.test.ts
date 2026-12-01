import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { makeEventBuffer, type WAMessage } from "@whiskeysockets/baileys";
import pino from "pino";
import { Store } from "../server/db.ts";
import { WhatsApp, type ConnectionState } from "../server/whatsapp.ts";

const PN = "5511999990000@s.whatsapp.net";

type Inner = {
  sock: unknown;
  syncTimer: unknown;
  beginSync(sock: unknown, me: string | null): void;
  endSync(sock: unknown, reason: "aviso" | "inatividade" | "teto"): void;
  countOffline(sock: unknown, count: number): void;
};

const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));
const msg = (id: string) => ({ key: { remoteJid: PN, fromMe: false, id }, message: { conversation: id }, messageTimestamp: 1 }) as WAMessage;

/** Socket falso com o emissor de eventos real do Baileys (o mesmo `buffer`/`flush` do socket). */
const fakeSock = (wa: WhatsApp) => {
  const ev = makeEventBuffer(pino({ level: "silent" }) as never);
  const sock = { ev, end: () => undefined };
  const inner = wa as unknown as Inner;
  const seen: string[] = [];
  const batches: { ids: string[]; syncing: boolean }[] = [];
  // Igual ao tratador de messages.upsert de open(): "append" conta na fila; o resto só é gravado.
  ev.on("messages.upsert", ({ messages, type }) => {
    const ids = messages.map((m) => m.key.id!);
    seen.push(...ids);
    batches.push({ ids, syncing: !!wa.state.syncing });
    if (type === "append") inner.countOffline(sock, messages.length);
  });
  return { ev, sock, seen, batches };
};

const setup = (times: { tick: number; idle: number; max?: number }) => {
  const dir = mkdtempSync(join(tmpdir(), "inbox-sync-"));
  const wa = new WhatsApp(new Store(join(dir, "inbox.db")), join(dir, "auth"));
  wa.syncTickMs = times.tick;
  wa.syncIdleMs = times.idle;
  wa.syncMaxMs = times.max ?? 60_000;
  const diag: string[] = [];
  const states: ConnectionState[] = [];
  wa.on("diag", (line: string) => diag.push(line));
  wa.on("connection", (s: ConnectionState) => states.push(s));
  const inner = wa as unknown as Inner;
  /** Abre a "conexão": o socket já vem retendo eventos, como o Baileys faz com sessão salva. */
  const open = (sock: { ev: { buffer(): void } }) => {
    inner.sock = sock;
    sock.ev.buffer();
    inner.beginSync(sock, null);
  };
  const ended = () =>
    new Promise<number>((resolve) => {
      if (!wa.state.syncing) return resolve(Date.now());
      const on = (s: ConnectionState) => {
        if (s.syncing) return;
        wa.off("connection", on);
        resolve(Date.now());
      };
      wa.on("connection", on);
    });
  return { wa, inner, diag, states, open, ended };
};

test("fila offline: o retido pelo Baileys sai em lotes durante a fila, sem perder nem repetir evento", async () => {
  const { wa, open } = setup({ tick: 20, idle: 10_000 });
  const { ev, sock, seen, batches } = fakeSock(wa);
  const updates: string[] = [];
  ev.on("messages.update", (list) => updates.push(...list.map((u) => u.key.id!)));
  open(sock);

  ev.emit("messages.upsert", { messages: [msg("A"), msg("B")], type: "append" });
  assert.deepEqual(seen, [], "retido no buffer do socket");
  await delay(60);
  assert.deepEqual(batches, [{ ids: ["A", "B"], syncing: true }], "1º lote saiu com a fila ainda aberta");

  // Mensagem processada como o Baileys faz (createBufferedFunction) e solta no meio do trabalho pelo tique.
  const upsert = ev.createBufferedFunction(async (m: WAMessage) => {
    ev.emit("messages.upsert", { messages: [m], type: "append" });
    await delay(50);
    ev.emit("messages.update", [{ key: m.key, update: { status: 3 } }]);
  });
  await upsert(msg("C"));
  // O Baileys volta a reter (ex.: nó do fim de um lote); o tique solta de novo.
  ev.buffer();
  ev.emit("messages.upsert", { messages: [msg("D"), msg("E")], type: "append" });
  await delay(60);
  await delay(150); // passa do debounce de 100 ms do createBufferedFunction

  assert.deepEqual(seen, ["A", "B", "C", "D", "E"], "cada mensagem uma vez, na ordem");
  assert.deepEqual(updates, ["C"], "o recibo também sai uma vez");
  assert.ok(batches.length >= 3, `vários lotes, não um só no fim (${batches.length})`);
  assert.ok(batches.every((b) => b.syncing), "todos os lotes saíram com a fila aberta");
  assert.equal(wa.state.syncing, true);
  await wa.stop();
  ev.destroy();
});

test("fila sem aviso de fim: termina pela inatividade depois da última mensagem; as ao vivo não seguram", async () => {
  const { wa, diag, open, ended } = setup({ tick: 10, idle: 150 });
  const { ev, sock } = fakeSock(wa);
  open(sock);
  ev.flush();
  const done = ended();
  ev.emit("messages.upsert", { messages: [msg("A")], type: "append" });
  await delay(80);
  ev.emit("messages.upsert", { messages: [msg("B"), msg("C")], type: "append" });
  const last = Date.now();
  // Mensagens ao vivo continuam chegando e não adiam o fim.
  const live = setInterval(() => ev.emit("messages.upsert", { messages: [msg(`L${Date.now()}`)], type: "notify" }), 30);
  const at = await done;
  clearInterval(live);
  assert.equal(wa.state.syncing, false);
  assert.ok(at - last >= 150, `não termina antes do prazo (${at - last} ms)`);
  assert.ok(at - last < 400, `termina logo depois do prazo (${at - last} ms)`);
  assert.match(diag.at(-1)!, /^fila offline terminou em \d+s \(inatividade: 0\.15 s sem mensagem nova\): 3 mensagem\(ns\)$/);
  assert.equal(wa.state.received, 3);
  await wa.stop();
  ev.destroy();
});

test("fila vazia: termina sozinha no prazo de inatividade contado desde a abertura", async () => {
  const { wa, inner, diag, open, ended } = setup({ tick: 10, idle: 120 });
  const { ev, sock } = fakeSock(wa);
  const start = Date.now();
  open(sock);
  const at = await ended();
  assert.ok(at - start >= 120 && at - start < 400, `${at - start} ms`);
  assert.match(diag.at(-1)!, /\(inatividade: .*\): 0 mensagem\(ns\)$/);
  assert.equal(wa.state.received, 0);
  assert.equal(inner.syncTimer, null, "tique parado");
  await wa.stop();
  ev.destroy();
});

test("received cresce com a fila e vai no estado emitido em connection; atrasada depois do fim não mexe", async () => {
  const { wa, diag, states, open, ended } = setup({ tick: 20, idle: 200 });
  const { ev, sock } = fakeSock(wa);
  open(sock);
  assert.deepEqual(
    { syncing: states.at(-1)!.syncing, received: states.at(-1)!.received },
    { syncing: true, received: 0 },
  );
  ev.emit("messages.upsert", { messages: [msg("A"), msg("B")], type: "append" });
  await delay(60);
  ev.emit("messages.upsert", { messages: [msg("C"), msg("D"), msg("E")], type: "append" });
  await delay(60);
  const during = states.filter((s) => s.syncing).map((s) => s.received);
  assert.deepEqual(during, [0, 2, 5]);
  await ended();
  assert.deepEqual({ syncing: states.at(-1)!.syncing, received: states.at(-1)!.received }, { syncing: false, received: 5 });
  ev.emit("messages.upsert", { messages: [msg("F")], type: "append" });
  assert.equal(wa.state.received, 5);
  assert.equal(diag.at(-1), "1 mensagem(ns) atrasada(s) depois da fila offline");
  await wa.stop();
  ev.destroy();
});

test("aviso de fim do WhatsApp antes da inatividade: termina na hora e não termina de novo", async () => {
  const { wa, inner, diag, open } = setup({ tick: 10, idle: 100 });
  const { ev, sock } = fakeSock(wa);
  open(sock);
  ev.emit("messages.upsert", { messages: [msg("A")], type: "append" });
  await delay(30);
  inner.endSync(sock, "aviso");
  assert.equal(wa.state.syncing, false);
  assert.match(diag.at(-1)!, /\(aviso do WhatsApp\): 1 mensagem\(ns\)$/);
  assert.equal(inner.syncTimer, null);
  await delay(200);
  assert.equal(diag.filter((l) => l.startsWith("fila offline terminou")).length, 1);
  await wa.stop();
  ev.destroy();
});

test("sem pausa nem aviso: o teto encerra a fila", async () => {
  const { wa, diag, open, ended } = setup({ tick: 10, idle: 1_000, max: 120 });
  const { ev, sock } = fakeSock(wa);
  open(sock);
  const feed = setInterval(() => ev.emit("messages.upsert", { messages: [msg(`M${Date.now()}`)], type: "append" }), 20);
  await ended();
  clearInterval(feed);
  assert.match(diag.find((l) => l.startsWith("fila offline terminou"))!, /\(teto de 0\.12 s, sem aviso de fim\)/);
  await wa.stop();
  ev.destroy();
});

test("queda no meio da fila: o tique para e nada do socket antigo vaza para o novo", async () => {
  const { wa, inner, diag, open } = setup({ tick: 10, idle: 60_000 });
  const old = fakeSock(wa);
  open(old.sock);
  old.ev.emit("messages.upsert", { messages: [msg("A")], type: "append" });
  await delay(30);
  assert.equal(wa.state.received, 1);
  // Conexão caiu (o tratador de "close" zera o socket) e outra abriu.
  inner.sock = null;
  await delay(30);
  assert.equal(inner.syncTimer, null, "o tique do socket antigo parou sozinho");
  const fresh = fakeSock(wa);
  open(fresh.sock);
  assert.equal(wa.state.received, 0);
  // Lote atrasado do socket antigo: não conta na fila nova nem a adia.
  old.ev.buffer();
  old.ev.emit("messages.upsert", { messages: [msg("X")], type: "append" });
  await delay(40);
  assert.deepEqual(old.seen, ["A"], "ninguém mais solta o buffer do socket antigo");
  old.ev.flush();
  assert.equal(wa.state.received, 0);
  inner.endSync(old.sock, "inatividade");
  assert.equal(wa.state.syncing, true, "fim vindo do socket antigo é ignorado");
  assert.equal(diag.filter((l) => l.startsWith("fila offline terminou")).length, 0);
  await wa.stop();
  old.ev.destroy();
  fresh.ev.destroy();
});

// ---- Caminho real dos tratadores (`listen`): contagem na saída do socket e fim só com a fila ordenada vazia

type Wired = Inner & {
  listen(sock: unknown, saveCreds: () => Promise<void>): void;
  backlog: Promise<void> | null;
  lastOfflineAt: number;
};

/** Socket falso ligado aos tratadores de verdade de `open()`. */
const wiredSock = (wa: WhatsApp) => {
  const ev = makeEventBuffer(pino({ level: "silent" }) as never);
  const sock = { ev, ws: new EventEmitter(), end: () => undefined };
  (wa as unknown as Wired).listen(sock, async () => undefined);
  return { ev, sock };
};
const many = (count: number, prefix: string) => Array.from({ length: count }, (_, i) => msg(`${prefix}${i}`));
const rows = (wa: WhatsApp) => Number((wa as unknown as { store: Store }).store.db.prepare("select count(*) as n from messages").get()!.n);

test("lote da fila que chega enquanto outro grava conta na hora; o fim por inatividade espera a fila ordenada esvaziar", async () => {
  const { wa, open, ended } = setup({ tick: 10, idle: 60 });
  const inner = wa as unknown as Wired;
  const { ev, sock } = wiredSock(wa);
  open(sock);
  ev.emit("messages.upsert", { messages: many(6000, "B"), type: "append" });
  await delay(30); // o tique já soltou o 1º lote, que ainda grava
  ev.emit("messages.upsert", { messages: many(20, "L"), type: "append" });
  assert.equal(inner.backlog !== null, true, "o 2º lote espera na fila ordenada");
  await ended();
  const pending = inner.backlog !== null;
  const received = wa.state.received;
  await inner.backlog;
  assert.equal(pending, false, "terminou com lote da fila ainda por gravar");
  assert.equal(received, 6020);
  assert.equal(rows(wa), 6020);
  await wa.stop();
  ev.destroy();
});

test("aviso de fim do WhatsApp com lote ainda gravando: o fim espera a fila ordenada", async () => {
  const { wa, open, ended } = setup({ tick: 10, idle: 10_000 });
  const inner = wa as unknown as Wired;
  const { ev, sock } = wiredSock(wa);
  open(sock);
  ev.emit("messages.upsert", { messages: many(6000, "B"), type: "append" });
  await delay(30);
  assert.equal(inner.backlog !== null, true, "lote gravando em fatias");
  ev.emit("connection.update", { receivedPendingNotifications: true });
  await ended();
  assert.equal(inner.backlog, null, "o aviso encerrou com lote ainda gravando");
  assert.equal(rows(wa), 6000);
  assert.equal(wa.state.received, 6000);
  await wa.stop();
  ev.destroy();
});

test("mensagem enviada por este aparelho (eco do envio) não conta nem adia o fim; a minha vinda do celular conta", async () => {
  const { wa, ended } = setup({ tick: 10, idle: 80 });
  const inner = wa as unknown as Wired;
  const { ev, sock } = wiredSock(wa);
  inner.sock = sock;
  inner.beginSync(sock, null);
  const PENDING = 1; // proto.WebMessageInfo.Status.PENDING: o envio local, antes do servidor confirmar
  const SERVER_ACK = 2; // o que vem decifrado do servidor, inclusive o que eu mandei pelo celular
  const own = (id: string, status: number) => ({ ...msg(id), key: { remoteJid: PN, fromMe: true, id }, status }) as WAMessage;
  ev.emit("messages.upsert", { messages: [msg("R1"), own("CELULAR", SERVER_ACK), own("AQUI", PENDING)], type: "append" });
  assert.equal(rows(wa), 3, "as três são gravadas");
  const after = inner.lastOfflineAt;
  await delay(20);
  ev.emit("messages.upsert", { messages: [own("AQUI2", PENDING)], type: "append" });
  assert.equal(inner.lastOfflineAt, after, "o eco do envio não adia o fim");
  await ended();
  assert.equal(wa.state.received, 2);
  await wa.stop();
  ev.destroy();
});
