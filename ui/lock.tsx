// Bloqueio do app por senha. O estado mora no servidor (vale para todas as contas e sobrevive a recarregar a
// página). Bloqueado, o app não é montado: não há conversa na página, nem por baixo da tela de bloqueio.
import { LockKeyhole } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useState, type FormEvent, type ReactNode } from "react";
import { api, type ApiError } from "./api.ts";
import { desktop } from "./desktop.ts";
import { Button, Field, Input } from "./ds/index.ts";
import { tray } from "./file-drag.ts";
import { drafts } from "./organize.tsx";
import { activity, FORGOT_WORD, LOCK_EVENT, resume, waitText, type LockStatus } from "./lock-state.ts";

type Lock = { status: LockStatus; set: (s: LockStatus) => void };
const LockContext = createContext<Lock | null>(null);
/** null = o servidor não tem o bloqueio (Node/Electron). */
export const useLock = () => useContext(LockContext);

const ACTIVITY_EVENTS = ["pointerdown", "pointermove", "keydown", "wheel"];
const ACTIVITY_EVERY = 5_000;

export function LockGate({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<LockStatus | "loading" | "absent">("loading");
  useEffect(() => {
    let retry: ReturnType<typeof setTimeout>;
    let alive = true;
    // Só o 404 (servidor sem o recurso) abre o app; qualquer outra falha tenta de novo.
    const load = () =>
      api.lock().then(
        (s) => alive && setStatus(s),
        (e: ApiError) => {
          if (!alive) return;
          if (e.status === 404) setStatus("absent");
          else retry = setTimeout(load, 1000);
        },
      );
    void load();
    const onLock = (e: Event) => setStatus((e as CustomEvent<LockStatus>).detail);
    window.addEventListener(LOCK_EVENT, onLock);
    return () => {
      alive = false;
      clearTimeout(retry);
      window.removeEventListener(LOCK_EVENT, onLock);
    };
  }, []);

  const known = typeof status === "object" ? status : null;
  const watching = !!known && !known.locked && known.autoLockMinutes > 0;
  useEffect(() => {
    if (!watching) return;
    let sentAt = -Infinity;
    const note = () => {
      if (performance.now() - sentAt < ACTIVITY_EVERY) return;
      sentAt = performance.now();
      void api.lockActivity().catch(() => undefined);
    };
    activity.note = note;
    for (const name of ACTIVITY_EVENTS) window.addEventListener(name, note, { capture: true, passive: true });
    return () => {
      activity.note = () => {};
      for (const name of ACTIVITY_EVENTS) window.removeEventListener(name, note, { capture: true });
    };
  }, [watching]);

  if (status === "loading") return null;
  if (known?.locked) return <LockScreen status={known} onStatus={setStatus} />;
  return <LockContext.Provider value={known && { status: known, set: setStatus }}>{children}</LockContext.Provider>;
}

/** Tempo que falta para a próxima tentativa; anda sozinho e não olha a hora do computador. */
function useWait(initial: number): [number, (ms: number) => void] {
  const [until, setUntil] = useState(() => performance.now() + initial);
  const [now, setNow] = useState(() => performance.now());
  const left = Math.max(0, until - now);
  useEffect(() => {
    if (left <= 0) return;
    const t = setTimeout(() => setNow(performance.now()), Math.min(left, 250));
    return () => clearTimeout(t);
  }, [left]);
  return [
    left,
    (ms) => {
      const at = performance.now();
      setNow(at);
      setUntil(at + ms);
    },
  ];
}

function LockScreen({ status, onStatus: setStatus }: { status: LockStatus; onStatus: (s: LockStatus) => void }) {
  const [password, setPassword] = useState("");
  const [error, setError] = useState<ReactNode>(null);
  const [busy, setBusy] = useState(false);
  const [forgot, setForgot] = useState(false);
  const [left, setLeft] = useWait(status.retryAfterMs ?? 0);

  // Bloqueado que ficou sem senha: foi "Esqueci a senha", nesta conta ou em outra. Rascunhos e anexos não enviados
  // moram na página: é a parte daqui do `erase_local_data` do servidor.
  const onStatus = useCallback(
    (next: LockStatus) => {
      if (!next.enabled) {
        resume.jid = null;
        drafts.clear();
        tray.clear();
      }
      setStatus(next);
    },
    [setStatus],
  );

  useEffect(() => {
    // Só os eventos do bloqueio: a página bloqueada não recebe mensagem nenhuma.
    const es = new EventSource("/api/events?only=lock");
    es.addEventListener("lock", (e) => onStatus(JSON.parse((e as MessageEvent).data)));
    // Clique num aviso durante o bloqueio: a conversa dele abre depois da senha.
    const off = desktop()?.onOpenChat((jid) => (resume.jid = jid));
    return () => {
      es.close();
      off?.();
    };
  }, [onStatus]);

  const unlock = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || left > 0 || !password) return;
    setBusy(true);
    setError(null);
    try {
      onStatus(await api.unlock(password));
    } catch (err) {
      const { message, retryAfterMs } = err as ApiError;
      // A espera aparece no botão; o leitor de tela a ouve junto com o erro.
      setError(
        <>
          {message}
          <span className="sr-only"> {waitText(retryAfterMs ?? 0)}</span>
        </>,
      );
      setLeft(retryAfterMs ?? 0);
      setPassword("");
      setBusy(false);
    }
  };

  return (
    <main className="lock">
      {forgot ? (
        <ForgotForm onCancel={() => setForgot(false)} onStatus={onStatus} />
      ) : (
        <form className="surface lock__card" onSubmit={unlock}>
          <div className="connect__icon">
            <LockKeyhole size={24} aria-hidden />
          </div>
          <h1 className="heading-detail">WhatsApp Inbox bloqueado</h1>
          <Field label="Senha" error={error}>
            <Input type="password" autoComplete="off" autoFocus value={password} onChange={(e) => setPassword(e.target.value)} />
          </Field>
          <Button variant="primary" type="submit" fullWidth loading={busy} disabled={left > 0 || !password}>
            {waitText(left) ?? "Desbloquear"}
          </Button>
          <Button variant="ghost" onClick={() => setForgot(true)}>
            Esqueci a senha
          </Button>
        </form>
      )}
    </main>
  );
}

