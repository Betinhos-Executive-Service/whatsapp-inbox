import { useLayoutEffect, useRef, useState, type Ref } from "react";
import { animate, MOTION, motionOff } from "./motion.ts";

/**
 * Contador que troca o número rolando: o antigo sobe e sai, o novo entra por baixo, dentro do recorte do
 * próprio selo (`.rolling-count` em motion.css). `className` é a do selo ("count"). Só a troca rola: na
 * primeira vez que aparece, o número já está no lugar. Não use `key` com o valor: remontar perde a troca.
 */
export function RollingCount({ value, className, label, ref }: { value: number | string; className?: string; label?: string; ref?: Ref<HTMLSpanElement> }) {
  const [now, setNow] = useState(value);
  const [old, setOld] = useState<number | string | null>(null);
  if (now !== value) {
    setNow(value);
    setOld(motionOff() ? null : now);
  }
  const inEl = useRef<HTMLSpanElement>(null);
  const outEl = useRef<HTMLSpanElement>(null);
  const running = useRef<(Animation | null)[]>([]);
  const last = useRef(now);
  useLayoutEffect(() => {
    if (last.current === now) return;
    last.current = now;
    // Os dois andam juntos, na mesma mola: se o antigo saísse antes, o selo ficaria um instante vazio.
    // Mudou de novo no meio da troca: quem sai parte de onde o número estava.
    const from = inEl.current && running.current[0]?.playState === "running" ? getComputedStyle(inEl.current).transform : "none";
    for (const a of running.current) a?.cancel();
    const enter = animate(inEl.current, [{ transform: "translateY(100%)" }, { transform: "none" }], MOTION.detail);
    const leave = animate(outEl.current, [{ transform: from }, { transform: "translateY(-100%)" }], { ...MOTION.detail, fill: "forwards" });
    running.current = [enter, leave];
    if (leave) leave.onfinish = () => setOld(null);
    else setOld(null);
  }, [now]);
  return (
    <span ref={ref} className={`rolling-count${className ? ` ${className}` : ""}`} aria-label={label}>
      <span ref={inEl} className="rolling-count__value">{now}</span>
      {old !== null && <span ref={outEl} className="rolling-count__value rolling-count__value--old" aria-hidden>{old}</span>}
    </span>
  );
}
