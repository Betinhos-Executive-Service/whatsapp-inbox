import assert from "node:assert/strict";
import { test } from "node:test";
import { PAIR_START, formatPairCode, pairReducer, type PairAction } from "../ui/pair-state.ts";

const run = (...actions: PairAction[]) => actions.reduce(pairReducer, PAIR_START);
const open: PairAction = { type: "open" };
const ask: PairAction = { type: "request" };
const code: PairAction = { type: "code", code: "ABCD1234", expiresAt: 1000 };

test("número, pedido e código; o erro do servidor fica no passo em que está", () => {
  assert.deepEqual(run(open, ask, code), { step: "code", busy: false, code: "ABCD1234", expiresAt: 1000, error: null });
  assert.deepEqual(run(open, ask, { type: "fail", error: "Número inválido." }), { ...PAIR_START, step: "phone", error: "Número inválido." });
});

test("código vencido sai da tela; gerar outro e voltar ao QR funcionam", () => {
  const lost = run(open, ask, code, { type: "lost", error: "Este código venceu." });
  assert.deepEqual([lost.step, lost.code, lost.error], ["code", null, "Este código venceu."]);
  const again = pairReducer(lost, ask);
  assert.deepEqual([again.busy, again.error], [true, null]);
  assert.deepEqual(pairReducer(lost, { type: "back" }), PAIR_START);
});

test("código perdido: sem pedido nem código não muda nada; com pedido a caminho, encerra a espera", () => {
  assert.deepEqual(run(open, { type: "lost", error: "x" }), run(open));
  assert.deepEqual(run(open, ask, { type: "lost", error: "x" }), { ...PAIR_START, step: "phone", error: "x" });
});

test("o código aparece em dois blocos de 4", () => {
  assert.equal(formatPairCode("ABCD1234"), "ABCD-1234");
});
