// Base de movimento do app. Toda animação feita por script passa por `animate` daqui: o CSS de
// "Reduzir animações" (data-motion e prefers-reduced-motion) zera transições e keyframes, mas
// não alcança `element.animate`. Só `transform`, `opacity`, `clip-path` e `filter` são animados
// (não refazem o layout).
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

// Fonte única do movimento (direção "C · Expressiva"). Os mesmos valores estão em
// `ui/styles/motion.css` como variáveis (tests/motion.test.ts confere): mudou aqui, mude lá.
export interface Motion {
  easing: string;
  /** Duração total, em ms. */
  duration: number;
}

const EASE_OUT = "cubic-bezier(0.23, 1, 0.32, 1)";
// Curva `linear()` de cada mola → substituta para motor que não a conhece (WebKitGTK antigo). Uma
// cubic-bezier não tem a cauda da mola, então a substituta dura só o tempo percebido.
const substitutes = new Map<string, Motion>();

/**
 * Mola amortecida amostrada como `linear()`. `ms` é a duração percebida e `bounce` o quique
 * (0 não passa do alvo). A duração devolvida vai até a mola ficar a menos de 0,2% do alvo.
 */
export function spring(ms: number, bounce = 0): Motion {
  const w0 = (2 * Math.PI) / (ms / 1000);
  const z = 1 - bounce;
  const wd = w0 * Math.sqrt(Math.max(0, 1 - z * z));
  const x = (t: number) =>
    z >= 1
      ? 1 - (1 + w0 * t) * Math.exp(-w0 * t)
      : 1 - Math.exp(-z * w0 * t) * (Math.cos(wd * t) + ((z * w0) / wd) * Math.sin(wd * t));
  let total = ms / 1000;
  for (let t = 0; t < 3; t += 0.004) if (Math.abs(1 - x(t)) > 0.002) total = t + 0.004;
  const n = Math.max(14, Math.round(total / 0.02));
  const points = Array.from({ length: n + 1 }, (_, i) => +x((total * i) / n).toFixed(4));
  points[0] = 0;
  points[n] = 1;
  const easing = `linear(${points.join(",")})`;
  substitutes.set(easing, { easing: bounce ? `cubic-bezier(.34, ${+(1 + bounce * 1.7).toFixed(3)}, .64, 1)` : "cubic-bezier(.22,1,.36,1)", duration: ms });
  return { easing, duration: Math.round(total * 1000) };
}

/** O que o motor sem `linear()` usa no lugar da mola (no CSS, as fichas fora do `@supports`). */
export function substitute(motion: Motion): Motion | undefined {
  return substitutes.get(motion.easing);
}

/** Fichas de movimento, prontas para espalhar nas opções de `animate`. */
export const MOTION = {
  /** Menus, seletores e barras pequenas. */
  fast: spring(220, 0.18),
  /** Modais, gavetas e painéis. */
  panel: spring(360, 0.24),
  /** O que se desloca na tela: lista, subida da conversa, imagem. */
  move: spring(420, 0.22),
  /** Balão novo. */
  bubble: spring(440, 0.38),
  /** Detalhe pequeno que quica: reação, contador, enviar, tique. */
  detail: spring(460, 0.45),
  /** Qualquer saída: curta e sem quique. */
  exit: { easing: EASE_OUT, duration: 170 },
  /** Só esmaecer. */
  fade: { easing: EASE_OUT, duration: 170 },
} satisfies Record<string, Motion>;

/** Atraso entre um e outro na cascata, em ms. */
export const STAGGER = { item: 38, bubble: 45 } as const;

