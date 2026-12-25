import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { afterEach, test } from "node:test";
import { MOTION, RAPID_SWITCH, STAGGER, TOAST_STACK, animate, clipTo, flipMoves, freshTail, mergeLeaving, motionOff, openingCascade, openingGate, originIn, slideFrom, spring, substitute, toastPoses, transformedBox } from "../ui/motion.ts";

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

const samples = (easing: string) => easing.slice("linear(".length, -1).split(",").map(Number);

test("spring: vai de 0 a 1, só passa do alvo quando há quique e dura até assentar", () => {
  const flat = spring(300);
  const points = samples(flat.easing);
  assert.equal(points[0], 0);
  assert.equal(points.at(-1), 1);
  assert.ok(Math.max(...points) <= 1, "sem quique não passa de 1");
  const bouncy = spring(460, 0.45);
  const peak = Math.max(...samples(bouncy.easing));
  assert.ok(peak > 1.1 && peak < 1.3, `pico ${peak}`);
  assert.equal(samples(bouncy.easing).at(-1), 1);
  for (const { duration } of [flat, bouncy]) assert.ok(Number.isInteger(duration) && duration > 0 && duration < 3000);
  assert.ok(flat.duration > 300 * 0.8 && flat.duration < 300 * 2, `sem quique: ${flat.duration}`);
  assert.ok(bouncy.duration > 460 && bouncy.duration < 460 * 2.5, `com quique: ${bouncy.duration}`);
  assert.equal(spring(600).duration > flat.duration, true, "mais lenta dura mais");
});

test("animate: motor sem linear() usa a curva substituta da mola, no tempo percebido, e não quebra", () => {
  fakeDom("full");
  for (const [ficha, easing, duration] of [
    [MOTION.detail, "cubic-bezier(.34, 1.765, .64, 1)", 460],
    [spring(300), "cubic-bezier(.22,1,.36,1)", 300],
  ] as const) {
    const seen: unknown[] = [];
    const el = {
      animate: (_k: unknown, o: KeyframeAnimationOptions) => {
        seen.push([o.easing, o.duration, o.fill]);
        if (String(o.easing).startsWith("linear(")) throw new TypeError("easing inválido");
        return {} as Animation;
      },
    };
    assert.ok(animate(el, [], { ...ficha, fill: "forwards" }));
    assert.deepEqual(seen, [[ficha.easing, ficha.duration, "forwards"], [easing, duration, "forwards"]]);
    assert.deepEqual(substitute(ficha), { easing, duration });
    assert.ok(duration < ficha.duration, "a substituta não tem a cauda da mola");
  }
  assert.equal(substitute(MOTION.exit), undefined, "saída e esmaecer não são mola");
  const broken = { animate: () => { throw new TypeError("x"); } };
  assert.equal(animate(broken, [], MOTION.fast), null, "nem a substituta: não quebra");
  assert.equal(animate(broken, [], { duration: 100, easing: "ease" }), null);
});

