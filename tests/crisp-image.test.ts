import assert from "node:assert/strict";
import { test } from "node:test";
import { crispAttrs, crispTarget } from "../ui/crisp-image.ts";

test("folha A4 na bolha de 320 px gera a versão reduzida no tamanho em pixels da tela", () => {
  // 2382×3369 mostrada com 226,25 × 320 px (CSS) em tela com escala de 125%.
  assert.equal(crispTarget(2382, 226.25, 1.25), 283);
  assert.equal(crispTarget(2382, 226.25, 1), 227);
});

test("imagem pouco maior que a caixa ou menor que ela fica com o original", () => {
  assert.equal(crispTarget(500, 320, 1), null); // 1,56×: o navegador já reduz bem
  assert.equal(crispTarget(200, 320, 1), null); // menor que a caixa: nunca esticar
  assert.equal(crispTarget(2382, 0, 1), null); // ainda sem layout
  assert.equal(crispTarget(0, 320, 1), null); // ainda sem tamanho natural
});

test("srcset com descritor w mantém o tamanho intrínseco do original", () => {
  assert.deepEqual(crispAttrs("blob:x", 283, 2382), { srcSet: "blob:x 283w", sizes: "2382px" });
});
