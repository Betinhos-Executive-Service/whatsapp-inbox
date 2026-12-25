import { useRef, useState } from "react";
import type { QuickReply } from "./api.ts";
import { exitAttrs, useClosing } from "./exit.tsx";
import { centerOf, growFrom } from "./motion.ts";

export { fillQuickReply, quickQuery } from "./quick-text.ts";

/** Cresce do que está em foco (o botão de raio ou o próprio campo, ao digitar "/"). */
function growFromFocus(menu: HTMLUListElement | null) {
  const active = document.activeElement;
  growFrom(menu, centerOf(active && active !== document.body ? active : menu?.parentElement?.querySelector("textarea")));
}

export function QuickReplyMenu({ items, active, onPick, onHover }: {
  items: QuickReply[];
  active: number;
  onPick: (q: QuickReply) => void;
  onHover: (i: number) => void;
}) {
  const closing = useClosing();
  // Na saída a lista já esvaziou: desenha a última que houve.
  const kept = useRef(items);
  if (items.length) kept.current = items;
  // A cascata é só de quem abriu: depois que o filtro muda a lista, nada mais entra animado.
  const signature = kept.current.map((q) => q.shortcut).join();
  const [first] = useState(signature);
  const settled = useRef(false);
  if (signature !== first) settled.current = true;
  return (
    <ul ref={growFromFocus} className="quick-menu quick-menu--replies" role="listbox" id="quick-menu" aria-label="Respostas rápidas" data-settled={settled.current || undefined} {...exitAttrs(closing)}>
      {kept.current.map((q, i) => (
        <li
          key={q.shortcut}
          id={`quick-${q.shortcut}`}
          role="option"
          aria-selected={i === active}
          className="quick-menu__item"
          // mousedown para não tirar o foco do campo antes de escolher
          onMouseDown={(e) => {
            e.preventDefault();
            onPick(q);
          }}
          onMouseEnter={() => onHover(i)}
        >
          <span className="quick-menu__shortcut">/{q.shortcut}</span>
          <span className="quick-menu__text">{q.text}</span>
        </li>
      ))}
    </ul>
  );
}
