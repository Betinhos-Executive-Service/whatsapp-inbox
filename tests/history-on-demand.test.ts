import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { test } from "node:test";
import { Store } from "../server/db.ts";
import { createHandler } from "../server/http.ts";
import { fakeApi } from "./fake-api.ts";

const PN = "5511999990000@s.whatsapp.net";

test("mensagem mais antiga para pedir histórico ao celular ignora avisos do app", () => {
  const s = new Store(":memory:");
  assert.equal(s.oldestMessageKey(PN), null);
  s.addMessage({ chatJid: PN, id: "aviso", rawJid: PN, fromMe: false, at: 1, text: "Mensagens temporárias ativadas", kind: "system" }, false);
  s.addMessage({ chatJid: PN, id: "b", rawJid: PN, fromMe: true, at: 3, text: "depois", kind: "text" }, false);
  s.addMessage({ chatJid: PN, id: "a", rawJid: PN, fromMe: false, at: 2, text: "primeira", kind: "text" }, false);
  assert.deepEqual(
    (({ id, fromMe, at }) => ({ id, fromMe, at }))(s.oldestMessageKey(PN)!),
    { id: "a", fromMe: false, at: 2 },
  );
});

test("POST /history: 202 quando o pedido sai; 409 com o motivo quando não dá", async () => {
  const store = new Store(":memory:");
  store.addMessage({ chatJid: PN, id: "m1", rawJid: PN, fromMe: false, at: 1, text: "oi", kind: "text" }, false);
  let result: boolean | Error = true;
  const asked: string[] = [];
  const api = fakeApi(store, {
    fetchOlder: async (jid) => {
      asked.push(jid);
      if (result instanceof Error) throw result;
      return result;
    },
  });
  const server = createServer(createHandler(api));
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  api.port = (server.address() as AddressInfo).port;
  const post = () =>
    fetch(`http://127.0.0.1:${api.port}/api/chats/${encodeURIComponent(PN)}/history`, { method: "POST", body: "{}", headers: { "content-type": "application/json" } });
  try {
    const ok = await post();
    assert.equal(ok.status, 202);
    assert.deepEqual(asked, [PN]);
    result = false;
    const empty = await post();
    assert.equal(empty.status, 409);
    assert.match((await empty.json()).error, /Ainda não há mensagem/);
    result = new Error("O WhatsApp não está conectado.");
    const offline = await post();
    assert.equal(offline.status, 409);
    assert.match((await offline.json()).error, /não está conectado/);
  } finally {
    server.close();
  }
});
