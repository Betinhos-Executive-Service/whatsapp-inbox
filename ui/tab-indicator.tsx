import { useCallback, useLayoutEffect, useRef, type ReactNode } from "react";
import { animate, clipTo, MOTION, slideFrom, transformedBox, transformNow, type Box } from "./motion.ts";

/**
 * Posição da aba no conteúdo do `tablist`, em px de layout. Não depende do `transform` da própria aba
 * (o `scale` de quando está pressionada) nem do de um ancestral (a gaveta entrando).
 */
function measure(list: HTMLElement, tab: HTMLElement): Box {
  const outer = list.getBoundingClientRect();
  const scale = outer.width / list.offsetWidth || 1;
  const rect = tab.getBoundingClientRect();
  const css = getComputedStyle(tab);
  const width = parseFloat(css.width);
  const height = parseFloat(css.height);
  return {
    x: (rect.left + rect.width / 2 - outer.left) / scale - list.clientLeft + list.scrollLeft - width / 2,
    y: (rect.top + rect.height / 2 - outer.top) / scale - list.clientTop + list.scrollTop - height / 2,
    width,
    height,
  };
}

function putAt(el: HTMLElement, box: Box) {
  Object.assign(el.style, { left: `${box.x}px`, top: `${box.y}px`, width: `${box.width}px`, height: `${box.height}px` });
}

/**
 * O retângulo como o navegador pinta um fundo, com as bordas em pixel inteiro da tela. O `clip-path`
 * suavizaria a posição fracionária e a aba parada ficaria com a borda diferente.
 */
function snap(list: HTMLElement, box: Box): Box {
  const outer = list.getBoundingClientRect();
  const ratio = window.devicePixelRatio || 1;
  const edge = (origin: number, at: number) => Math.round((origin + at) * ratio) / ratio - origin;
  const left = outer.left + list.clientLeft - list.scrollLeft;
  const top = outer.top + list.clientTop - list.scrollTop;
  const x = edge(left, box.x);
  const y = edge(top, box.y);
  return { x, y, width: edge(left, box.x + box.width) - x, height: edge(top, box.y + box.height) - y };
}

/**
 * Destaque único da aba escolhida, que desliza de uma aba para a outra. Vai como último filho de um
 * elemento `role="tablist"`; segue o filho com `aria-selected="true"` (sem nenhum, some). O visual é o
 * de "aba escolhida" de cada estilo (`.tab-indicator` nos CSS), e enquanto ele está posicionado o
 * `tablist` leva `data-indicator`, que tira o fundo da própria aba (motion.css). `active` é a aba
 * escolhida: serve para redesenhar na troca. Só a troca desliza; aparecer e mudar de tamanho, não.
 *
 * `children` (opcional) é uma cópia dos rótulos, um elemento por aba e na mesma ordem, para onde a cor de
 * escolhida contrasta demais com a das outras: a camada tem o fundo e a cor de escolhida e é recortada no
 * retângulo do destaque, então cada letra fica sempre com a cor do fundo em que está. O CSS decide em que
 * estilo ela aparece.
 */
export function TabIndicator({ active, children }: { active: string | null; children?: ReactNode }) {
  const ref = useRef<HTMLSpanElement>(null);
  const labels = useRef<HTMLSpanElement>(null);
  const at = useRef<{ tab: Element; box: Box } | null>(null);
  const anims = useRef<(Animation | null)[]>([]);

  const place = useCallback(() => {
    const el = ref.current;
    const list = el?.parentElement;
    if (!el || !list) return;
    const tab = list.querySelector<HTMLElement>(':scope > [role="tab"][aria-selected="true"]');
    if (!tab || !list.offsetWidth) {
      for (const a of anims.current) a?.cancel();
      at.current = null;
      el.style.display = "none";
      list.removeAttribute("data-indicator");
      return;
    }
    const box = measure(list, tab);
    // Antes do atalho abaixo: uma vizinha pode mudar de lugar sem a escolhida se mexer.
    const layer = labels.current;
    const area = { width: list.clientWidth, height: list.clientHeight };
    if (layer) {
      // Mede todas antes de escrever: intercalado, cada aba forçava um layout.
      const boxes = [...list.querySelectorAll<HTMLElement>(':scope > [role="tab"]')].map((node) => measure(list, node));
      boxes.forEach((tabBox, i) => {
        const copy = layer.children[i] as HTMLElement | undefined;
        if (copy) putAt(copy, tabBox);
      });
      Object.assign(layer.style, { width: `${area.width}px`, height: `${area.height}px` });
      layer.style.clipPath = clipTo(snap(list, box), area, getComputedStyle(el).borderTopLeftRadius);
    }
    const prev = at.current;
    if (prev && prev.tab === tab && !slideFrom(prev.box, box)) return;
    // Trocou no meio de um deslize: parte de onde o destaque está agora, sem salto.
    let from = prev && prev.tab !== tab ? prev.box : null;
    if (from && anims.current[0]?.playState === "running") from = transformedBox(from, transformNow(el));
    for (const a of anims.current) a?.cancel();
    at.current = { tab, box };
    el.style.display = "block";
    putAt(el, box);
    list.setAttribute("data-indicator", "");
    const start = from && slideFrom(from, box);
    if (!from || !start) return;
    // Mesma ficha e mesmo instante: as bordas do recorte andam junto com as do destaque, no quique também.
    const radius = getComputedStyle(el).borderTopLeftRadius;
    anims.current = [
      animate(el, [{ transform: start }, { transform: "none" }], MOTION.fast),
      animate(layer, [{ clipPath: clipTo(snap(list, from), area, radius) }, { clipPath: clipTo(snap(list, box), area, radius) }], MOTION.fast),
    ];
  }, []);

  useLayoutEffect(place, [place, active, children]);
  // Janela, contador que muda de largura, rótulo que some na tela estreita: reposiciona sem animar. Cada
  // aba é observada porque uma vizinha mais larga empurra a escolhida sem mudar o tamanho do conjunto.
  // Trocar de estilo ou densidade muda espaçamentos sem mudar tamanho nenhum: isso se vê no `<html>`.
  useLayoutEffect(() => {
    const list = ref.current?.parentElement;
    if (!list || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(place);
    for (const node of [list, ...list.querySelectorAll(':scope > [role="tab"]')]) observer.observe(node, { box: "border-box" });
    // Arrastar a divisória de um painel grava `style` no `<html>` a cada movimento: tamanho é com o observador acima.
    const root = new MutationObserver((changes) => {
      if (changes.some((c) => c.attributeName !== "style")) place();
    });
    root.observe(document.documentElement, { attributes: true });
    return () => {
      observer.disconnect();
      root.disconnect();
    };
  }, [place]);

  return (
    <>
      <span ref={ref} className="tab-indicator" aria-hidden />
      {children && <span ref={labels} className="tab-indicator__labels" aria-hidden>{children}</span>}
    </>
  );
}
