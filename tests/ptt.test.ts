// Apertar para falar e histórico de ligações: a lógica fora do JSX (ui/ptt.ts, ui/call-history-state.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { callSummary, mergeCalls, type CallHistoryItem } from "../ui/call-history-state.ts";
import type { CallState } from "../ui/call-state.ts";
import { createMuteQueue, isTextField, keyLabel, PTT_OFF, pttKeyDown, pttMuted, pttReducer, type PttEvent, type PttState } from "../ui/ptt.ts";

const sync = (state: CallState, enabled = true, id = "c1"): PttEvent => ({ type: "sync", call: { id, state }, enabled });
const run = (...events: PttEvent[]): PttState => events.reduce(pttReducer, PTT_OFF);
const press: PttEvent = { type: "press" };
const release: PttEvent = { type: "release" };
const key = (code: string, over: Partial<{ repeat: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean }> = {}) =>
  ({ code, repeat: false, ctrlKey: false, altKey: false, metaKey: false, ...over });

test("desligado ou chamada tocando: não mexe no microfone", () => {
  assert.equal(run(sync("active", false), press), PTT_OFF);
  assert.equal(run(sync("ringing"), press), PTT_OFF);
  assert.equal(pttReducer(PTT_OFF, { type: "sync", call: null, enabled: true }), PTT_OFF);
});

test("antes de conectar o microfone já fica fechado e a tecla não abre", () => {
  for (const state of ["calling", "connecting"] as const) {
    const s = run(sync(state), press);
    assert.equal(s.callId, "c1");
    assert.equal(pttMuted(s), true, state);
  }
});

test("conectada: segurar abre, soltar (ou perder o foco) fecha", () => {
  const open = run(sync("connecting"), sync("active"), press);
  assert.equal(pttMuted(open), false);
  assert.equal(pttReducer(open, press), open, "repetição não muda o estado");
  assert.equal(pttMuted(pttReducer(open, release)), true);
});

test("fim da chamada com a tecla pressionada zera; a chamada seguinte começa fechada", () => {
  assert.equal(run(sync("active"), press, sync("ended")), PTT_OFF);
  const next = run(sync("active"), press, sync("active", true, "c2"));
  assert.deepEqual([next.callId, next.pressed], ["c2", false]);
  assert.equal(run(sync("active"), press, sync("active", false)), PTT_OFF, "desligar no meio solta o controle");
});

test("mudo manual trava o microfone mesmo com a tecla", () => {
  const locked = run(sync("active"), { type: "toggleMute" }, press);
  assert.equal(pttMuted(locked), true);
  assert.equal(pttMuted(pttReducer(locked, { type: "toggleMute" })), false, "destravar com a tecla ainda pressionada abre");
});

test("ligar a preferência com o mudo já ligado mantém a trava", () => {
  const s = run({ type: "sync", call: { id: "c1", state: "active", muted: true }, enabled: true }, press);
  assert.equal(pttMuted(s), true);
});

test("tecla: só a escolhida, a que digita só fora de campo, sem atalho, sem repetição", () => {
  assert.equal(pttKeyDown(key("Space"), "Space", false), "press");
  assert.equal(pttKeyDown(key("Space", { repeat: true }), "Space", false), "swallow");
  assert.equal(pttKeyDown(key("Space"), "Space", true), null);
  assert.equal(pttKeyDown(key("KeyV"), "Space", false), null);
  assert.equal(pttKeyDown(key("KeyK", { ctrlKey: true }), "KeyK", false), null);
  assert.equal(pttKeyDown(key("ControlRight", { ctrlKey: true }), "ControlRight", false), "press");
  // Tecla que não digita vale com o cursor na caixa de mensagem; a que digita ou edita, não.
  for (const code of ["F8", "ControlRight", "ShiftLeft", "AltLeft", "CapsLock"]) assert.equal(pttKeyDown(key(code), code, true), "press", code);
  for (const code of ["KeyF", "Digit1", "Enter", "Backspace"]) assert.equal(pttKeyDown(key(code), code, true), null, code);
});

