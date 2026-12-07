import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

// O Clássico é o padrão e não pode mudar: toda regra de um estilo tem de estar presa ao seu
// [data-style='…']. Um seletor solto vazaria para os outros estilos.
const topLevel = (list: string) => {
  const out: string[] = [];
  let depth = 0;
  let cur = "";
  for (const ch of list) {
    if (ch === "(") depth++;
    if (ch === ")") depth--;
    if (ch === "," && depth === 0) {
      out.push(cur);
      cur = "";
    } else cur += ch;
  }
  return [...out, cur].map((s) => s.trim());
};

function loose(css: string, scope: string): string[] {
  const bad: string[] = [];
  let i = 0;
  while (i < css.length) {
    const open = css.indexOf("{", i);
    if (open < 0) break;
    const prelude = css.slice(i, open).trim();
    let depth = 1;
    let end = open + 1;
    for (; depth > 0 && end < css.length; end++) {
      if (css[end] === "{") depth++;
      else if (css[end] === "}") depth--;
    }
    const body = css.slice(open + 1, end - 1);
    if (/^@(media|supports|container)\b/.test(prelude)) bad.push(...loose(body, scope));
    else if (prelude.startsWith("@")) bad.push(prelude);
    else bad.push(...topLevel(prelude).filter((sel) => !(sel.startsWith(`:root${scope}`) || sel.startsWith(`html:root${scope}`))));
    i = end;
  }
  return bad;
}

for (const style of ["minimal", "glass"]) {
  test(`estilo ${style}: nenhuma regra fora de [data-style='${style}']`, () => {
    const css = readFileSync(new URL(`../ui/styles/${style}.css`, import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    assert.deepEqual(loose(css, `[data-style='${style}']`), []);
  });
}
