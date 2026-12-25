// Saída animada para o que o pai mostra com `valor && <Coisa />`: o pai continua trocando o estado
// na hora (a ação roda na hora e reabrir funciona), e a Exit segura o último valor pelo tempo da saída
// para a saída ter o que desenhar. Quem está dentro lê `useClosing()` e põe `data-closing`.
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { useLinger } from "./motion.ts";

const ClosingContext = createContext(false);

/** `true` enquanto o componente (ou o pai dele) está fazendo a animação de saída. */
export const useClosing = () => useContext(ClosingContext);

/** Atributos do elemento que sai: o CSS toca a saída e `inert` tira clique, foco e tecla. */
export const exitAttrs = (closing: boolean) => ({ "data-closing": closing || undefined, inert: closing || undefined });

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
export function giveFocusBack(opener: Pick<HTMLElement, "focus"> | null, panel: HTMLElement | null): void {
  const active = document.activeElement;
  if (!active || active === document.body || !active.isConnected || panel?.contains(active)) opener?.focus?.();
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
export function useMenuReturnFocus(panel: RefObject<HTMLElement | null>, closing: boolean): void {
  const [opener] = useState(() => document.activeElement as HTMLElement | null);
  useEffect(() => {
    if (closing) giveFocusBack(opener && { focus: () => opener.focus({ preventScroll: true }) }, panel.current);
  }, [closing, opener, panel]);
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
