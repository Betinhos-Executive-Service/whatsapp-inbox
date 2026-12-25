// Conversas trancadas: a pasta "Trancadas" por cima da lista e o diálogo do código. Quais conversas são e se a pasta
// está aberta mora no servidor; aqui a página só guarda as trancadas enquanto a pasta está aberta nela.
import { ArrowLeft, LockKeyhole } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type ApiError, type LockedStatus } from "./api.ts";
import { FormModal } from "./dialogs.tsx";
import { Button, Field, Input } from "./ds/index.ts";
import { exitAttrs, useClosing, useHeld, useReturnFocus } from "./exit.tsx";
import { newPasswordError, waitText } from "./lock-state.ts";
import { useWait } from "./lock.tsx";

/** `children`: as linhas da lista. `onClose` pede para fechar; quem a mostra só a tira quando o servidor confirma. */
export function LockedFolder({ children, chatOpen, onClose }: { children: ReactNode[]; chatOpen: boolean; onClose: () => void }) {
  const closing = useClosing();
  const rows = useHeld(children, closing);
  const panel = useRef<HTMLElement>(null);
  const latest = useRef({ chatOpen, onClose });
  latest.current = { chatOpen, onClose };
  useReturnFocus(panel, closing);
  useEffect(() => {
    requestAnimationFrame(() => panel.current?.querySelector<HTMLElement>("button")?.focus({ preventScroll: true }));
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      // Esc dentro da conversa ou de um menu é deles; com o foco solto, também é da conversa, se há uma aberta.
      const { chatOpen, onClose } = latest.current;
      if (!panel.current?.contains(e.target as Node) && (e.target !== document.body || chatOpen)) return;
      e.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <div className="contacts-slot">
      <aside ref={panel} className="contacts-panel locked-folder" {...exitAttrs(closing)} aria-label="Conversas trancadas">
        <header className="contacts-panel__header">
          <Button variant="ghost" size="compact" icon={<ArrowLeft size={18} aria-hidden />} aria-label="Trancar e voltar para as conversas" title="Trancar e voltar" onClick={onClose} />
          <h2 className="heading-card">Trancadas</h2>
        </header>
        <div className="locked-folder__list">
          {rows.length ? (
            <ul className="chat-list">{rows}</ul>
          ) : (
            <div className="empty">
              <LockKeyhole size={36} aria-hidden />
              <p className="empty__title">Nenhuma conversa trancada</p>
              <p className="hint">Clique com o botão direito em uma conversa da lista e escolha Trancar conversa.</p>
            </div>
          )}
        </div>
      </aside>
    </div>
  );
}

/** Define o código (`define`, com repetição) ou o pede para abrir a pasta. */
export function LockedCodeDialog({ define, retryAfterMs, onDone, onClose }: {
  define: boolean;
  retryAfterMs: number;
  /** Código aceito. Definir não abre a pasta: `code` serve para quem quer abri-la em seguida. */
  onDone: (status: LockedStatus, code: string) => void;
  onClose: () => void;
}) {
  const [code, setCode] = useState("");
  const [repeat, setRepeat] = useState("");
  const [error, setError] = useState<{ field: "password" | "repeat"; text: ReactNode } | null>(null);
  const [busy, setBusy] = useState(false);
  const [left, setLeft] = useWait(retryAfterMs);
  const submit = async () => {
    if (busy || left > 0 || !code) return;
    const problem = define ? newPasswordError(code, repeat, "Os códigos não são iguais.") : null;
    setError(problem);
    if (problem) return;
    setBusy(true);
    try {
      onDone(await (define ? api.defineLockedCode(code) : api.openLocked(code)), code);
    } catch (e) {
      const { message, retryAfterMs: wait = 0 } = e as ApiError;
      // A espera aparece no botão; o leitor de tela a ouve junto com o erro.
      setError({ field: "password", text: <>{message}<span className="sr-only"> {waitText(wait)}</span></> });
      setLeft(wait);
      if (!define) setCode("");
      setBusy(false);
    }
  };
  const input = (label: string, value: string, change: (v: string) => void, field: "password" | "repeat", hint?: string) => (
    <Field label={label} hint={hint} error={error?.field === field ? error.text : undefined}>
      <Input type="password" autoComplete="off" value={value} onChange={(e) => change(e.target.value)} />
    </Field>
  );
  return (
    <FormModal
      title={define ? "Definir código das trancadas" : "Abrir conversas trancadas"}
      icon={<LockKeyhole size={18} aria-hidden />}
      dirty={false}
      busy={busy}
      onClose={onClose}
      footer={
        <>
          <Button variant="secondary" disabled={busy} onClick={onClose}>
            Cancelar
          </Button>
          <Button variant="primary" loading={busy} disabled={left > 0 || !code} onClick={() => void submit()}>
            {waitText(left) ?? (define ? "Definir código" : "Abrir")}
          </Button>
        </>
      }
    >
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        {define && <p className="hint">A conversa trancada sai da lista, da busca, dos avisos, da IA e do Claude Code. Ela só aparece em Trancadas, com este código.</p>}
        {input("Código", code, setCode, "password", define ? "Pelo menos 6 caracteres. Vale para todas as contas." : undefined)}
        {define && input("Repita o código", repeat, setRepeat, "repeat")}
        {define && <p className="hint hint--warning">Não há recuperação: se esquecer, feche o app e apague o arquivo chat-lock.json na pasta do app para definir outro.</p>}
        <button type="submit" hidden />
      </form>
    </FormModal>
  );
}