test("mergeLeaving: quem sai fica no lugar, marcado; quem chega junto ganha a vez na cascata", () => {
  const items = (...ids: number[]) => ids.map((id) => ({ id }));
  const view = (list: ReturnType<typeof mergeLeaving<{ id: number }>>) => list.map((e) => `${e.item.id}${e.closing ? "x" : ""}:${e.batch}`);
  const three = mergeLeaving<{ id: number }>([], items(1, 2, 3));
  assert.deepEqual(view(three), ["1:0", "2:1", "3:2"]);
  const without2 = mergeLeaving(three, items(1, 3));
  assert.deepEqual(view(without2), ["1:0", "2x:1", "3:2"]);
  assert.deepEqual(view(mergeLeaving(without2, items(1, 3, 4))), ["1:0", "2x:1", "3:2", "4:0"], "um sozinho não espera");
  assert.deepEqual(view(mergeLeaving(three, items())), ["1x:0", "2x:1", "3x:2"], "esvaziar de uma vez mantém a ordem");
  assert.deepEqual(view(mergeLeaving(three, items(2, 3))), ["1x:0", "2:1", "3:2"]);
  assert.deepEqual(mergeLeaving<{ id: number }>([], items(1, 2, 3, 4, 5, 6)).map((e) => e.batch), [0, 1, 2, 3, 3, 3]);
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

test("openingGate: sequência rápida de conversas não anima, contando as que não animaram", () => {
  const calm = openingGate();
  assert.equal(calm(0), true, "a primeira conversa anima");
  assert.equal(calm(RAPID_SWITCH - 1), false);
  assert.equal(calm(RAPID_SWITCH + 300), false, "conta da abertura anterior, mesmo a que não animou");
  assert.equal(calm(2 * RAPID_SWITCH + 300), true, "parou de trocar: anima de novo");
});

test("openingCascade: os 8 visíveis mais próximos do fim, do mais novo para o mais antigo", () => {
  const rows = (n: number, from = 0) => Array.from({ length: n }, (_, i) => ({ top: from + i * 50, bottom: from + i * 50 + 50 }));
  const view = { top: 0, bottom: 1000 };
  const step = STAGGER.bubble;
  assert.deepEqual(openingCascade([], view), [], "conversa vazia");
  assert.deepEqual(openingCascade(rows(3), view), [{ index: 2, delay: 0 }, { index: 1, delay: step }, { index: 0, delay: 2 * step }]);
  const long = openingCascade(rows(40, -1000), view);
  assert.deepEqual(long.map((x) => x.index), [39, 38, 37, 36, 35, 34, 33, 32]);
  assert.equal(long.at(-1)!.delay, 7 * step);
  assert.deepEqual(openingCascade(rows(4, -125), view).map((x) => x.index), [3, 2], "fora da janela, acima, não entra (a cortada entra)");
  // Aberta nas não lidas: o fim está abaixo da janela; a cascata começa na última linha visível.
  assert.deepEqual(openingCascade(rows(30), { top: 0, bottom: 480 })[0], { index: 9, delay: 0 });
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

test("slideFrom: o primeiro quadro do indicador cai sobre a aba anterior, mesmo no meio de um deslize", () => {
  const a = { x: 4, y: 4, width: 80, height: 32 };
  const b = { x: 200, y: 4, width: 100, height: 32 };
  assert.equal(slideFrom(a, b), "translate(-196px, 0px) scale(0.8, 1)");
  assert.equal(slideFrom(b, a), "translate(196px, 0px) scale(1.25, 1)");
  assert.equal(slideFrom(a, { ...a, x: 4.3 }), null, "já está no lugar");
  // Meio do caminho de a para b: metade do deslocamento e da escala que faltavam.
  const half = transformedBox(b, { a: 0.9, d: 1, e: -98, f: 0 });
  assert.deepEqual(half, { x: 102, y: 4, width: 90, height: 32 });
  const c = { x: 310, y: 44, width: 45, height: 32 };
  assert.equal(slideFrom(half, c), "translate(-208px, -40px) scale(2, 1)", "sai de onde está, não da aba");
});

test("clipTo: recorta, na camada dos rótulos, o retângulo do destaque", () => {
  assert.equal(clipTo({ x: 4, y: 4, width: 80, height: 32 }, { width: 318, height: 40 }, "6px"), "inset(4px 234px 4px 4px round 6px)");
  assert.equal(clipTo({ x: 300, y: 0, width: 40, height: 30 }, { width: 318, height: 30 }, "0px"), "inset(0px -22px 0px 300px round 0px)", "aba além da largura visível (rolagem)");
});

test("originIn: a origem do menu é o gatilho em coordenadas do painel, presa aos limites dele", () => {
  const box = { x: 100, y: 200, width: 220, height: 300 };
  assert.deepEqual(originIn({ x: 100, y: 200 }, box), { x: 0, y: 0 }, "abre no ponto do clique");
  assert.deepEqual(originIn({ x: 150.4, y: 260.6 }, box), { x: 50, y: 61 });
  assert.deepEqual(originIn({ x: 320, y: 500 }, box), { x: 220, y: 300 }, "virou para cima e para a esquerda");
  assert.deepEqual(originIn({ x: 40, y: 540 }, box), { x: 0, y: 300 }, "gatilho fora do painel fica preso à borda");
  assert.deepEqual(originIn({ x: 900, y: 10 }, box), { x: 220, y: 0 });
});

const strip = (text: string) => text.replace(/\/\*[\s\S]*?\*\//g, "");
const read = (path: string) => strip(readFileSync(new URL(`../${path}`, import.meta.url), "utf8"));
const css = read("ui/styles/motion.css");
const sheets = ["ui/app.css", ...readdirSync(new URL("../ui/styles/", import.meta.url)).map((f) => `ui/styles/${f}`)];
const keyframes = (text: string) => [...text.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*)[^{}]*\}/g)];

test("motion.css: keyframes só mexem em transform, opacity, clip-path e filter", () => {
  const allowed = new Set(["transform", "opacity", "clip-path", "filter"]);
  const bad: string[] = [];
  for (const [, name, body] of keyframes(css)) {
    for (const [, prop] of body!.matchAll(/([\w-]+)\s*:/g)) if (!allowed.has(prop!)) bad.push(`${name}: ${prop}`);
  }
  assert.ok(css.includes("@keyframes"), "o arquivo tem keyframes");
  assert.deepEqual(bad, []);
});

test("motion.css: transições também só em transform, opacity, clip-path e filter", () => {
  const bad: string[] = [];
  for (const [, value] of css.matchAll(/transition\s*:\s*([^;}]+)/g)) {
    for (const part of value!.split(/,(?![^(]*\))/)) {
      const prop = part.trim().split(/\s+/)[0]!;
      if (!["transform", "opacity", "clip-path", "filter", "none"].includes(prop)) bad.push(part.trim());
    }
  }
  assert.deepEqual(bad, []);
});

test("keyframes: nenhum corpo repetido (nem nome) entre app.css e os estilos", () => {
  const seen = new Map<string, string>();
  const names = new Set<string>();
  const repeated: string[] = [];
  for (const sheet of [...sheets, "ui/image-editor/image-editor.css"]) {
    for (const [, name, body] of keyframes(read(sheet))) {
      const key = body!.replace(/\s+/g, "").replace(/;}/g, "}");
      if (seen.has(key)) repeated.push(`${name} = ${seen.get(key)}`);
      if (names.has(name!)) repeated.push(`nome ${name}`);
      seen.set(key, name!);
      names.add(name!);
    }
  }
  assert.ok(seen.size > 10);
  assert.deepEqual(repeated, []);
});

