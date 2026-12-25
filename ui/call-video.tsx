// Painel do vídeo recebido numa chamada 1:1 (experimental): encaixado à direita da conversa, ou por cima
// dela quando ampliado ou em janela estreita. A própria câmera ainda não é enviada.
import { Maximize2, Minimize2, PanelRightClose, VideoOff } from "lucide-react";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { Avatar } from "./avatar.tsx";
import { createPainter } from "./call-video-draw.ts";
import { askWidth, parseFrame, RETRY_MS, STABLE_MS } from "./call-video-state.ts";
import { callName, type Call } from "./call-state.ts";
import { Elapsed, HangupButton, MuteButton, TalkBadge, type CallController } from "./call.tsx";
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
  const videoId = enabled && call?.video && call.state === "active" ? call.id : null;
  const openId = videoId !== collapsedId ? videoId : null;
  const [shownId, closing] = useLinger(openId);
  const expanded = !!shownId && expandedId === shownId;
  const docked = wide && !expanded;
  const covering = !!shownId && !docked && !closing;

  /** Alguém pediu para ver uma conversa ou a lista: o ampliado reduz; em janela estreita o painel vai para a faixa. */
  const reveal = useCallback(() => {
    setExpanded(null);
    if (!fitsDocked()) setCollapsed(videoId);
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

/**
 * Pede um quadro, desenha e pede o próximo no quadro de tela seguinte (janela escondida não pede).
 * Conexão que cai é reaberta com espera crescente, até desistir.
 */
function useVideoFeed(canvas: RefObject<HTMLCanvasElement | null>, stage: RefObject<HTMLElement | null>) {
  const [hasFrame, setHasFrame] = useState(false);
  const [gaveUp, setGaveUp] = useState(false);
  useEffect(() => {
    const painter = createPainter(canvas.current!);
    let socket: WebSocket;
    let retry: ReturnType<typeof setTimeout>;
    let next = 0;
    let attempts = 0;
    let alive = true;
    const connect = () => {
      const url = new URL("/api/calls/video", location.href);
      url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
      socket = new WebSocket(url);
      socket.binaryType = "arraybuffer";
      const since = performance.now();
      let drew = false;
      const ask = () => {
        next = requestAnimationFrame(() => {
          if (socket.readyState === WebSocket.OPEN) socket.send(String(askWidth(stage.current!.clientWidth, devicePixelRatio)));
        });
      };
      socket.onopen = ask;
      socket.onmessage = (e: MessageEvent<ArrayBuffer>) => {
        const frame = parseFrame(e.data);
        if (frame) {
          painter.paint(frame);
          drew = true;
          setHasFrame(true);
        }
        ask();
      };
      socket.onclose = () => {
        cancelAnimationFrame(next);
        if (!alive) return;
        if (drew && performance.now() - since >= STABLE_MS) attempts = 0;
        const wait = RETRY_MS[attempts++];
        if (wait === undefined) setGaveUp(true);
        else retry = setTimeout(connect, wait);
      };
    };
    connect();
    return () => {
      alive = false;
      clearTimeout(retry);
      cancelAnimationFrame(next);
      socket.close();
      painter.dispose();
    };
  }, [canvas, stage]);
  return { hasFrame, gaveUp };
}

export function VideoPanel({ ctl, panel, onOpenChat }: { ctl: CallController; panel: ReturnType<typeof useVideoPanel>; onOpenChat: (jid: string) => void }) {
  const { closing, expanded } = panel;
  // Na saída a chamada já acabou: o painel segue mostrando a que mostrava.
  const call = useHeld(ctl.call, closing);
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const collapse = useRef<HTMLButtonElement>(null);
  const { hasFrame, gaveUp } = useVideoFeed(canvas, stage);
  // Quem abriu o painel (Atender, "Ver vídeo") estava na faixa, que sai junto: o foco fica no painel, não no `body`.
  useEffect(() => {
    if (document.activeElement === document.body) collapse.current?.focus();
  }, []);
  if (!call) return null;

  const name = callName(call);
  const status = call.peerCameraOff ? "Câmera desligada" : gaveUp ? "Vídeo indisponível" : hasFrame ? null : "Conectando vídeo…";
  const ExpandIcon = expanded ? Minimize2 : Maximize2;
  return (
    <section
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
            <span className="call-bar__dot" aria-hidden /> Vídeo · <Elapsed startedAt={call.startedAt} />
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
      </div>
      <footer className="call-video__footer">
        <TalkBadge talk={ctl.talk} />
        {ctl.error && <span className="call-bar__error" role="alert">{ctl.error}</span>}
        <div className="call-video__actions">
          <MuteButton ctl={ctl} round />
          <HangupButton ctl={ctl} round />
        </div>
      </footer>
    </section>
  );
}
