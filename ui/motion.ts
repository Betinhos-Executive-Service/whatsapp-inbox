// Base de movimento do app. Toda animação feita por script passa por `animate` daqui: o CSS de
// "Reduzir animações" (data-motion e prefers-reduced-motion) zera transições e keyframes, mas
// não alcança `element.animate`. Só `transform`, `opacity` e `clip-path` são animados (ficam no
// compositor e não refazem o layout).
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

// Mesmos valores de `ui/styles/motion.css` (tests/motion.test.ts confere).
export const DUR = { enter: 260, exit: 190, move: 320, spring: 450 } as const;
export const EASE_OUT = "cubic-bezier(0.23, 1, 0.32, 1)";
export const EASE_IN_OUT = "cubic-bezier(0.77, 0, 0.175, 1)";
// Mola com ~9% de passagem, só para detalhes pequenos (contador, reação, botão enviar).
export const EASE_SPRING = "linear(0, 0.33 8%, 0.7 17%, 0.98 27%, 1.09 36%, 1.07 46%, 1.01 60%, 0.995 75%, 1)";
// WebKitGTK antigo (AppImage) não conhece `linear()`: cai nesta curva, que também passa do ponto.
export const EASE_SPRING_FALLBACK = "cubic-bezier(0.34, 1.45, 0.64, 1)";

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
    // Curva que o motor não conhece lança TypeError; a mola tem uma substituta.
    if (options.easing !== EASE_SPRING) return null;
    try {
      return el.animate(keyframes, { ...options, easing: EASE_SPRING_FALLBACK });
    } catch {
      return null;
    }
  }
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

/**
 * Saída animada para quem fecha a si mesmo (modal, painel, menu): `close()` liga `closing`
 * (o componente põe `data-closing` e o CSS toca a saída) e chama `onClose` depois de `ms`.
 * Fechar duas vezes não repete; com animações reduzidas fecha na hora. Usa relógio e não
 * `animationend`, que não dispara se o elemento estiver oculto ou sem animação.
 */
export function useExit(onClose: () => void, ms: number = DUR.exit): [closing: boolean, close: () => void] {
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
    }, ms);
  }, [ms]);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return [closing, close];
}

/**
 * Saída animada para o que o pai mostra com `valor && <Coisa />`: segura o último valor por
 * `ms` depois que ele some, para a saída ter o que desenhar. Devolve `[valor, saindo]`.
 */
export function useLinger<T>(value: T | null | undefined | false, ms: number = DUR.exit): [shown: T | null, closing: boolean] {
  const live = value || null;
  const [held, setHeld] = useState<T | null>(live);
  if (live !== null && held !== live) setHeld(live);
  const off = motionOff();
  useEffect(() => {
    if (live !== null || held === null) return;
    if (off) return setHeld(null);
    const t = window.setTimeout(() => setHeld(null), ms);
    return () => window.clearTimeout(t);
  }, [live, held, ms, off]);
  if (live !== null) return [live, false];
  return off ? [null, false] : [held, held !== null];
}

/** Entrada curta de quem troca de conteúdo no mesmo lugar (aba, selo, botão). */
export const SWAP_IN: Keyframe[] = [{ opacity: 0, transform: "translateY(6px)" }, { opacity: 1, transform: "none" }];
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
    animate(el.current, keyframes, options);
  });
  return el;
}
