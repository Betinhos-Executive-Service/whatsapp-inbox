// Configurações → Bloqueio do app. Cada ação vale na hora, sem passar pelo "Salvar alterações".
import { Lock } from "lucide-react";
import { useState, type FormEvent } from "react";
import { api, type ApiError } from "./api.ts";
import { Button, Field, Input, SegmentedControl } from "./ds/index.ts";
import { AUTO_LOCK, newPasswordError, waitText, type LockStatus } from "./lock-state.ts";
import { useLock } from "./lock.tsx";

type Notify = (kind: "error" | "success", text: string) => void;
type Mode = "set" | "change" | "remove";

export function LockPanel({ notify }: { notify: Notify }) {
  const lock = useLock();
  const [mode, setMode] = useState<"change" | "remove" | null>(null);
  if (!lock) return null;
  const { status, set } = lock;
  const done = (next: LockStatus, text: string) => {
    set(next);
    setMode(null);
    notify("success", text);
  };
  const run = (action: Promise<LockStatus>) => void action.then(set, (e: Error) => notify("error", e.message));
  return (
    <>
      <section className="surface stack">
        <h3 className="eyebrow">Bloqueio do app</h3>
        <p className="hint">
          Pede uma senha ao abrir o app, em todas as contas. Bloqueado, os avisos do sistema não mostram nome nem texto. As conversas no disco não são cifradas, e o Claude Code
          conectado continua lendo e enviando.
        </p>
        {!status.enabled ? (
          <PasswordForm key="set" mode="set" onDone={done} />
        ) : mode ? (
          <PasswordForm key={mode} mode={mode} onDone={done} onCancel={() => setMode(null)} />
        ) : (
          <div className="cluster">
            <Button variant="action" icon={<Lock size={16} aria-hidden />} title="Ctrl + Shift + L" onClick={() => run(api.lockNow())}>
              Bloquear agora
            </Button>
            <Button variant="secondary" onClick={() => setMode("change")}>
              Trocar senha
            </Button>
            <Button variant="secondary" onClick={() => setMode("remove")}>
              Remover senha
            </Button>
          </div>
        )}
      </section>
      {status.enabled && (
        <section className="surface stack">
          <h3 className="eyebrow">Bloquear sozinho</h3>
          <SegmentedControl
            aria-label="Bloquear depois de quanto tempo parado"
            options={AUTO_LOCK}
            value={String(status.autoLockMinutes)}
            onChange={(v) => run(api.setAutoLock(Number(v)))}
          />
          <p className="hint">Tempo sem usar teclado nem mouse no app. Na bandeja também conta.</p>
        </section>
      )}
    </>
  );
}

const TEXT: Record<Mode, { submit: string; done: string }> = {
  set: { submit: "Ativar bloqueio", done: "Bloqueio ativado. Use Ctrl + Shift + L para bloquear." },
  change: { submit: "Trocar senha", done: "Senha trocada." },
  remove: { submit: "Remover senha", done: "Senha removida. O app não bloqueia mais." },
};

function PasswordForm({ mode, onDone, onCancel }: { mode: Mode; onDone: (s: LockStatus, text: string) => void; onCancel?: () => void }) {
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [repeat, setRepeat] = useState("");
  const [error, setError] = useState<{ field: "current" | "password" | "repeat"; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy) return;
    const problem = mode === "remove" ? null : newPasswordError(password, repeat);
    setError(problem);
    if (problem) return;
    setBusy(true);
    try {
      onDone(await (mode === "remove" ? api.removeLockPassword(current) : api.setLockPassword(password, current)), TEXT[mode].done);
    } catch (err) {
      const { message, retryAfterMs } = err as ApiError;
      const wait = waitText(retryAfterMs ?? 0);
      setError({ field: mode === "set" ? "password" : "current", text: wait ? `${message} ${wait}.` : message });
      setBusy(false);
    }
  };
  const field = (name: "current" | "password" | "repeat", label: string, value: string, change: (v: string) => void, hint?: string) => (
    <Field label={label} hint={hint} error={error?.field === name ? error.text : undefined}>
      <Input type="password" autoComplete="off" value={value} autoFocus={name === "current"} onChange={(e) => change(e.target.value)} />
    </Field>
  );
  return (
    <form className="stack lock-form" onSubmit={submit}>
      {mode !== "set" && field("current", "Senha atual", current, setCurrent)}
      {mode !== "remove" && (
        <>
          {field("password", mode === "set" ? "Senha" : "Senha nova", password, setPassword, "Pelo menos 6 caracteres.")}
          {field("repeat", "Repita a senha", repeat, setRepeat)}
          <p className="hint hint--warning">
            Guarde a senha: não dá para recuperar. Quem esquece só entra saindo de todas as contas, o que apaga as conversas deste computador.
          </p>
        </>
      )}
      <div className="cluster">
        <Button variant={mode === "remove" ? "danger" : "primary"} type="submit" loading={busy} disabled={mode === "remove" ? !current : !password}>
          {TEXT[mode].submit}
        </Button>
        {onCancel && (
          <Button variant="secondary" onClick={onCancel} disabled={busy}>
            Cancelar
          </Button>
        )}
      </div>
    </form>
  );
}
