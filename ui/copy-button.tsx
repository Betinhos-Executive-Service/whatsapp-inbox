import { Check, Copy } from "lucide-react";
import { useState } from "react";
import { Button } from "./ds/index.ts";

/** Copia `text` e confirma por 1,5 s. Com `withText`, o rótulo aparece ao lado do ícone. */
export function CopyButton({ text, label, withText, disabled }: { text: string; label: string; withText?: boolean; disabled?: boolean }) {
  const [result, setResult] = useState<"done" | "failed" | null>(null);
  const done = result === "done";
  const feedback = done ? "Copiado" : result === "failed" ? "Não copiou" : null;
  const name = feedback ?? label;
  return (
    <Button
      variant={withText ? "secondary" : "ghost"}
      size="compact"
      icon={done ? <Check size={16} aria-hidden /> : <Copy size={16} aria-hidden />}
      aria-label={name}
      title={name}
      disabled={disabled}
      onClick={() => {
        const show = (r: "done" | "failed") => {
          setResult(r);
          setTimeout(() => setResult(null), 1500);
        };
        void navigator.clipboard.writeText(text).then(
          () => show("done"),
          () => show("failed"),
        );
      }}
    >
      {withText ? (feedback ?? "Copiar") : undefined}
    </Button>
  );
}