export function motionOff(): boolean {
  if (typeof document === "undefined") return true;
  if (document.documentElement.dataset.motion === "reduced") return true;
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

type Target = Pick<Element, "animate"> | null | undefined;

/** `element.animate` que respeita "Reduzir animações". Devolve null quando não anima. */
export function animate(el: Target, keyframes: Keyframe[] | PropertyIndexedKeyframes, options: KeyframeAnimationOptions): Animation | null {
  if (!el || motionOff() || typeof el.animate !== "function") return null;
  try {
    return el.animate(keyframes, options);
  } catch {
    // Curva que o motor não conhece lança TypeError; as molas têm substituta.
    const other = substitutes.get(options.easing ?? "");
    if (!other) return null;
    try {
      return el.animate(keyframes, { ...options, ...other });
    } catch {
      return null;
    }
  }
}

/** Imagem que demora mais que isto para ter tamanho entra sem crescer da miniatura (não espera a rede). */
export const VIEWER_READY_WAIT = 150;

/** Pilha de avisos: quanto cada nível atrás desce, encolhe e apaga; a partir de `visible` some. */
export const TOAST_STACK = { peek: 9, shrink: 0.06, fade: 0.18, visible: 3 } as const;

/** Pose de um aviso: `y` é a distância do lugar do da frente, em px, no sentido em que a pilha cresce
 * (o CSS espelha quando ela fica no rodapé). `heights` vai do aviso da frente (o mais novo) para o mais
 * antigo e só conta com a pilha aberta em lista, onde `gap` separa um do outro. */
export function toastPoses(heights: readonly number[], open: boolean, gap: number): { y: number; scale: number; opacity: number }[] {
  const round = (n: number) => Math.round(n * 100) / 100;
  let top = 0;
  return heights.map((height, level) => {
    if (!open) return { y: level * TOAST_STACK.peek, scale: round(1 - level * TOAST_STACK.shrink), opacity: level < TOAST_STACK.visible ? round(1 - level * TOAST_STACK.fade) : 0 };
    const y = top;
    top += height + gap;
    return { y, scale: 1, opacity: 1 };
  });
}

/**
 * Mensagens que acabaram de chegar no fim da conversa aberta: só essas ganham entrada.
 * Abrir conversa, carregar anteriores, ressincronizar ou trocar o id provisório pelo real
 * devolvem lista vazia. Mais de `max` de uma vez é carga, não conversa: também não anima.
 */
export function freshTail(prev: readonly string[], next: readonly string[], max = 4): string[] {
  if (!prev.length || !next.length) return [];
  const anchor = next.lastIndexOf(prev[prev.length - 1]!);
  if (anchor < 0) return [];
  const known = new Set(prev);
  const fresh = next.slice(anchor + 1).filter((id) => !known.has(id));
  return fresh.length > max ? [] : fresh;
}

/** Abrir outra conversa antes disto, em ms, é passagem (setas do teclado, cliques seguidos): não anima. */
export const RAPID_SWITCH = 600;

/** Trava da abertura: recebe a hora de cada conversa aberta e diz se ela anima. Conta até as que não animaram. */
export function openingGate(): (now: number) => boolean {
  let last = -Infinity;
  return (now) => {
    const calm = now - last >= RAPID_SWITCH;
    last = now;
    return calm;
  };
}

/**
 * Cascata ao abrir a conversa: as 8 linhas visíveis mais próximas do fim, da mais nova para a mais
 * antiga. A última, que se lê primeiro, começa na hora. `rows` vem na ordem da tela.
 */
export function openingCascade(rows: readonly { top: number; bottom: number }[], view: { top: number; bottom: number }): { index: number; delay: number }[] {
  const out: { index: number; delay: number }[] = [];
  for (let index = rows.length - 1; index >= 0 && out.length < 8; index--) {
    const row = rows[index]!;
    if (row.bottom <= view.top) break;
    if (row.top < view.bottom) out.push({ index, delay: out.length * STAGGER.bubble });
  }
  return out;
}

export interface Move {
  key: string;
  /** Quanto a linha estava acima (negativo) ou abaixo (positivo) de onde está agora, em px. */
  dy: number;
}

/**
 * Deslocamentos para a lista deslizar ao reordenar (técnica FLIP): compara o topo de cada
 * linha antes e depois. Só linhas que aparecem na janela antes ou depois, e só quando a lista
 * é a mesma com outra ordem: troca de filtro ou de busca (muitas entradas e saídas) não anima.
 */
export function flipMoves(
  prev: ReadonlyMap<string, number>,
  next: ReadonlyMap<string, number>,
  view: { top: number; bottom: number },
  rowHeight: number,
  maxChurn = 3,
): Move[] {
  if (!prev.size || !next.size) return [];
  let churn = 0;
  for (const key of next.keys()) if (!prev.has(key)) churn++;
  for (const key of prev.keys()) if (!next.has(key)) churn++;
  if (churn > maxChurn) return [];
  const span = view.bottom - view.top;
  const visible = (top: number) => top + rowHeight > view.top && top < view.bottom;
  const moves: Move[] = [];
  for (const [key, top] of next) {
    const before = prev.get(key);
    if (before === undefined || before === top) continue;
    if (!visible(before) && !visible(top)) continue;
    // Linha que vem de longe entra pela borda da janela em vez de atravessar a lista inteira.
    moves.push({ key, dy: Math.max(-span, Math.min(span, before - top)) });
  }
  return moves;
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Onde uma caixa aparece na tela com o `transform` em curso (matriz 2D, origem no canto superior esquerdo). */
export function transformedBox(box: Box, m: { a: number; d: number; e: number; f: number }): Box {
  return { x: box.x + m.e, y: box.y + m.f, width: box.width * m.a, height: box.height * m.d };
}

/**
 * FLIP do indicador de aba: o `transform` (origem 0 0) que faz a caixa `to`, onde ele já está no layout,
 * aparecer sobre `from`. Devolve null quando as duas coincidem.
 */
export function slideFrom(from: Box, to: Box): string | null {
  const dx = from.x - to.x;
  const dy = from.y - to.y;
  const sx = to.width ? from.width / to.width : 1;
  const sy = to.height ? from.height / to.height : 1;
  if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5 && Math.abs(from.width - to.width) < 0.5 && Math.abs(from.height - to.height) < 0.5) return null;
  return `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`;
}

/** `clip-path` que recorta, numa camada do tamanho `area`, o retângulo `box` com os cantos em `radius`. */
export function clipTo(box: Box, area: { width: number; height: number }, radius: string): string {
  return `inset(${box.y}px ${area.width - box.x - box.width}px ${area.height - box.y - box.height}px ${box.x}px round ${radius})`;
}

/**
 * Saída animada para quem fecha a si mesmo (modal, painel, menu): `close()` liga `closing`
 * (o componente põe `data-closing` e o CSS toca a saída) e chama `onClose` quando ela acaba.
 * Fechar duas vezes não repete; com animações reduzidas fecha na hora. Usa relógio e não
 * `animationend`, que não dispara se o elemento estiver oculto ou sem animação.
 */
export function useExit(onClose: () => void): [closing: boolean, close: () => void] {
  const [closing, setClosing] = useState(false);
  const busy = useRef(false);
  const timer = useRef<number | undefined>(undefined);
  const cb = useRef(onClose);
  cb.current = onClose;
  const close = useCallback(() => {
    if (busy.current) return;
    if (motionOff()) return cb.current();
    busy.current = true;
    setClosing(true);
    timer.current = window.setTimeout(() => {
      // Se o dono não desmontar (recusou fechar), o componente volta a aceitar cliques.
      busy.current = false;
      setClosing(false);
      cb.current();
    }, MOTION.exit.duration);
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return [closing, close];
}

/**
 * Saída animada para o que o pai mostra com `valor && <Coisa />`: segura o último valor pelo tempo
 * da saída depois que ele some, para ela ter o que desenhar. Devolve `[valor, saindo]`.
 */
export function useLinger<T>(value: T | null | undefined | false): [shown: T | null, closing: boolean] {
  const live = value || null;
  const [held, setHeld] = useState<T | null>(live);
  if (live !== null && held !== live) setHeld(live);
  // Só consulta com saída em curso: este gancho roda a cada render de cada balão.
  const off = live === null && held !== null && motionOff();
  useEffect(() => {
    if (live !== null || held === null) return;
    if (off) return setHeld(null);
    const t = window.setTimeout(() => setHeld(null), MOTION.exit.duration);
    return () => window.clearTimeout(t);
  }, [live, held, off]);
  if (live !== null) return [live, false];
  return off ? [null, false] : [held, held !== null];
}

export interface Lingering<T> {
  item: T;
  closing: boolean;
  /** Lugar na leva em que chegou (cascata da entrada): 0 para quem chegou sozinho, no máximo 3. */
  batch: number;
}

/** Junta o que estava na tela com a lista nova: quem saiu fica, marcado, no lugar onde estava. */
export function mergeLeaving<T extends { id: number }>(shown: readonly Lingering<T>[], live: readonly T[]): Lingering<T>[] {
  const before = new Map(shown.map((e) => [e.item.id, e]));
  const alive = new Set(live.map((item) => item.id));
  let fresh = 0;
  const out = live.map((item): Lingering<T> => ({ item, closing: false, batch: before.get(item.id)?.batch ?? Math.min(fresh++, 3) }));
  shown.forEach((e, i) => {
    if (alive.has(e.item.id)) return;
    const prev = shown[i - 1];
    const at = prev ? out.findIndex((x) => x.item.id === prev.item.id) + 1 : 0;
    out.splice(at, 0, { ...e, closing: true });
  });
  return out;
}

/** `useLinger` para listas: cada item removido fica na tela o tempo da saída, marcado com `closing`. */
export function useLingerList<T extends { id: number }>(items: readonly T[]): Lingering<T>[] {
  const [state, setState] = useState(() => ({ from: items, list: mergeLeaving<T>([], items) }));
  let list = state.list;
  if (state.from !== items) {
    list = mergeLeaving(state.list, items);
    setState({ from: items, list });
  }
  // Um relógio por item: tirar outro em seguida não estica a saída do primeiro.
  const timers = useRef(new Map<number, number>());
  useEffect(() => {
    for (const { item, closing } of list) {
      if (!closing || timers.current.has(item.id)) continue;
      timers.current.set(item.id, window.setTimeout(() => {
        timers.current.delete(item.id);
        setState((s) => ({ ...s, list: s.list.filter((e) => !(e.closing && e.item.id === item.id)) }));
      }, MOTION.exit.duration));
    }
  });
  useEffect(() => () => {
    timers.current.forEach((t) => window.clearTimeout(t));
    timers.current.clear();
  }, []);
  return motionOff() ? list.filter((e) => !e.closing) : list;
}

/** O `transform` que o elemento tem agora, no meio de uma animação inclusive. */
export const transformNow = (el: Element) => new DOMMatrixReadOnly(getComputedStyle(el).transform);

export interface Point {
  x: number;
  y: number;
}

/** `transform-origin` de um menu: o ponto da tela em coordenadas do painel, preso aos limites dele
 * (painel que vira para cima ou para a esquerda continua crescendo do lado do gatilho). */
export function originIn(point: Point, box: Box): Point {
  const clamp = (v: number, max: number) => Math.round(Math.min(Math.max(v, 0), max));
  return { x: clamp(point.x - box.x, box.width), y: clamp(point.y - box.y, box.height) };
}

export function centerOf(el: Element | null | undefined): Point | null {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
}

/** Faz o menu ou seletor crescer do ponto `from` (tela). Mede pelo layout (`offset*`), não por
 * `getBoundingClientRect`: a entrada já começou e o painel está encolhido. */
export function growFrom(panel: HTMLElement | null, from: Point | null): void {
  if (!panel || !from) return;
  const parent = panel.offsetParent as HTMLElement | null;
  const base = parent?.getBoundingClientRect();
  const origin = originIn(from, {
    x: panel.offsetLeft + (parent && base ? base.x + parent.clientLeft - parent.scrollLeft : 0),
    y: panel.offsetTop + (parent && base ? base.y + parent.clientTop - parent.scrollTop : 0),
    width: panel.offsetWidth,
    height: panel.offsetHeight,
  });
  panel.style.transformOrigin = `${origin.x}px ${origin.y}px`;
}

/** Para o seletor que é irmão do botão que o abre: cresce do centro dele. */
export function growFromButton(panel: HTMLElement | null): void {
  growFrom(panel, centerOf(panel?.parentElement?.querySelector(":scope > button")));
}

/** Entrada curta de quem troca de conteúdo no mesmo lugar (aba, selo, botão). */
export const SWAP_IN: Keyframe[] = [{ opacity: 0, transform: "translateY(6px)" }, { opacity: 1, transform: "none" }];
/** Texto de status que troca no mesmo lugar ("online" → "digitando…"). */
export const STATUS_IN: Keyframe[] = [{ opacity: 0, transform: "translateY(6px)", filter: "blur(4px)" }, { opacity: 1, transform: "none", filter: "blur(0)" }];
/** Ícone do botão do campo que troca: o enviar chega girando; o microfone volta girando ao contrário. */
export const SPIN_IN: Keyframe[] = [{ opacity: 0, transform: "rotate(-90deg) scale(.5)" }, { opacity: 1, transform: "none" }];
export const SPIN_BACK: Keyframe[] = [{ opacity: 0, transform: "rotate(90deg) scale(.5)" }, { opacity: 1, transform: "none" }];
/** Balão novo no fim da conversa: nasce do canto dele. O desfoque dura até ele chegar ao lugar:
 * nos primeiros ~100 ms o balão ainda está saindo de trás do campo e ninguém o veria. */
export const BUBBLE_IN: Keyframe[] = [
  { opacity: 0, transform: "translateY(22px) scale(.7)", filter: "blur(6px)" },
  { opacity: 1, offset: 0.45 },
  { opacity: 1, transform: "none", filter: "blur(0)" },
];
/** Balão da cascata ao abrir a conversa: sem desfoque, porque são vários de uma vez. */
export const OPEN_IN: Keyframe[] = [{ opacity: 0, transform: "translateY(16px) scale(.9)" }, { opacity: 1, transform: "none" }];
/** Tique que se desenha da esquerda para a direita. A folga de 4 px não corta o quique. */
export const TICK_IN: Keyframe[] = [
  { clipPath: "inset(-4px 100% -4px -4px)", transform: "scale(.5)" },
  { clipPath: "inset(-4px -4px -4px -4px)", transform: "none" },
];
/** Quique de detalhe pequeno que acabou de aparecer (reação, estrela, alfinete, botão de enviar). */
export const POP_IN: Keyframe[] = [{ opacity: 0, transform: "scale(.4)" }, { opacity: 1, offset: 0.4 }, { transform: "none" }];

/**
 * Anima o elemento quando `key` muda, nunca na primeira vez que ele aparece: abrir a tela não
 * mexe em nada, só a troca feita com ela aberta. Roda antes da pintura, então o conteúdo novo
 * não pisca inteiro antes de animar.
 */
export function usePulse<E extends Element>(key: unknown, keyframes: Keyframe[], options: KeyframeAnimationOptions): RefObject<E | null> {
  const el = useRef<E>(null);
  const last = useRef(key);
  useLayoutEffect(() => {
    if (last.current === key) return;
    last.current = key;
    if (keyframes.length) animate(el.current, keyframes, options);
  });
  return el;
}