test("campo de texto é o que recebe digitação", () => {
  for (const el of [{ tagName: "TEXTAREA" }, { tagName: "INPUT", type: "text" }, { tagName: "INPUT", type: "search" }, { tagName: "DIV", isContentEditable: true }]) assert.equal(isTextField(el), true);
  for (const el of [null, { tagName: "BUTTON" }, { tagName: "SELECT" }, { tagName: "INPUT", type: "checkbox" }, { tagName: "BODY" }]) assert.equal(isTextField(el), false);
});

test("nome da tecla", () => {
  assert.deepEqual(["Space", "KeyV", "Digit3", "ControlRight", "F8", "Numpad0"].map(keyLabel), ["Espaço", "V", "3", "Ctrl direito", "F8", "Num 0"]);
});

const tick = () => new Promise((r) => setImmediate(r));

test("fila de mudo: um pedido por vez e só o mais novo", async () => {
  const sent: boolean[] = [];
  const pending: (() => void)[] = [];
  const queue = createMuteQueue((_id, muted) => new Promise<void>((done) => (sent.push(muted), pending.push(done))), () => assert.fail("sem erro"));
  queue("c1", false);
  queue("c1", true);
  queue("c1", false);
  queue("c1", true);
  assert.deepEqual(sent, [false], "os seguintes esperam");
  pending.shift()!();
  await tick();
  assert.deepEqual(sent, [false, true]);
});

test("fila de mudo: fechar é tentado de novo; abrir que falha fica fechado", async () => {
  const sent: boolean[] = [];
  const errors: boolean[] = [];
  const queue = createMuteQueue(async (_id, muted) => {
    sent.push(muted);
    throw new Error("caiu");
  }, (muted) => errors.push(muted));
  queue("c1", true);
  for (let i = 0; i < 6; i++) await tick();
  queue("c1", false);
  for (let i = 0; i < 6; i++) await tick();
  assert.deepEqual(sent, [true, true, true, false]);
  assert.deepEqual(errors, [true, false]);
});

const item = (over: Partial<CallHistoryItem>): CallHistoryItem =>
  ({ chatJid: "a@s.whatsapp.net", id: "1", at: 1, name: "Ana", isGroup: false, direction: "in", missed: false, outcome: "connected", video: false, seconds: null, ...over });

test("fechar que falha: a faixa diz que o microfone segue aberto até um pedido dar certo", () => {
  const closeFailed: PttEvent = { type: "sent", muted: true, ok: false };
  const stuck = run(sync("active"), press, release, closeFailed);
  assert.equal(stuck.stuckOpen, true);
  assert.equal(run(sync("active"), closeFailed, { type: "sent", muted: true, ok: true }).stuckOpen, false);
  // Abrir que falha deixa o microfone fechado: nada a avisar.
  assert.equal(run(sync("active"), press, { type: "sent", muted: false, ok: false }).stuckOpen, false);
  // Chamada nova começa sem o aviso; sem chamada, o resultado atrasado não muda nada.
  assert.equal(run(sync("active"), closeFailed, sync("active", true, "c2")).stuckOpen, false);
  assert.equal(pttReducer(PTT_OFF, closeFailed), PTT_OFF);
});

test("linha do histórico: tipo, duração e grupo/registro antigo sem duração", () => {
  assert.equal(callSummary(item({ direction: "out", seconds: 65 })), "Feita · 01:05");
  assert.equal(callSummary(item({ missed: true, outcome: "missed" })), "Perdida");
  assert.equal(callSummary(item({ outcome: "rejected", video: true })), "Recusada · vídeo");
  assert.equal(callSummary(item({ isGroup: true, outcome: null })), "Recebida · em grupo");
});

test("junta a primeira página relida sem repetir nem desordenar", () => {
  const shown = [item({ id: "2", at: 2 }), item({ id: "1", at: 1 })];
  const merged = mergeCalls(shown, [item({ id: "3", at: 3 }), item({ id: "2", at: 2, missed: true })]);
  assert.deepEqual(merged.map((c) => [c.id, c.missed]), [["3", false], ["2", true], ["1", false]]);
});
