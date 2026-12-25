import assert from "node:assert/strict";
import { test } from "node:test";
import { askWidth, parseFrame, sourceCoord, toRgba, uprightSize } from "../ui/call-video-state.ts";

function binary(width: number, height: number, turns: number, extra = 0): ArrayBuffer {
  const chroma = (width >> 1) * (height >> 1);
  const buffer = new ArrayBuffer(16 + width * height + 2 * chroma + extra);
  const view = new DataView(buffer);
  [width, height, turns, 7].forEach((n, i) => view.setUint32(i * 4, n, true));
  const bytes = new Uint8Array(buffer, 16);
  bytes.fill(16, 0, width * height).fill(128, width * height);
  return buffer;
}

test("vídeo: cabeçalho e planos do quadro", () => {
  const f = parseFrame(binary(4, 6, 1))!;
  assert.deepEqual([f.width, f.height, f.turns, f.seq, f.y.length, f.u.length, f.v.length], [4, 6, 1, 7, 24, 6, 6]);
});

test("vídeo: binário que não bate com o cabeçalho é descartado", () => {
  assert.equal(parseFrame(new ArrayBuffer(3)), null);
  assert.equal(parseFrame(binary(4, 4, 0, 1)), null);
  assert.equal(parseFrame(binary(4, 4, 0).slice(0, 30)), null);
  assert.equal(parseFrame(binary(0, 0, 0)), null);
  assert.equal(parseFrame(binary(4, 4, 4)), null);
});

test("vídeo: a rotação troca os lados e gira no sentido horário", () => {
  assert.deepEqual(uprightSize({ width: 640, height: 480, turns: 0 }), { width: 640, height: 480 });
  assert.deepEqual(uprightSize({ width: 640, height: 480, turns: 3 }), { width: 480, height: 640 });
  // Um quarto de volta: o canto de cima à esquerda da imagem em pé vem de baixo à esquerda da recebida.
  assert.deepEqual(sourceCoord(0, 0, 0), [0, 0]);
  assert.deepEqual(sourceCoord(1, 0, 0), [0, 1]);
  assert.deepEqual(sourceCoord(2, 0, 0), [1, 1]);
  assert.deepEqual(sourceCoord(3, 0, 0), [1, 0]);
});

test("vídeo: largura pedida em pixels reais, nunca 0", () => {
  assert.equal(askWidth(356, 1), 356);
  assert.equal(askWidth(356, 1.25), 445);
  assert.equal(askWidth(0, 2), 2);
});

test("vídeo: I420 para RGBA em BT.601 de faixa limitada", () => {
  const f = parseFrame(binary(2, 2, 0))!;
  const out = new Uint8ClampedArray(16);
  toRgba(f, out);
  assert.deepEqual([...out.slice(0, 4)], [0, 0, 0, 255]);
  f.y.fill(235);
  toRgba(f, out);
  assert.deepEqual([...out.slice(0, 4)], [255, 255, 255, 255]);
});