test("fichas do script iguais às do CSS", () => {
  const at = css.indexOf("@supports (animation-timing-function: linear(0, 1))");
  const root = css.slice(css.indexOf(":root {"), at);
  const supported = css.slice(at, css.indexOf("[data-closing]"));
  const value = (block: string, name: string) => block.match(new RegExp(`${name}:\\s*([^;]+);`))?.[1];
  for (const [name, ficha] of Object.entries(MOTION)) {
    const other = substitute(ficha);
    if (!other) {
      assert.equal(value(root, `--bt-motion-${name}`), `${ficha.duration}ms`, name);
      assert.equal(value(supported, `--bt-motion-${name}`), undefined, `${name} não muda com linear()`);
      continue;
    }
    // Fora do `@supports` vale a substituta, a mesma que `animate` usa quando o motor recusa a `linear()`.
    assert.equal(value(root, `--bt-motion-${name}`), `${other.duration}ms`, `substituta de ${name}`);
    assert.equal(value(root, `--bt-spring-${name}`), other.easing, `substituta de ${name}`);
    assert.equal(value(supported, `--bt-motion-${name}`), `${ficha.duration}ms`, name);
    assert.equal(value(supported, `--bt-spring-${name}`), ficha.easing, name);
  }
  assert.equal(value(root, "--bt-motion-stagger"), `${STAGGER.item}ms`);
  assert.equal(value(root, "--bt-motion-stagger-bubble"), `${STAGGER.bubble}ms`);
  assert.equal(MOTION.exit.easing, read("ui/design-tokens.css").match(/--bt-ease-out:\s*([^;]+);/)?.[1], "curva de saída do CSS");
  assert.ok(MOTION.exit.duration < MOTION.fast.duration, "saída mais curta que a entrada");
});

