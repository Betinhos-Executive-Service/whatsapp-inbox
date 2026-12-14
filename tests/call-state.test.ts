import assert from "node:assert/strict";
import { test } from "node:test";
import { applyCallEvent, canStartCall, endReasonText, formatElapsed, type Call } from "../ui/call-state.ts";

const call = (extra: Partial<Call> = {}): Call => ({
  id: "A1", peer: "5521999999999@s.whatsapp.net", chatJid: "5521999999999@s.whatsapp.net", name: "Ana Souza",
  direction: "in", state: "ringing", muted: false, startedAt: null, endReason: null, ...extra,
});

test("formatElapsed conta mm:ss, passa para h:mm:ss e nunca fica negativo", () => {
  assert.equal(formatElapsed(1000, 1000), "00:00");
  assert.equal(formatElapsed(0, 134_000), "02:14");
  assert.equal(formatElapsed(0, 3_725_000), "1:02:05");
  assert.equal(formatElapsed(5000, 1000), "00:00");
  assert.equal(formatElapsed(null, 9000), "00:00");
});

test("endReasonText traduz cada motivo e tem fallback", () => {
  assert.equal(endReasonText("rejected"), "Chamada recusada");
  assert.equal(endReasonText("elsewhere"), "Atendida em outro aparelho");
  assert.equal(endReasonText("missed"), "Não atendeu");
  assert.equal(endReasonText("busy"), "Ocupado");
  assert.equal(endReasonText("failed"), "Falha na conexão");
  assert.equal(endReasonText("remoteHangup"), "Chamada encerrada");
  assert.equal(endReasonText(null), "Chamada encerrada");
});

test("applyCallEvent: a mesma chamada atualiza", () => {
  const next = call({ state: "active", startedAt: 10 });
  assert.equal(applyCallEvent(call(), next), next);
});

test("applyCallEvent: evento de outra chamada não derruba a em andamento (cenário 8)", () => {
  const live = call({ state: "active", startedAt: 10 });
  const second = call({ id: "B2", state: "ended", endReason: "busy" });
  assert.equal(applyCallEvent(live, second), live);
});

test("applyCallEvent: depois de ended, uma chamada nova assume", () => {
  const done = call({ state: "ended", endReason: "hangup" });
  const fresh = call({ id: "C3" });
  assert.equal(applyCallEvent(done, fresh), fresh);
});

test("applyCallEvent: ended sem chamada na tela não abre faixa", () => {
  assert.equal(applyCallEvent(null, call({ state: "ended", endReason: "missed" })), null);
  assert.equal(applyCallEvent(null, call())?.id, "A1");
});

test("canStartCall: grupo, desconectado, sem suporte ou ocupado não ligam", () => {
  const ok = { supported: true, connected: true, jid: "5521999999999@s.whatsapp.net", busy: false };
  assert.equal(canStartCall(ok), true);
  assert.equal(canStartCall({ ...ok, jid: "120363@g.us" }), false);
  assert.equal(canStartCall({ ...ok, connected: false }), false);
  assert.equal(canStartCall({ ...ok, supported: false }), false);
  assert.equal(canStartCall({ ...ok, busy: true }), false);
});
