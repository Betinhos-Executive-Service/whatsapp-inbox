// Painel da chamada de vídeo 1:1 (experimental): encaixado à direita da conversa, ou por cima dela quando
// ampliado ou em janela estreita. A própria câmera fica numa miniatura no canto da imagem.
import { ChevronDown, Maximize2, Minimize2, PanelRightClose, VideoOff } from "lucide-react";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { Avatar } from "./avatar.tsx";
import { createPainter } from "./call-video-draw.ts";
import { openFeed } from "./call-video-feed.ts";
import { RETRY_MS, STABLE_MS } from "./call-video-state.ts";
import { callName, cameraLive, type Call } from "./call-state.ts";
import { CameraButton, CameraProblem, Elapsed, HangupButton, MuteButton, TalkBadge, useKeepFocus, type CallController } from "./call.tsx";
import { exitAttrs, useHeld } from "./exit.tsx";
import { useLinger } from "./motion.ts";

/** A partir desta largura o painel cabe ao lado da conversa; abaixo, cobre a área dela. */
const DOCK_QUERY = "(min-width: 1100px)";
const watchDock = (changed: () => void) => {
  const media = matchMedia(DOCK_QUERY);
  media.addEventListener("change", changed);
  return () => media.removeEventListener("change", changed);
};
const fitsDocked = () => matchMedia(DOCK_QUERY).matches;

const focusSoon = (selector: string) => requestAnimationFrame(() => document.querySelector<HTMLElement>(selector)?.focus());

/** Onde o painel está: aberto, recolhido na faixa ou ampliado. Vale por chamada. */
export function useVideoPanel(call: Call | null, enabled: boolean) {
  const wide = useSyncExternalStore(watchDock, fitsDocked);
  const [collapsedId, setCollapsed] = useState<string | null>(null);
  const [expandedId, setExpanded] = useState<string | null>(null);
  // Feita ou atendida, antes de conectar, o painel já mostra a própria câmera.
  const videoId = enabled && call?.video && call.state !== "ringing" && call.state !== "ended" ? call.id : null;
  // A chamada voltou a ser de voz: um novo vídeo abre o painel de novo. Sem `chatJid` é a conversa trancada
  // com a pasta fechada, que só esconde o vídeo: o recolhido continua.
  if (collapsedId && call?.id === collapsedId && call.chatJid && !call.video) setCollapsed(null);
  const openId = videoId !== collapsedId ? videoId : null;
  const [shownId, closing] = useLinger(openId);
  const expanded = !!shownId && expandedId === shownId;
  const docked = wide && !expanded;
  const covering = !!shownId && !docked && !closing;

  /** Alguém pediu para ver uma conversa ou a lista: o ampliado reduz; em janela estreita o painel vai para a faixa. */
  const reveal = useCallback(() => {
    setExpanded(null);
    if (!fitsDocked() && videoId) setCollapsed(videoId);
  }, [videoId]);

  return {
    /** Chamada cujo painel está na tela (inclui o tempo da saída). */
    shownId,
    closing,
    /** Por cima da conversa (ampliado ou em janela estreita); na saída ela já reaparece. */
    covering,
    /** Classes de `.app`: coluna própria ou por cima da conversa. */
    layout: docked && shownId ? " app--video-docked" : covering ? " app--video-cover" : "",
    expanded,
    canExpand: wide,
    open: !!openId,
    reveal,
    show:
      videoId && !openId
        ? () => {
            setCollapsed(null);
            setExpanded(null);
          }
        : undefined,
    collapse: () => {
      setCollapsed(videoId);
      focusSoon(".call-pill--video");
    },
    toggleExpanded: () => setExpanded(expanded ? null : shownId),
  };
}

/** Uma das imagens da chamada. Conexão que cai é reaberta com espera crescente, até desistir. `onDrop`: caiu.
 * `stale`: a câmera do outro lado parou; o que já chegou não volta à tela, só um quadro novo. */
export function useVideoFeed(path: string, canvas: RefObject<HTMLCanvasElement | null>, stage: RefObject<HTMLElement | null>, enabled: boolean, onDrop?: () => void, stale = false) {
  const [hasFrame, setHasFrame] = useState(false);
  const [gaveUp, setGaveUp] = useState(false);
  if (stale && hasFrame) setHasFrame(false);
  const staleNow = useRef(stale);
  staleNow.current = stale;
  useEffect(() => {
    if (!enabled) return;
    const painter = createPainter(canvas.current!);
    let close: () => void;
    let retry: ReturnType<typeof setTimeout>;
    let attempts = 0;
    const connect = () => {
      const since = performance.now();
      let drew = false;
      close = openFeed(path, stage.current!, painter.paint, {
        frame: () => {
          drew = true;
          if (!staleNow.current) setHasFrame(true);
        },
        close: () => {
          onDrop?.();
          if (drew && performance.now() - since >= STABLE_MS) attempts = 0;
          const wait = RETRY_MS[attempts++];
          if (wait === undefined) setGaveUp(true);
          else retry = setTimeout(connect, wait);
        },
      });
    };
    connect();
    return () => {
      clearTimeout(retry);
      close();
      painter.dispose();
    };
  }, [path, canvas, stage, enabled, onDrop]);
  return { hasFrame, gaveUp };
}

