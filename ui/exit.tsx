// Saída animada para o que o pai mostra com `valor && <Coisa />`: o pai continua trocando o estado
// na hora (a ação roda na hora e reabrir funciona), e a Exit segura o último valor pelo tempo da saída
// para a saída ter o que desenhar. Quem está dentro lê `useClosing()` e põe `data-closing`.
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { growFrom, useLinger, type Point } from "./motion.ts";

const ClosingContext = createContext(false);

/** `true` enquanto o componente (ou o pai dele) está fazendo a animação de saída. */
export const useClosing = () => useContext(ClosingContext);

/** Atributos do elemento que sai: o CSS toca a saída e `inert` tira clique, foco e tecla. */
export const exitAttrs = (closing: boolean) => ({ "data-closing": closing || undefined, inert: closing || undefined });

/** O valor de antes da saída: quem sai continua mostrando o que mostrava, com os dados já zerados. */
export function useHeld<T>(value: T, leaving: boolean): T {
  const held = useRef(value);
  if (!leaving) held.current = value;
  return held.current;
}

/** Uma vez verdadeiro, fica: "já trocou de conteúdo", "já filtrou" (daí em diante nada entra em cascata). */
export function useLatch(now: boolean): true | undefined {
  const on = useRef(false);
  if (now) on.current = true;
  return on.current || undefined;
}

/**
 * Para quem sai e dá o lugar na hora a outro (barra de gravação, barra de seleção): guarda onde o
 * elemento estava e, na saída, tira-o do fluxo nesse mesmo lugar, por cima de quem voltou. Assim não há
 * dois ocupando espaço nem salto de altura quando ele some. O `offsetParent` precisa ser posicionado.
 */
export function useLeaveInPlace(el: RefObject<HTMLElement | null>, closing: boolean): void {
  const spot = useRef<Record<"left" | "bottom" | "width" | "height", number> | null>(null);
  useLayoutEffect(() => {
    const node = el.current;
    if (!node) return;
    if (!closing) {
      const parent = node.offsetParent;
      // Distância do fundo, que não muda quando o campo cresce ou encolhe por cima.
      if (parent) spot.current = { left: node.offsetLeft, bottom: parent.clientHeight - node.offsetTop - node.offsetHeight, width: node.offsetWidth, height: node.offsetHeight };
      return;
    }
    if (!spot.current) return;
    const { left, bottom, width, height } = spot.current;
    Object.assign(node.style, { position: "absolute", left: `${left}px`, bottom: `${bottom}px`, width: `${width}px`, height: `${height}px`, margin: "0", zIndex: "1" });
  });
}

/** Devolve o foco a quem abriu, sem roubá-lo de quem já clicou em outro lugar: só age com o foco
 * solto (no `body`, num elemento que saiu da tela) ou ainda dentro do que está fechando. */
export function giveFocusBack(opener: HTMLElement | null, panel: HTMLElement | null, options?: FocusOptions): void {
  const active = document.activeElement;
  if (!active || active === document.body || !active.isConnected || panel?.contains(active)) opener?.focus?.(options);
}

/** Guarda quem tinha o foco ao abrir e devolve assim que a saída começa (o painel fica `inert` na
 * saída; esperar desmontar deixaria o teclado o tempo da saída sem dono). Sem `Exit` em volta, devolve ao desmontar. */
export function useReturnFocus(panel: RefObject<HTMLElement | null>, closing: boolean): void {
  const opener = useRef<HTMLElement | null>(null);
  const done = useRef(false);
  useEffect(() => {
    opener.current = document.activeElement as HTMLElement | null;
    done.current = false;
    return () => {
      if (!done.current) giveFocusBack(opener.current, null);
    };
  }, []);
  useEffect(() => {
    if (!closing || done.current) return;
    done.current = true;
    giveFocusBack(opener.current, panel.current);
  }, [closing, panel]);
}

/** Menus de contexto: devolve o foco a onde ele estava antes de o menu abrir, sem rolar a tela até lá
 * (o menu também fecha por rolagem). Guarda no primeiro desenho: o menu foca o primeiro item logo depois. */
function useMenuReturnFocus(panel: RefObject<HTMLElement | null>, closing: boolean): void {
  const [opener] = useState(() => document.activeElement as HTMLElement | null);
  useEffect(() => {
    if (closing) giveFocusBack(opener, panel.current, { preventScroll: true });
  }, [closing, opener, panel]);
}

/**
 * Movimento comum dos menus de contexto: devolve o foco ao fechar, cresce a partir de `from` e diz se o
 * painel já trocou de conteúdo (submenu, emojis): daí em diante o conteúdo novo entra junto, sem cascata.
 * Chame depois do efeito que posiciona o menu: a origem depende de onde ele ficou.
 */
export function useMenuMotion(panel: RefObject<HTMLElement | null>, closing: boolean, from: Point, swappedNow: boolean): true | undefined {
  useMenuReturnFocus(panel, closing);
  useLayoutEffect(() => growFrom(panel.current, from));
  return useLatch(swappedNow);
}

export function Exit<T>({ value, children }: { value: T | null | undefined | false; children: (value: T) => ReactNode }) {
  const [shown, closing] = useLinger(value);
  // Valor novo (menu aberto em outra mensagem) ou o mesmo que volta no meio da saída (seletor reaberto)
  // começa do zero: foco inicial, Esc e efeitos de abertura rodam de novo.
  const last = useRef<T | null>(null);
  const left = useRef(false);
  const gen = useRef(0);
  if (shown !== null && (shown !== last.current || (left.current && !closing))) gen.current += 1;
  last.current = shown;
  left.current = closing;
  if (shown === null) return null;
  return (
    <ClosingContext.Provider key={gen.current} value={closing}>
      {children(shown)}
    </ClosingContext.Provider>
  );
}
