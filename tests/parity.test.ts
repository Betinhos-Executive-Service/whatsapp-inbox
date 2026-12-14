import assert from "node:assert/strict";
import { test } from "node:test";
import { Store, type IncomingMessage } from "../server/db.ts";
import { EDIT_WINDOW_MS, editedText, extractAction, REVOKE_WINDOW_MS, sentChangeError } from "../server/text.ts";

const PN = "5511999990000@s.whatsapp.net";
const GROUP = "120363000000000000@g.us";
const msg = (over: Partial<IncomingMessage> = {}): IncomingMessage => ({
  chatJid: PN,
  id: `m${Math.random()}`,
  rawJid: PN,
  fromMe: false,
  at: Date.now(),
  text: "Olá",
  kind: "text",
  ...over,
});

test("extractAction reconhece editar e reagir (apagar fica com revokedId)", () => {
  assert.equal(extractAction({ protocolMessage: { type: 0, key: { id: "A" } } }), null);
  assert.deepEqual(
    extractAction({ protocolMessage: { type: 14, key: { id: "A" }, editedMessage: { conversation: "novo" } } }),
    { type: "edit", id: "A", text: "novo" },
  );
  assert.deepEqual(extractAction({ reactionMessage: { key: { id: "A" }, text: "👍" } }), { type: "reaction", id: "A", emoji: "👍" });
  assert.deepEqual(extractAction({ reactionMessage: { key: { id: "A" }, text: "" } }), { type: "reaction", id: "A", emoji: "" });
  // Outros protocolos (ex.: sincronização de chaves) continuam ignorados.
  assert.equal(extractAction({ protocolMessage: { type: 6, key: { id: "A" } } }), null);
  assert.equal(extractAction({ conversation: "oi" }), null);
});

test("editedText lê a edição que chega por messages.update", () => {
  assert.equal(editedText({ message: { editedMessage: { message: { conversation: "novo" } } } }), "novo");
  assert.equal(editedText({ message: { editedMessage: { message: { extendedTextMessage: { text: "com link" } } } } }), "com link");
  assert.equal(editedText({ status: 3 } as never), null);
  assert.equal(editedText(undefined), null);
});

test("status de entrega só avança e só vale para as minhas", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "eu", fromMe: true, ack: 1 }), true);
  s.addMessage(msg({ id: "ele" }), true);
  assert.equal(s.setAck(PN, "eu", 4)?.ack, 4);
  assert.equal(s.setAck(PN, "eu", 3), null, "entregue depois de lida não volta");
  assert.equal(s.getMessage(PN, "eu")?.ack, 4);
  assert.equal(s.setAck(PN, "ele", 3), null);
  assert.equal(s.getMessage(PN, "ele")?.ack, null);
});

test("apagada para todos some com as reações; apagada para mim leva as reações junto", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "a", text: "segredo" }), true);
  s.setReaction(PN, "a", PN, "👍");
  assert.deepEqual(s.markRevoked(PN, "a")?.reactions, []);
  s.addMessage(msg({ id: "b" }), true);
  s.setReaction(PN, "b", "me", "❤️");
  assert.ok(s.deleteMessage(PN, "b"));
  assert.equal(s.db.prepare("select count(*) n from reactions where message_id = 'b'").get()?.n, 0);
});

test("edição troca o texto, marca editada e mantém o autor no grupo", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "a", at: 1000, text: "oi" }), true);
  s.addMessage(msg({ id: "b", at: 2000, text: "depois" }), true);
  const r = s.editMessage(PN, "a", "olá", 3000);
  assert.equal(r?.message.text, "olá");
  assert.equal(r?.message.editedAt, 3000);
  assert.equal(s.getChat(PN)?.lastText, "depois", "editar uma antiga não mexe na prévia");

  s.addMessage(msg({ chatJid: GROUP, rawJid: GROUP, participant: "55@s.whatsapp.net", id: "g", text: "Ana: oi" }), true);
  assert.equal(s.editMessage(GROUP, "g", "olá")?.message.text, "Ana: olá");
  assert.equal(s.messageText(GROUP, "g"), "olá");
});

test("reações: uma por pessoa, trocar e tirar", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "a" }), true);
  s.setReaction(PN, "a", PN, "👍", 1);
  s.setReaction(PN, "a", "me", "❤️", 2);
  s.setReaction(PN, "a", PN, "😂", 3);
  assert.deepEqual(s.getMessage(PN, "a")?.reactions, [
    { emoji: "❤️", fromMe: true, name: "Você" },
    { emoji: "😂", fromMe: false, name: "+5511999990000" },
  ]);
  s.setReaction(PN, "a", "me", "");
  assert.deepEqual(s.listMessages(PN, null)[0].reactions, [{ emoji: "😂", fromMe: false, name: "+5511999990000" }]);
});

test("reações mostram quem reagiu: contato salvo, LID pelo número, desconhecido", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ chatJid: GROUP, rawJid: GROUP, participant: PN, id: "g", text: "Ana: oi" }), true);
  s.setNames(PN, { saved: "Ana" });
  s.setNames("5511888880000@s.whatsapp.net", { push: "Bruno" });
  s.mapLid("123@lid", "5511888880000@s.whatsapp.net");
  s.setReaction(GROUP, "g", PN, "👍", 1);
  s.setReaction(GROUP, "g", "123@lid", "👍", 2);
  s.setReaction(GROUP, "g", "999@lid", "😂", 3);
  assert.deepEqual(s.getMessage(GROUP, "g")?.reactions.map((r) => r.name), ["Ana", "Bruno", "Participante"]);
});

