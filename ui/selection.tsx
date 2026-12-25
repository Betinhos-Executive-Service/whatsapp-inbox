import { Copy, Forward, X } from "lucide-react";
import { useRef } from "react";
import { Button } from "./ds/index.ts";
import { exitAttrs, useClosing, useLeaveInPlace } from "./exit.tsx";

/** Barra do modo de seleção, no lugar do composer. Esc ou X saem. */
export function SelectionBar(props: {
  count: number;
  canForward: boolean;
  onCopy: () => void;
  onForward: () => void;
  onCancel: () => void;
}) {
  const closing = useClosing();
  // Ao sair a seleção já foi zerada: a barra desce mostrando o que mostrava.
  const held = useRef(props);
  if (!closing) held.current = props;
  const { count, canForward, onCopy, onForward, onCancel } = held.current;
  const bar = useRef<HTMLDivElement>(null);
  useLeaveInPlace(bar, closing);
  return (
    <div ref={bar} className="selection-bar" role="toolbar" aria-label="Mensagens selecionadas" {...exitAttrs(closing)}>
      <Button variant="ghost" size="compact" icon={<X size={18} aria-hidden />} aria-label="Cancelar seleção" title="Cancelar (Esc)" onClick={onCancel} />
      <span className="selection-bar__count" aria-live="polite">
        {count === 0 ? (
          <span className="selection-bar__hint">Toque nas mensagens para selecionar</span>
        ) : (
          <>
            {/* key muda a cada contagem: o número dá um leve pulso ao marcar/desmarcar. */}
            <span key={count} className="selection-bar__num">{count}</span>
            {count === 1 ? "selecionada" : "selecionadas"}
          </>
        )}
      </span>
      <Button variant="secondary" size="compact" icon={<Copy size={16} aria-hidden />} disabled={count === 0} onClick={onCopy}>
        Copiar
      </Button>
      <Button variant="primary" size="compact" icon={<Forward size={16} aria-hidden />} disabled={count === 0 || !canForward} onClick={onForward}>
        Encaminhar
      </Button>
    </div>
  );
}