test("CSS do app: tempo de animação e transição só por variável", () => {
  // Fora os laços `infinite`, o zero e o `.01ms` de "Reduzir animações", só estes números soltos:
  const exceptions = [
    "message-row-flash 2.2s", // destaque longo da mensagem encontrada: não é entrada nem saída
    "message-flash 2.2s", // idem, no balão
    "spring-fill 700ms", // barra que mede a espera ao arrastar arquivo (SPRING_DELAY de file-drag.ts)
    "contact-saved 1s", // destaque longo da linha recém-salva
    "250ms both", // atraso do "carregando": conversa rápida não pisca o aviso
    "transform 80ms linear", // medidor de volume da gravação: acompanha o áudio
    "animation-delay: 1s", // segundo anel do laço da chamada recebida
    "transition-delay: 120ms", // divisória: só acende com o mouse parado nela
  ];
  const used = new Set<string>();
  const bad: string[] = [];
  for (const sheet of [...sheets, "ui/image-editor/image-editor.css"]) {
    for (const [declaration, , value] of read(sheet).matchAll(/(?<![\w-])(animation|transition)(?:-duration|-delay)?\s*:\s*([^;}]+)/g)) {
      if (/\binfinite\b/.test(value!)) continue;
      const loose = value!.replace(/var\([^()]*\)/g, "").match(/(?<![\w.-])\d*\.?\d+m?s\b/g) ?? [];
      if (loose.every((t) => /^0m?s$|^0?\.01m?s$/.test(t))) continue;
      const known = exceptions.find((e) => declaration.includes(e));
      if (known) used.add(known);
      else bad.push(`${sheet}: ${declaration.trim()}`);
    }
  }
  assert.deepEqual(bad, []);
  assert.deepEqual(exceptions.filter((e) => !used.has(e)), [], "exceção que não existe mais sai da lista");
});

test("scripts da interface: nenhuma duração escrita à mão fora de motion.ts", () => {
  const ui = new URL("../ui/", import.meta.url);
  const files = (readdirSync(ui, { recursive: true }) as string[]).filter((f) => /\.tsx?$/.test(f) && f !== "motion.ts" && !f.startsWith("ds"));
  assert.ok(files.includes("main.tsx"));
  assert.deepEqual(files.filter((f) => /\bduration:\s*\d/.test(readFileSync(new URL(f, ui), "utf8"))), []);
});

test("toastPoses: fechada, cada nível desce, encolhe e apaga; aberta, um abaixo do outro", () => {
  assert.deepEqual(toastPoses([40, 62, 40], false, 8), [
    { y: 0, scale: 1, opacity: 1 },
    { y: TOAST_STACK.peek, scale: 0.94, opacity: 0.82 },
    { y: TOAST_STACK.peek * 2, scale: 0.88, opacity: 0.64 },
  ]);
  assert.equal(toastPoses([40, 40, 40, 40], false, 8)[3]!.opacity, 0, "do 4º em diante some");
  assert.deepEqual(toastPoses([40, 62, 40], true, 8).map((p) => [p.y, p.scale, p.opacity]), [[0, 1, 1], [48, 1, 1], [118, 1, 1]]);
  assert.deepEqual(toastPoses([], true, 8), []);
});
