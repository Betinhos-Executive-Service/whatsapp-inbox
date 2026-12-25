// Janela flutuante do vídeo (app desktop, `?janela=video`): só o vídeo do contato, o nome, Voltar e Encerrar.
// Quem a abre e fecha é o app (rust/inbox-desktop/src/float.rs); daqui só saem os pedidos de voltar e fechar.
import { PhoneOff, SquareArrowOutUpLeft, VideoOff } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api.ts";
import { Avatar } from "./avatar.tsx";
import { useVideoFeed } from "./call-video.tsx";
import { applyCallEvent, callName, type Call } from "./call-state.ts";
import { desktop } from "./desktop.ts";
import { applyAppearance, applyTheme, storedAppearance, storedTheme } from "./theme.ts";

const back = () => desktop()?.videoBack?.();

export function FloatingVideo() {
  // `undefined`: ainda não perguntou.
  const [call, setCall] = useState<Call | null | undefined>(undefined);
  const [locked, setLocked] = useState(false);
  // Algo foi trancado: sem imagem até o servidor dizer se ainda pode.
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);

  const refresh = useCallback(() => {
    void api.lock().then((s) => setLocked(s.locked), () => undefined);
    void api.calls().then((r) => {
      setCall(r.current);
      setChecking(false);
    }, () => undefined);
  }, []);

  useEffect(() => {
    const events = new EventSource("/api/events");
    const data = (e: Event) => JSON.parse((e as MessageEvent<string>).data);
    events.onopen = refresh;
    events.addEventListener("call", (e) => setCall((current) => applyCallEvent(current ?? null, data(e) as Call) ?? null));
    events.addEventListener("lock", (e) => setLocked((data(e) as { locked: boolean }).locked));
    const recheck = () => {
      setChecking(true);
      refresh();
    };
    events.addEventListener("locked-folder", recheck);
    events.addEventListener("chat-hidden", recheck);
    // Tema e aparência mudados no Inbox valem aqui na hora.
    const restyle = () => {
      applyTheme(storedTheme());
      applyAppearance(storedAppearance());
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && !e.repeat && back();
    window.addEventListener("storage", restyle);
    window.addEventListener("keydown", key);
    return () => {
      events.close();
      window.removeEventListener("storage", restyle);
      window.removeEventListener("keydown", key);
    };
  }, [refresh]);

  // Chamada de conversa trancada com a pasta fechada chega sem `chatJid`.
  const shown = !locked && !!call?.chatJid && !!call.video && call.state !== "ended";
  const { hasFrame, gaveUp } = useVideoFeed("/api/calls/video", canvas, stage, shown && call?.state === "active", refresh, !!call?.peerCameraOff);

  /** Por que não há mais o que mostrar: a janela pede para fechar. */
  const over = locked ? "App bloqueado"
    : call === null || call?.state === "ended" ? "Chamada encerrada"
    : call && !call.chatJid ? "Conversa trancada"
    : call && !call.video ? "Chamada sem vídeo"
    : gaveUp ? "Vídeo indisponível"
    : null;
  useEffect(() => {
    if (over) desktop()?.videoClose?.();
  }, [over]);

  const name = shown && !checking ? callName(call) : "";
  const cameraOff = !over && !!call?.peerCameraOff;
  const status = over ?? (cameraOff ? "Câmera desligada" : hasFrame && !checking ? null : "Conectando vídeo…");

  const hangup = () => {
    if (!call) return;
    setBusy(true);
    setError(null);
    api.hangupCall(call.id)
      .then(setCall, (e) => setError(e instanceof Error ? e.message : "Não consegui encerrar."))
      .finally(() => setBusy(false));
  };

  return (
    // A janela não tem moldura: arrasta por qualquer lugar que não seja botão.
    <main className="call-float" aria-label="Chamada de vídeo" data-tauri-drag-region="deep">
      <div ref={stage} className="call-float__stage">
        <canvas ref={canvas} className="call-video__canvas" role="img" aria-label={`Vídeo de ${name}`} hidden={!!status} />
        <div className="call-video__status" role="status">
          {status && (
            <>
              {shown && !checking && <Avatar jid={call.chatJid} name={name} className="call-float__avatar" />}
              <span className="call-video__label">
                {(cameraOff || !!over) && <VideoOff size={14} aria-hidden />} {status}
              </span>
            </>
          )}
        </div>
      </div>
      <div className="call-float__bar">
        {error ? <span className="call-float__error" role="alert" title={error}>{error}</span> : <span className="call-float__name" title={name}>{name}</span>}
        <button type="button" className="call-float__button" title="Voltar ao Inbox (Esc)" onClick={back}>
          <SquareArrowOutUpLeft size={14} aria-hidden /> Voltar
        </button>
        {!!call && call.state !== "ended" && !locked && (
          <button type="button" className="call-float__button call-float__button--end" disabled={busy} onClick={hangup}>
            <PhoneOff size={14} aria-hidden /> Encerrar
          </button>
        )}
      </div>
    </main>
  );
}