test("reação de LID sem contato usa o nome de perfil já visto nas mensagens do grupo", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ chatJid: GROUP, rawJid: GROUP, participant: "777@lid", id: "c1", at: 1, text: "Carol: Bom dia!" }), true);
  s.addMessage(msg({ chatJid: GROUP, rawJid: GROUP, participant: "888@lid", id: "c2", at: 2, text: "Participante: oi" }), true);
  s.setReaction(GROUP, "c1", "777@lid", "👍", 3);
  s.setReaction(GROUP, "c1", "888@lid", "❤️", 4);
  assert.deepEqual(s.getMessage(GROUP, "c1")?.reactions.map((r) => r.name), ["Carol", "Participante"]);
  // O nome de perfil gravado na reação vale mais que o autor antigo.
  s.setNames("888@lid", { push: "Diego" });
  assert.deepEqual(s.getMessage(GROUP, "c1")?.reactions.map((r) => r.name), ["Carol", "Diego"]);
});

test("markRead devolve exatamente as não lidas, mesmo fora de ordem", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "nova", at: Date.now() }), true);
  // Histórico mais recente que a não lida não entra no recibo.
  s.addMessage(msg({ id: "hist", at: Date.now() + 1000 }), false);
  assert.deepEqual(s.markRead(PN).map((k) => k.id), ["nova"]);
  assert.deepEqual(s.markRead(PN), []);
});

test("mensagem enviada guarda o proto para retry", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "eu", fromMe: true, raw: new Uint8Array([1, 2, 3]) }), true);
  assert.deepEqual([...(s.rawMessage("eu") ?? [])], [1, 2, 3]);
  assert.equal(s.rawMessage("outra"), null);
});

test("prazos do WhatsApp para editar e apagar mensagem enviada", () => {
  const now = 10 * REVOKE_WINDOW_MS;
  const mine = { fromMe: true, kind: "text", at: now - 60_000, deletedAt: null };
  assert.equal(sentChangeError(mine, "edit", now), null);
  assert.equal(sentChangeError(mine, "revoke", now), null);
  assert.match(sentChangeError({ ...mine, fromMe: false }, "revoke", now) ?? "", /enviadas por você/);
  assert.match(sentChangeError({ ...mine, kind: "image" }, "edit", now) ?? "", /texto/);
  assert.equal(sentChangeError({ ...mine, kind: "image" }, "revoke", now), null, "mídia pode ser apagada");
  assert.match(sentChangeError({ ...mine, at: now - EDIT_WINDOW_MS - 1 }, "edit", now) ?? "", /15 minutos/);
  assert.equal(sentChangeError({ ...mine, at: now - EDIT_WINDOW_MS - 1 }, "revoke", now), null);
  assert.match(sentChangeError({ ...mine, at: now - REVOKE_WINDOW_MS - 1 }, "revoke", now) ?? "", /60 horas/);
  assert.match(sentChangeError({ ...mine, deletedAt: now }, "revoke", now) ?? "", /já foi apagada/);
});

test("markReadElsewhere: lida no celular zera até a mensagem lida e mantém as mais novas", () => {
  const s = new Store(":memory:");
  const now = Date.now();
  s.addMessage(msg({ id: "a", at: now }), true);
  s.addMessage(msg({ id: "b", at: now + 1000 }), true);
  s.addMessage(msg({ id: "c", at: now + 2000 }), true);
  s.updateChat(PN, { markedUnread: true });
  assert.equal(s.markReadElsewhere(PN, ["b"]), true);
  assert.equal(s.getChat(PN)?.unread, 1);
  assert.equal(s.getChat(PN)?.markedUnread, false);
  // O recibo seguinte (só "c") zera; repetir não muda nada.
  assert.equal(s.markReadElsewhere(PN, ["c"]), true);
  assert.equal(s.getChat(PN)?.unread, 0);
  assert.equal(s.markReadElsewhere(PN, ["c"]), false);
});

test("markReadElsewhere: o horário do 'marcar como lida' preserva as mensagens que chegaram depois", () => {
  const s = new Store(":memory:");
  const now = Date.now();
  s.addMessage(msg({ id: "a", at: now }), true);
  s.addMessage(msg({ id: "b", at: now + 5000 }), true);
  assert.equal(s.markReadElsewhere(PN, [], now + 999), true);
  assert.equal(s.getChat(PN)?.unread, 1);
  // A mesma ação relida na reconexão não muda nada: não avisa "lida" (o app apagaria a notificação de "b").
  assert.equal(s.markReadElsewhere(PN, [], now + 999), false);
});

test("markReadElsewhere: 'marcar como lida' sem horário só tira a marca", () => {
  const s = new Store(":memory:");
  s.addMessage(msg({ id: "a", at: Date.now() }), true);
  s.updateChat(PN, { markedUnread: true });
  assert.equal(s.markReadElsewhere(PN, [], 0), true);
  assert.equal(s.getChat(PN)?.unread, 1);
  assert.equal(s.getChat(PN)?.markedUnread, false);
});

test("markReadElsewhere: só ids desconhecidos zeram a conversa inteira; misturados valem os conhecidos", () => {
  const s = new Store(":memory:");
  const now = Date.now();
  s.addMessage(msg({ id: "a", at: now }), true);
  s.addMessage(msg({ id: "b", at: now + 1000 }), true);
  assert.equal(s.markReadElsewhere(PN, ["a", "fora-do-banco"]), true);
  assert.equal(s.getChat(PN)?.unread, 1);
  assert.equal(s.markReadElsewhere(PN, ["fora-do-banco"]), true);
  assert.equal(s.getChat(PN)?.unread, 0);
});
