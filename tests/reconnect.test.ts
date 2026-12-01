import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { connectionErrorText, OFFLINE_TIMEOUT, sendErrorText, streamErrorDetail } from "../server/connection-errors.ts";
import { Store } from "../server/db.ts";
import { WhatsApp } from "../server/whatsapp.ts";

const PN = "5511999990000@s.whatsapp.net";

type Inner = {
  sock: unknown;
  setState(patch: Record<string, unknown>): void;
  tracked(kind: string, jid: string, run: () => Promise<string | null>): Promise<string | null>;
  confirm(sent: unknown): Promise<unknown>;
  applyAck(attrs: Record<string, string | undefined>): void;
  retryTimer: NodeJS.Timeout | null;
};

const setup = (authDir?: string) => {
  const dir = mkdtempSync(join(tmpdir(), "inbox-reconnect-"));
  const store = new Store(join(dir, "inbox.db"));
  const wa = new WhatsApp(store, authDir ?? join(dir, "auth"));
  wa.ackTimeoutMs = 80;
  wa.reconnectWaitMs = 200;
  const diag: string[] = [];
  wa.on("diag", (line: string) => diag.push(line));
  return { dir, store, wa, inner: wa as unknown as Inner, diag };
};

test("erros técnicos viram texto claro com o que fazer", () => {
  assert.match(sendErrorText("Connection Closed"), /conexão com o WhatsApp caiu durante o envio.*Reenviar/);
  assert.match(sendErrorText("A conexão com o WhatsApp caiu antes da confirmação."), /Reenviar/);
  assert.match(sendErrorText("getaddrinfo ENOTFOUND web.whatsapp.com"), /Sem internet/);
  assert.equal(sendErrorText("O contato bloqueou o envio."), "O contato bloqueou o envio.");
  assert.match(connectionErrorText(500, "Stream Errored (ack)")!, /reconectando sozinho/);
  assert.match(connectionErrorText(408, "WebSocket Error (getaddrinfo ENOTFOUND web.whatsapp.com)")!, /Sem internet/);
  assert.match(connectionErrorText(440, "Stream Errored (conflict)")!, /outro computador/);
  assert.match(connectionErrorText(405, "Connection Failure")!, /405/);
});

test("o nó do erro de stream vai para o log", () => {
  assert.equal(streamErrorDetail({ data: { tag: "ack", attrs: { id: "ABC", class: "receipt" } } }), "[ack id=ABC class=receipt]");
  assert.equal(streamErrorDetail({ data: null }), null);
  assert.equal(streamErrorDetail(new Error("x")), null);
});

test("envio durante a reconexão espera a conexão voltar e então sai", async () => {
  const { wa, inner } = setup();
  inner.setState({ status: "reconectando" });
  let ran = false;
  const sending = inner.tracked("texto", PN, async () => ((ran = true), "ID1"));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(ran, false, "não tenta enviar antes de reconectar");
  inner.sock = { end: () => undefined };
  inner.setState({ status: "conectado" });
  assert.equal(await sending, "ID1");
  assert.equal(ran, true);
  await wa.stop();
});

test("sem conexão no prazo: falha com o motivo e sem tentar enviar", async () => {
  const { wa, inner } = setup();
  inner.setState({ status: "reconectando" });
  let ran = false;
  await assert.rejects(
    inner.tracked("texto", PN, async () => ((ran = true), "x")),
    (e: Error) => e.message === OFFLINE_TIMEOUT,
  );
  assert.equal(ran, false);
  await wa.stop();
});

test("queda no meio do envio: a tela recebe o motivo em português", async () => {
  const { wa, inner } = setup();
  inner.sock = { end: () => undefined };
  inner.setState({ status: "conectado" });
  await assert.rejects(
    inner.tracked("texto", PN, async () => {
      throw new Error("Connection Closed");
    }),
    /caiu durante o envio.*Reenviar/,
  );
  await wa.stop();
});

test("Reenviar com o mesmo id de algo já confirmado não manda de novo", async () => {
  const { wa, inner } = setup();
  const calls: unknown[] = [];
  inner.sock = { end: () => undefined, sendMessage: async (...args: unknown[]) => (calls.push(args), undefined) };
  inner.setState({ status: "conectado" });
  const id = "3EB0AAAAAAAAAAAAAAAAAA";
  const waiting = inner.confirm({ key: { remoteJid: PN, fromMe: true, id }, message: { conversation: "Oi" }, messageTimestamp: Math.floor(Date.now() / 1000), status: 1 });
  inner.applyAck({ id, from: PN, class: "message" });
  await waiting;
  assert.equal(await wa.send(PN, "Oi", { id }), id);
  assert.equal(calls.length, 0);
  await wa.stop();
});

test("o id escolhido vai para o WhatsApp", async () => {
  const { wa, inner } = setup();
  let options: { messageId?: string } | undefined;
  inner.sock = {
    end: () => undefined,
    sendMessage: async (_jid: string, _content: unknown, o: { messageId?: string }) => {
      options = o;
      return undefined;
    },
  };
  inner.setState({ status: "conectado" });
  await assert.rejects(wa.send(PN, "Oi", { id: "3EB0BBBBBBBBBBBBBBBBBB" }));
  assert.equal(options?.messageId, "3EB0BBBBBBBBBBBBBBBBBB");
  await wa.stop();
});

test("erro ao abrir a conexão não deixa a tela em Iniciando: agenda nova tentativa", async () => {
  const dir = mkdtempSync(join(tmpdir(), "inbox-reconnect-"));
  // Arquivo no lugar da pasta da sessão: o Baileys recusa abrir.
  const authFile = join(dir, "auth");
  writeFileSync(authFile, "x");
  const { wa, inner, diag } = setup(authFile);
  await wa.start();
  assert.equal(wa.state.status, "reconectando");
  assert.match(wa.state.error ?? "", /Não foi possível abrir a conexão/);
  assert.ok(diag.some((l) => l.startsWith("falha ao abrir a conexão")));
  assert.ok(inner.retryTimer, "nova tentativa agendada");
  await wa.stop();
});

test("tentativa presa antes do socket é descartada quando a nova começa", async () => {
  const { wa, inner, diag } = setup();
  // Consulta de versão que nunca responde: a abertura fica parada antes do socket.
  (wa as unknown as { waVersion: () => Promise<undefined> }).waVersion = () => new Promise(() => undefined);
  void wa.start();
  await new Promise((r) => setTimeout(r, 50));
  assert.equal(wa.state.status, "iniciando");
  // "Reconectar agora" no meio da abertura: começa outra tentativa em vez de não fazer nada.
  wa.wake("Reconectando a pedido.");
  await new Promise((r) => setTimeout(r, 50));
  assert.ok(diag.includes("Reconectando a pedido."));
  assert.equal(diag.filter((l) => l === "iniciando conexão" || l.startsWith("reconectando")).length, 2);
  assert.equal(inner.sock, null);
  await wa.stop();
});
