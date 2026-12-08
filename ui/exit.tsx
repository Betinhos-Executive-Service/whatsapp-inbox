// Saída animada para o que o pai mostra com `valor && <Coisa />`: o pai continua trocando o estado
// na hora (a ação roda na hora e reabrir funciona), e a Exit segura o último valor por 190 ms
// para a saída ter o que desenhar. Quem está dentro lê `useClosing()` e põe `data-closing`.
import { createContext, useContext, useRef, type ReactNode } from "react";
import { useLinger } from "./motion.ts";

const ClosingContext = createContext(false);

/** `true` enquanto o componente (ou o pai dele) está fazendo a animação de saída. */
export const useClosing = () => useContext(ClosingContext);

/** Atributos do elemento que sai: o CSS toca a saída e `inert` tira clique, foco e tecla. */
export const exitAttrs = (closing: boolean) => ({ "data-closing": closing || undefined, inert: closing || undefined });

export function Exit<T>({ value, children }: { value: T | null | undefined | false; children: (value: T) => ReactNode }) {
  const [shown, closing] = useLinger(value);
  // Valor novo (menu aberto em outra mensagem durante a saída do anterior) começa do zero.
  const last = useRef<T | null>(null);
  const gen = useRef(0);
  if (shown !== null && shown !== last.current) gen.current += 1;
  last.current = shown;
  if (shown === null) return null;
  return (
    <ClosingContext.Provider key={gen.current} value={closing}>
      {children(shown)}
    </ClosingContext.Provider>
  );
}
