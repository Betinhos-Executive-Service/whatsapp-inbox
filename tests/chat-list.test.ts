import assert from "node:assert/strict";
import { test } from "node:test";
import type { Chat } from "../ui/api.ts";
import { mergeChats, sameChat } from "../ui/chat-list.ts";

const chat = (jid: string, extra: Partial<Chat> = {}): Chat => ({
  jid, name: jid, phone: null, isGroup: false, saved: false, lastAt: 1, lastText: "oi", lastFromMe: false, unread: 0,
  status: "aberta", label: null, labelSource: null, ai: null, aiError: null, note: null, reminderAt: null,
  aiUsage: { calls: 0, tokens: 0, costUsd: 0 }, extraLabels: [], pinnedAt: null, archived: false, mutedUntil: null,
  snoozedUntil: null, autoTranscribe: null, autoTranslate: null, translateLang: null, markedUnread: false, ephemeral: null, pins: [], pendingDraft: null, ...extra,
} as Chat);
const clone = (c: Chat): Chat => JSON.parse(JSON.stringify(c));
const mapOf = (list: Chat[]) => new Map(list.map((c) => [c.jid, c]));

test("sameChat compara campos simples e aninhados", () => {
  assert.equal(sameChat(chat("a"), clone(chat("a"))), true);
  assert.equal(sameChat(chat("a"), chat("a", { unread: 1 })), false);
  assert.equal(sameChat(chat("a"), chat("a", { extraLabels: ["x"] })), false);
  assert.equal(sameChat(chat("a", { pins: [{ id: "1", until: 5, text: null, fromMe: false }] }), clone(chat("a", { pins: [{ id: "1", until: 5, text: null, fromMe: false }] }))), true);
});

test("mergeChats mantém a referência das conversas iguais e troca só as que mudaram", () => {
  const prev = mapOf([chat("a"), chat("b"), chat("c")]);
  const list = [clone(chat("a")), chat("b", { unread: 3 }), clone(chat("c"))];
  const next = mergeChats(prev, list);
  assert.equal(next.get("a"), prev.get("a"));
  assert.equal(next.get("c"), prev.get("c"));
  assert.notEqual(next.get("b"), prev.get("b"));
  assert.equal(next.get("b")?.unread, 3);
});

test("mergeChats remove as que sumiram, inclui as novas e segue a ordem da lista nova", () => {
  const prev = mapOf([chat("a"), chat("b")]);
  const next = mergeChats(prev, [chat("c"), clone(chat("a"))]);
  assert.deepEqual([...next.keys()], ["c", "a"]);
  assert.equal(next.get("a"), prev.get("a"));
});

test("mergeChats sem nenhuma mudança devolve o mesmo mapa", () => {
  const prev = mapOf([chat("a"), chat("b")]);
  assert.equal(mergeChats(prev, [clone(chat("a")), clone(chat("b"))]), prev);
  assert.notEqual(mergeChats(prev, [clone(chat("b")), clone(chat("a"))]), prev);
});

test("mergeChats com lista vazia esvazia e com 3 mil iguais é rápido", () => {
  assert.equal(mergeChats(mapOf([chat("a")]), []).size, 0);
  const many = Array.from({ length: 3000 }, (_, i) => chat(`j${i}`));
  const prev = mapOf(many);
  const t = performance.now();
  assert.equal(mergeChats(prev, many.map(clone)), prev);
  assert.ok(performance.now() - t < 500);
});
