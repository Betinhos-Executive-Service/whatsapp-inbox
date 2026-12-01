import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { DatabaseSync } from "node:sqlite";
import { makeEventBuffer } from "@whiskeysockets/baileys";
import pino from "pino";
import { Store } from "../server/db.ts";
import { WhatsApp } from "../server/whatsapp.ts";

const GROUP = "120363000000000001@g.us";
const meta = (participants: string[]) => ({ id: GROUP, subject: "Equipe", participants: participants.map((id) => ({ id })) });

type Inner = {
  sock: unknown;
  rememberGroups(list: unknown[]): void;
  forgetGroup(jid: string): void;
  cachedGroup(jid: string): Promise<{ participants: { id: string }[] } | undefined>;
};

/** Conectado de mentira: `groupMetadata` conta as idas à rede. */
const setup = (network: () => unknown) => {
  const dir = mkdtempSync(join(tmpdir(), "inbox-group-"));
  const wa = new WhatsApp(new Store(join(dir, "inbox.db")), join(dir, "auth"));
  const inner = wa as unknown as Inner;
  const calls: string[] = [];
  inner.sock = {
    groupMetadata: async (jid: string) => {
      calls.push(jid);
      return network();
    },
  };
  wa.state.status = "conectado";
  return { inner, calls, dir };
};

test("envio a grupo: com o grupo guardado devolve os metadados sem ir à rede", async () => {
  const { inner, calls } = setup(() => meta(["rede"]));
  inner.rememberGroups([meta(["a@s.whatsapp.net", "b@s.whatsapp.net"])]);
  const got = await inner.cachedGroup(GROUP);
  assert.deepEqual(got?.participants.map((p) => p.id), ["a@s.whatsapp.net", "b@s.whatsapp.net"]);
  assert.equal(calls.length, 0);
});

test("envio a grupo: sem dado guardado a rede é consultada uma vez e o resultado fica guardado", async () => {
  const { inner, calls } = setup(() => meta(["rede@s.whatsapp.net"]));
  assert.equal((await inner.cachedGroup(GROUP))?.participants[0].id, "rede@s.whatsapp.net");
  await inner.cachedGroup(GROUP);
  assert.equal(calls.length, 1);
});

test("envio a grupo: falha ao buscar (saiu do grupo) vira undefined para o Baileys decidir", async () => {
  const { inner } = setup(() => {
    throw new Error("forbidden");
  });
  assert.equal(await inner.cachedGroup(GROUP), undefined);
});

test("envio a grupo: quem entrou ou saiu descarta a lista velha e o envio usa a nova", async () => {
  const fresh = meta(["a@s.whatsapp.net", "novo@s.whatsapp.net"]);
  const { inner, calls } = setup(() => fresh);
  inner.rememberGroups([meta(["a@s.whatsapp.net"])]);
  assert.equal((await inner.cachedGroup(GROUP))?.participants.length, 1);
  inner.forgetGroup(GROUP); // group-participants.update
  assert.deepEqual((await inner.cachedGroup(GROUP))?.participants.map((p) => p.id), ["a@s.whatsapp.net", "novo@s.whatsapp.net"]);
  assert.equal(calls.length, 1);
});

test("envio a grupo: entrada com mais de 30 min é buscada de novo", async () => {
  const { inner, calls } = setup(() => meta(["rede@s.whatsapp.net"]));
  inner.rememberGroups([meta(["velho@s.whatsapp.net"])]);
  const realNow = Date.now;
  Date.now = () => realNow() + 31 * 60_000;
  try {
    assert.equal((await inner.cachedGroup(GROUP))?.participants[0].id, "rede@s.whatsapp.net");
  } finally {
    Date.now = realNow;
  }
  assert.equal(calls.length, 1);
});

const plan = (db: DatabaseSync) => (db.prepare("explain query plan select raw from messages where id = ? and raw is not null limit 1").all("x") as { detail: string }[]).map((r) => r.detail).join(" | ");

test("rawMessage: a consulta usa o índice messages_id, num banco novo e num banco que já existia", () => {
  const dir = mkdtempSync(join(tmpdir(), "inbox-idx-"));
  const file = join(dir, "inbox.db");
  new Store(file);
  const db = new DatabaseSync(file);
  assert.match(plan(db), /messages_id/);
  // Banco criado antes do índice: sem ele, reabrir tem de criá-lo.
  db.exec("drop index messages_id");
  assert.doesNotMatch(plan(db), /messages_id/);
  db.close();
  new Store(file);
  const again = new DatabaseSync(file);
  assert.match(plan(again), /messages_id/);
  again.close();
});

test("groups.update com a lista completa (groupFetchAllParticipating, aviso dirty) guarda; parcial descarta", async () => {
  const { inner, calls } = setup(() => meta(["rede@s.whatsapp.net"]));
  const ev = makeEventBuffer(pino({ level: "silent" }) as never);
  const sock = { ev, ws: new EventEmitter(), groupMetadata: (inner.sock as { groupMetadata: unknown }).groupMetadata };
  inner.sock = sock;
  (inner as unknown as { listen(sock: unknown, saveCreds: () => Promise<void>): void }).listen(sock, async () => undefined);
  // O Baileys emite groups.update com todos os grupos, participantes inclusos, ao buscar a lista inteira.
  ev.emit("groups.update", [meta(["a@s.whatsapp.net", "b@s.whatsapp.net"])]);
  assert.equal((await inner.cachedGroup(GROUP))?.participants.length, 2);
  assert.equal(calls.length, 0, "a lista completa ficou guardada");
  // Mudança de assunto (sem participantes): o guardado pode ter ficado velho.
  ev.emit("groups.update", [{ id: GROUP, subject: "Equipe nova" }]);
  assert.equal((await inner.cachedGroup(GROUP))?.participants[0].id, "rede@s.whatsapp.net");
  assert.equal(calls.length, 1);
  ev.destroy();
});
