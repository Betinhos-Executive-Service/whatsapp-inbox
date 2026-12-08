import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { afterEach, test } from "node:test";
import { DUR, EASE_SPRING, EASE_SPRING_FALLBACK, animate, flipMoves, freshTail, motionOff } from "../ui/motion.ts";

const g = globalThis as Record<string, unknown>;
const fakeDom = (motion: string, osReduced = false) => {
  g.document = { documentElement: { dataset: { motion } } };
  g.matchMedia = () => ({ matches: osReduced });
};
afterEach(() => {
  delete g.document;
  delete g.matchMedia;
});

test("motionOff: desligado pela preferência do app ou do sistema", () => {
  assert.equal(motionOff(), true, "sem documento não anima");
  fakeDom("full");
  assert.equal(motionOff(), false);
  fakeDom("reduced");
  assert.equal(motionOff(), true);
  fakeDom("full", true);
  assert.equal(motionOff(), true);
});

test("animate: não chama element.animate com animações reduzidas", () => {
  let calls = 0;
  const el = { animate: () => (calls++, {} as Animation) };
  fakeDom("reduced");
  assert.equal(animate(el, [{ opacity: 0 }, { opacity: 1 }], { duration: 100 }), null);
  fakeDom("full", true);
  assert.equal(animate(el, [{ opacity: 0 }, { opacity: 1 }], { duration: 100 }), null);
  assert.equal(calls, 0);
  fakeDom("full");
  assert.ok(animate(el, [{ opacity: 0 }, { opacity: 1 }], { duration: 100 }));
  assert.equal(calls, 1);
  assert.equal(animate(null, [], { duration: 100 }), null);
});

test("animate: motor sem linear() usa a curva substituta da mola e não quebra", () => {
  fakeDom("full");
  const seen: unknown[] = [];
  const el = {
    animate: (_k: unknown, o: KeyframeAnimationOptions) => {
      seen.push(o.easing);
      if (o.easing === EASE_SPRING) throw new TypeError("easing inválido");
      return {} as Animation;
    },
  };
  assert.ok(animate(el, [], { duration: 100, easing: EASE_SPRING }));
  assert.deepEqual(seen, [EASE_SPRING, EASE_SPRING_FALLBACK]);
  const broken = { animate: () => { throw new TypeError("x"); } };
  assert.equal(animate(broken, [], { duration: 100, easing: "ease" }), null);
});

test("freshTail: só o que chegou no fim da conversa aberta", () => {
  assert.deepEqual(freshTail(["a", "b"], ["a", "b", "c"]), ["c"]);
  assert.deepEqual(freshTail(["a", "b"], ["a", "b", "c", "d"]), ["c", "d"]);
  assert.deepEqual(freshTail([], ["a", "b"]), [], "abrir a conversa não anima");
  assert.deepEqual(freshTail(["c", "d"], ["a", "b", "c", "d"]), [], "carregar anteriores não anima");
  assert.deepEqual(freshTail(["a", "b"], ["x", "y", "z"]), [], "trocar de conversa não anima");
  assert.deepEqual(freshTail(["a", "tmp"], ["a", "real"]), [], "id provisório virando real não anima de novo");
  assert.deepEqual(freshTail(["a", "b"], ["a", "b"]), []);
  assert.deepEqual(freshTail(["a", "b"], ["b"]), [], "mensagem removida não anima");
  assert.deepEqual(freshTail(["a"], ["a", "1", "2", "3", "4", "5"]), [], "carga grande de uma vez não anima");
  assert.deepEqual(freshTail(["a", "b"], ["a", "c", "b", "d"]), ["d"], "mensagem encaixada no meio (horário corrigido) não anima");
});

test("flipMoves: desliza só o que mudou de lugar e está à vista", () => {
  const tops = (keys: string[]) => new Map(keys.map((k, i) => [k, i * 60]));
  const view = { top: 0, bottom: 300 };
  assert.deepEqual(flipMoves(tops(["a", "b", "c"]), tops(["a", "b", "c"]), view, 60), []);
  assert.deepEqual(flipMoves(tops(["a", "b", "c"]), tops(["c", "a", "b"]), view, 60), [
    { key: "c", dy: 120 },
    { key: "a", dy: -60 },
    { key: "b", dy: -60 },
  ]);
  assert.deepEqual(flipMoves(new Map(), tops(["a"]), view, 60), [], "primeira carga não anima");
});

test("flipMoves: fora da janela não anima, e quem vem de longe entra pela borda", () => {
  const keys = Array.from({ length: 40 }, (_, i) => `k${i}`);
  const tops = (list: string[]) => new Map(list.map((k, i) => [k, i * 60]));
  const view = { top: 0, bottom: 300 };
  const moved = ["k39", ...keys.slice(0, 39)];
  const moves = flipMoves(tops(keys), tops(moved), view, 60);
  assert.deepEqual(moves.map((m) => m.key), ["k39", "k0", "k1", "k2", "k3", "k4"]);
  assert.equal(moves[0]!.dy, 300, "limitado à altura da janela");
  assert.equal(moves[1]!.dy, -60);
  const below = flipMoves(tops(keys), tops([...keys.slice(0, 20), "k30", ...keys.slice(20, 30), ...keys.slice(31)]), view, 60);
  assert.deepEqual(below, [], "troca toda abaixo da janela");
});

test("flipMoves: troca de filtro ou busca (muitas entradas e saídas) não anima", () => {
  const tops = (keys: string[]) => new Map(keys.map((k, i) => [k, i * 60]));
  const view = { top: 0, bottom: 600 };
  assert.deepEqual(flipMoves(tops(["a", "b", "c", "d", "e"]), tops(["e", "x", "y", "z", "w"]), view, 60), []);
  assert.deepEqual(flipMoves(tops(["a", "b", "c"]), tops(["n", "a", "b", "c"]), view, 60).length, 3, "uma conversa nova empurra as outras");
});

const css = readFileSync(new URL("../ui/styles/motion.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

test("motion.css: keyframes só mexem em transform, opacity e clip-path", () => {
  const allowed = new Set(["transform", "opacity", "clip-path"]);
  const bad: string[] = [];
  for (const [, name, body] of css.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*)[^{}]*\}/g)) {
    for (const [, prop] of body!.matchAll(/([\w-]+)\s*:/g)) if (!allowed.has(prop!)) bad.push(`${name}: ${prop}`);
  }
  assert.ok(css.includes("@keyframes"), "o arquivo tem keyframes");
  assert.deepEqual(bad, []);
});

test("motion.css: transições também só em transform, opacity e clip-path", () => {
  const bad: string[] = [];
  for (const [, value] of css.matchAll(/transition\s*:\s*([^;}]+)/g)) {
    for (const part of value!.split(/,(?![^(]*\))/)) {
      const prop = part.trim().split(/\s+/)[0]!;
      if (!["transform", "opacity", "clip-path", "none"].includes(prop)) bad.push(part.trim());
    }
  }
  assert.deepEqual(bad, []);
});

test("durações do script iguais às do CSS", () => {
  const ms = (name: string) => Number(css.match(new RegExp(`--bt-motion-${name}:\\s*(\\d+)ms`))?.[1]);
  assert.deepEqual({ enter: ms("enter"), exit: ms("exit"), move: ms("move"), spring: ms("spring") }, DUR);
  assert.ok(DUR.exit < DUR.enter, "saída mais curta que a entrada");
});