function ForgotForm({ onCancel, onStatus }: { onCancel: () => void; onStatus: (s: LockStatus) => void }) {
  const [word, setWord] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const confirmed = word.trim().toUpperCase() === FORGOT_WORD;
  const run = async (e: FormEvent) => {
    e.preventDefault();
    if (!confirmed || busy) return;
    setBusy(true);
    setError(null);
    try {
      onStatus(await api.forgotLock(FORGOT_WORD));
    } catch (err) {
      setError(`A senha continua valendo e parte das contas pode já ter saído. ${(err as Error).message}`);
      setBusy(false);
    }
  };
  return (
    <form className="surface lock__card" onSubmit={run} aria-labelledby="forgot-title">
      <h1 id="forgot-title" className="heading-detail">
        Esqueceu a senha?
      </h1>
      <p>Não dá para recuperar a senha. Para entrar sem ela, o app sai de todas as contas do WhatsApp deste computador.</p>
      <ul className="lock__list">
        <li>As conversas, mídias, notas, lembretes e rascunhos guardados neste computador são apagados. Isso não tem volta.</li>
        <li>Cada conta precisa ser conectada de novo pelo celular, e o WhatsApp devolve só parte do histórico.</li>
        <li>As conversas no celular, as etiquetas e as configurações do app continuam.</li>
      </ul>
      <Field label={`Digite ${FORGOT_WORD} para confirmar`} error={error}>
        <Input autoComplete="off" autoFocus value={word} disabled={busy} onChange={(e) => setWord(e.target.value)} />
      </Field>
      <div className="cluster lock__actions">
        <Button variant="secondary" onClick={onCancel} disabled={busy}>
          Voltar
        </Button>
        <Button variant="danger" type="submit" loading={busy} disabled={!confirmed}>
          Sair das contas e apagar
        </Button>
      </div>
    </form>
  );
}