/** A própria câmera como sai para o outro lado, espelhada como num espelho. */
function OwnVideo({ on }: { on: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  // Só conecta com a câmera aberta; na troca ela volta a `starting` e a conexão continua.
  const [live, setLive] = useState(on);
  if (on && !live) setLive(true);
  const { hasFrame, gaveUp } = useVideoFeed("/api/calls/own-video", canvas, stage, live);
  return (
    <div ref={stage} className="call-video__own">
      <canvas ref={canvas} className="call-video__own-canvas" role="img" aria-label="Sua câmera" hidden={!hasFrame || gaveUp} />
      {(!hasFrame || gaveUp) && <span role="status">{gaveUp ? "Sem imagem" : "Abrindo câmera…"}</span>}
    </div>
  );
}

export function VideoPanel({ ctl, panel, onOpenChat }: { ctl: CallController; panel: ReturnType<typeof useVideoPanel>; onOpenChat: (jid: string) => void }) {
  const { closing, expanded } = panel;
  // Na saída a chamada já acabou: o painel segue mostrando a que mostrava.
  const call = useHeld(ctl.call, closing);
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const collapse = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLElement>(null);
  useKeepFocus(root);
  const active = call?.state === "active";
  const { hasFrame, gaveUp } = useVideoFeed("/api/calls/video", canvas, stage, active, undefined, !!call?.peerCameraOff);
  // Quem abriu o painel (Atender, "Ver vídeo") estava na faixa, que sai junto: o foco fica no painel, não no `body`.
  useEffect(() => {
    if (document.activeElement === document.body) collapse.current?.focus();
  }, []);
  if (!call) return null;

  const name = callName(call);
  const waiting = call.state === "calling" ? "Chamando…" : "Conectando vídeo…";
  const status = call.peerCameraOff ? "Câmera desligada" : gaveUp ? "Vídeo indisponível" : hasFrame ? null : waiting;
  const ExpandIcon = expanded ? Minimize2 : Maximize2;
  return (
    <section
      ref={root}
      className="call-video"
      aria-label="Chamada de vídeo"
      {...exitAttrs(closing)}
      // Esc nunca encerra a chamada: no máximo reduz.
      onKeyDown={(e) => {
        if (e.key !== "Escape" || !expanded) return;
        e.preventDefault();
        panel.toggleExpanded();
      }}
    >
      <header className="call-video__header">
        <div className="call-video__who">
          <button type="button" className="call-video__name" title="Abrir a conversa" onClick={() => onOpenChat(call.chatJid)}>{name}</button>
          <p className="call-video__meta">
            <span className={`call-bar__dot${active ? "" : " call-bar__dot--pulse"}`} aria-hidden /> Vídeo · {active ? <Elapsed startedAt={call.startedAt} /> : call.state === "calling" ? "chamando" : "conectando"}
          </p>
        </div>
        {panel.canExpand && (
          <button type="button" className="call-video__tool" onClick={panel.toggleExpanded}>
            <ExpandIcon size={15} aria-hidden /> {expanded ? "Reduzir" : "Ampliar"}
          </button>
        )}
        <button ref={collapse} type="button" className="call-video__tool" onClick={panel.collapse}>
          <PanelRightClose size={15} aria-hidden /> Recolher
        </button>
      </header>
      <div ref={stage} className="call-video__stage">
        <canvas ref={canvas} className="call-video__canvas" role="img" aria-label={`Vídeo de ${name}`} hidden={!!status} />
        <div className="call-video__status" role="status">
          {status && (
            <>
              <Avatar jid={call.chatJid} name={name} className="call-video__avatar" />
              <span className="call-video__label">
                {call.peerCameraOff && <VideoOff size={14} aria-hidden />} {status}
              </span>
            </>
          )}
        </div>
        {/* Na saída (e com a chamada já encerrada) a própria imagem some na hora. */}
        {!closing && cameraLive(call) && <OwnVideo on={call.camera === "on"} />}
      </div>
      <footer className="call-video__footer">
        <CameraProblem ctl={ctl} />
        {/* Também com a câmera com defeito: é por aqui que se sai dela. */}
        {!closing && (cameraLive(call) || call.camera === "unavailable") && ctl.videoCalls && ctl.cameras.length > 1 && (
          <label className="call-pill call-pill--select call-video__camera">
            <select aria-label="Trocar câmera" value={ctl.cameraId} onChange={(e) => ctl.pickCamera(e.target.value)}>
              {ctl.cameras.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
            </select>
            <ChevronDown size={13} aria-hidden />
          </label>
        )}
        <TalkBadge talk={ctl.talk} />
        {ctl.error && <span className="call-bar__error" role="alert">{ctl.error}</span>}
        <div className="call-video__actions">
          {active && <MuteButton ctl={ctl} round />}
          <CameraButton ctl={ctl} round />
          <HangupButton ctl={ctl} round />
        </div>
      </footer>
    </section>
  );
}
