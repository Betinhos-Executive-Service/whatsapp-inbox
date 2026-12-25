import { Check, ChevronLeft, ChevronRight, Copy, Download, ExternalLink, Eye, FileText, LoaderCircle, Mic, Pause, Pencil, Play, RefreshCw, Reply, Sparkles, Sticker, Trash2, TriangleAlert, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { api, mediaUrl, type AudioSummary, type Message, type OutgoingMedia } from "./api.ts";
import { activity } from "./lock-state.ts";
import { mediaPreview } from "./media-preview.ts";
import { desktop } from "./desktop.ts";
import { canEditImage } from "./image-editor/model.ts";
import { webmToOgg } from "./ogg.ts";
import { computeWaveform } from "./waveform.ts";
import { ChatGallery } from "./gallery.tsx";
import { ImageReady, ZoomableImage, type ZoomableImageHandle } from "./zoomable-image.tsx";
import { useCrispSrcSet } from "./crisp-image.ts";
import { animate, MOTION, motionOff, useExit, useLingerList } from "./motion.ts";
import { exitAttrs, useClosing, useHeld, useLeaveInPlace, useReturnFocus } from "./exit.tsx";
import { messageBody } from "./conversation.tsx";
import { Button, Select } from "./ds/index.ts";

/** "1:05" a partir de segundos. */
export function clock(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const s = Math.floor(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function fileSize(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1).replace(".", ",")} MB`;
}

const SPEEDS = [1, 1.5, 2];
/** Só um áudio toca por vez: o que começa pausa o anterior. */
let playing: HTMLAudioElement | null = null;

export function AudioPlayer({ src, seconds, voice, waveform, onError }: { src: string; seconds: number | null; voice: boolean; waveform?: number[] | null; onError: () => void }) {
  const audio = useRef<HTMLAudioElement>(null);
  const [isPlaying, setPlaying] = useState(false);
  const [loading, setLoading] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(seconds ?? 0);
  const [speed, setSpeed] = useState(1);

  useEffect(() => () => {
    if (playing === audio.current) playing = null;
  }, []);

  const toggle = () => {
    const el = audio.current;
    if (!el) return;
    if (!el.paused) return el.pause();
    if (playing && playing !== el) playing.pause();
    playing = el;
    if (el.readyState < 2) setLoading(true);
    el.playbackRate = speed;
    void el.play().catch(() => setLoading(false));
  };
  /** Intenção de tocar: já pede o arquivo, para o clique não esperar o download. */
  const warm = () => {
    const el = audio.current;
    if (el && el.preload === "none") {
      el.preload = "auto";
      el.load();
    }
  };
  const cycle = () => {
    const next = SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.length];
    setSpeed(next);
    if (audio.current) audio.current.playbackRate = next;
  };
  const total = duration || seconds || 0;
  return (
    <div className={`audio${voice ? " audio--voice" : ""}`}>
      <audio
        ref={audio}
        src={src}
        preload="none"
        onPlay={() => setPlaying(true)}
        onPlaying={() => setLoading(false)}
        onPause={() => setPlaying(false)}
        onEnded={() => {
          setPlaying(false);
          setTime(0);
        }}
        onTimeUpdate={(e) => setTime(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => Number.isFinite(e.currentTarget.duration) && setDuration(e.currentTarget.duration)}
        onError={onError}
      />
      <button
        type="button"
        className="audio__play"
        onPointerEnter={warm}
        onFocus={warm}
        onClick={toggle} aria-label={isPlaying ? "Pausar áudio" : "Tocar áudio"} aria-busy={loading || undefined}>
        {isPlaying ? <Pause size={18} aria-hidden /> : <Play size={18} aria-hidden />}
      </button>
      <div className="audio__track">
        <div className={`audio__bar${voice && waveform?.length ? " audio__bar--wave" : ""}`}>
        {voice && waveform?.length ? (
          <span className="audio__wave" aria-hidden>
            {waveform.map((v, i) => (
              <span key={i} className={`audio__wave-bar${total && i / waveform.length <= time / total && time > 0 ? " audio__wave-bar--played" : ""}`} style={{ height: `${Math.max(12, v)}%` }} />
            ))}
          </span>
        ) : (
          <span className="audio__fill" style={{ width: `${total ? Math.min(100, (time / total) * 100) : 0}%` }} />
        )}
        <input
          type="range"
          className="audio__seek"
          min={0}
          max={total || 1}
          step={0.1}
          value={Math.min(time, total || 1)}
          aria-label="Posição do áudio"
          aria-valuetext={`${clock(time)} de ${clock(total)}`}
          onChange={(e) => {
            const t = Number(e.target.value);
            setTime(t);
            if (audio.current) audio.current.currentTime = t;
          }}
        />
        </div>
        <span className="audio__time">
          {voice && <Mic size={12} aria-hidden />}
          {isPlaying || time > 0 ? clock(time) : total ? clock(total) : "--:--"}
        </span>
      </div>
      <button type="button" className="audio__speed" onClick={cycle} aria-label={`Velocidade ${speed}x`}>
        {String(speed).replace(".", ",")}×
      </button>
    </div>
  );
}

// ---- Copiar e visualizar mídia

/** Erro do IPC chega como "Error invoking remote method 'x': Error: texto". */
const bridgeError = (e: unknown) => ((e as Error)?.message ?? "").replace(/^Error invoking remote method '[^']+': (Error: )?/, "") || "Não foi possível concluir.";

/** Imagem copiável como imagem; o resto só como arquivo, pelo app desktop. */
export const canCopyMedia = (m: Message) => !!m.media && (m.media.type === "image" || m.media.type === "sticker" || !!desktop()?.copyFile);

const COPIED_IMAGE = "Imagem copiada. Cole com Ctrl+V.";

/** Imagem em PNG, o único formato de imagem que a área de transferência aceita. */
async function toPng(src: string): Promise<Blob> {
  const res = await fetch(src).catch(() => null);
  if (!res?.ok) throw new Error("Não foi possível abrir a imagem. Ela pode ter expirado no WhatsApp.");
  const bitmap = await createImageBitmap(await res.blob()).catch(() => {
    throw new Error("Este formato de imagem não pode ser copiado. Use Baixar.");
  });
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  canvas.getContext("2d")!.drawImage(bitmap, 0, 0);
  bitmap.close();
  return canvas.convertToBlob({ type: "image/png" });
}

/** O navegador só aceita a cópia iniciada pelo clique ou Ctrl+C: `write` sai já, com o PNG ainda sendo preparado. */
function copyImageInBrowser(src: string): Promise<string> {
  if (!window.isSecureContext || !navigator.clipboard?.write || typeof ClipboardItem === "undefined")
    return Promise.reject(new Error("Aqui o navegador só copia imagem em HTTPS ou no app desktop. Use Baixar."));
  const png = toPng(src);
  return navigator.clipboard.write([new ClipboardItem({ "image/png": png })]).then(
    () => COPIED_IMAGE,
    async (e: unknown) => {
      await png; // se a imagem falhou, esse é o motivo a mostrar
      if ((e as DOMException)?.name === "NotAllowedError") throw new Error("O navegador bloqueou a cópia. Clique na janela do app e tente de novo.");
      throw new Error("Não foi possível copiar a imagem.");
    },
  );
}

/** Copia a mídia e devolve a confirmação a mostrar. No app desktop a imagem vai pela área de transferência do sistema. */
export async function copyMedia(m: Message): Promise<string> {
  const media = m.media;
  if (!media) throw new Error("Esta mensagem não tem mídia.");
  const bridge = desktop();
  if (media.type === "image" || media.type === "sticker") {
    if (bridge?.copyImage) {
      const ok = await bridge.copyImage(m.chatJid, m.id).catch((e: unknown) => {
        throw new Error(bridgeError(e));
      });
      if (ok) return COPIED_IMAGE;
    }
    return copyImageInBrowser(mediaUrl(m));
  }
  if (!bridge?.copyFile) throw new Error("Copiar arquivo só funciona no app desktop. Use Baixar.");
  await bridge.copyFile(m.chatJid, m.id).catch((e: unknown) => {
    throw new Error(bridgeError(e));
  });
  return "Arquivo copiado. Cole com Ctrl+V onde quiser.";
}

/** Dá para copiar vários arquivos de uma vez (só no app desktop). */
export const canCopyFiles = () => !!desktop()?.copyFiles;

/** Copia as mídias como arquivos, todas juntas; `text` vai junto para quem cola num campo de texto. */
export async function copyMediaFiles(messages: Message[], text = ""): Promise<string> {
  const bridge = desktop();
  const items = messages.filter((m) => m.media && !m.deleted).map((m) => ({ chatJid: m.chatJid, id: m.id }));
  if (!bridge?.copyFiles) throw new Error("Copiar arquivo só funciona no app desktop. Use Baixar.");
  if (!items.length) throw new Error("Nenhum arquivo para copiar.");
  await bridge.copyFiles(items, text).catch((e: unknown) => {
    throw new Error(bridgeError(e));
  });
  return items.length === 1 ? "Arquivo copiado. Cole com Ctrl+V onde quiser." : `${items.length} arquivos copiados. Cole com Ctrl+V onde quiser.`;
}

/** Menu ou visualizador aberto numa mídia: adianta o download e a cópia de arquivo. */
export const warmCopy = (m: Message) => {
  if (m.media && !m.deleted) desktop()?.warmCopy?.(m.chatJid, m.id);
};

/** Pede a uma bolha de mídia que abra a própria visualização (menu de contexto). */
export const viewMedia = (m: Message) => window.dispatchEvent(new CustomEvent("inbox:view-media", { detail: { chatJid: m.chatJid, id: m.id } }));

function useViewRequest(m: Message, open: () => void) {
  useEffect(() => {
    const onView = (e: Event) => {
      const d = (e as CustomEvent<{ chatJid: string; id: string }>).detail;
      if (d.chatJid === m.chatJid && d.id === m.id) open();
    };
    window.addEventListener("inbox:view-media", onView);
    return () => window.removeEventListener("inbox:view-media", onView);
  }, [m.chatJid, m.id, open]);
}

type PreviewKind = "pdf" | "image" | "video" | "audio" | "text";
const KIND_BY_EXT: Record<string, PreviewKind> = { pdf: "pdf", png: "image", jpg: "image", jpeg: "image", gif: "image", webp: "image", txt: "text", csv: "text" };

/** O que abre dentro do app. SVG e HTML ficam de fora: rodariam script na origem do app. */
export function previewKind(media: NonNullable<Message["media"]>): PreviewKind | null {
  const mime = media.mimetype.toLowerCase().split(";")[0].trim();
  if (mime === "application/pdf") return "pdf";
  if (/^image\/(png|jpe?g|gif|webp|bmp)$/.test(mime)) return "image";
  if (/^video\/(mp4|webm)$/.test(mime)) return "video";
  if (/^audio\//.test(mime)) return "audio";
  if (/^text\/(plain|csv)$/.test(mime) || mime === "application/json") return "text";
  if (!mime || mime === "application/octet-stream") return KIND_BY_EXT[(media.fileName?.split(".").pop() ?? "").toLowerCase()] ?? null;
  return null;
}

/** Texto acima disso não abre na visualização (fica pesado); abre no app padrão. */
const TEXT_LIMIT = 1024 * 1024;

function TextPreview({ src }: { src: string }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    let alive = true;
    fetch(src)
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
      .then((t) => alive && setText(t))
      .catch(() => alive && setError(true));
    return () => {
      alive = false;
    };
  }, [src]);
  if (error) return <p className="viewer__empty">Não foi possível abrir o texto.</p>;
  if (text === null)
    return (
      <p className="viewer__empty" role="status">
        <LoaderCircle size={16} className="spin" aria-hidden /> Abrindo…
      </p>
    );
  return <pre className="viewer__text">{text}</pre>;
}

type CopyStatus = { id: string; kind: "busy" | "done" | "error"; text: string };

/** Cópia com aviso visível no visualizador (o modal cobre os toasts). O aviso é da mídia em que foi pedido. */
function useCopyMedia(m: Message) {
  const [status, setStatus] = useState<CopyStatus | null>(null);
  const timer = useRef(0);
  const request = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const shown = status?.id === m.id ? status : null;
  const run = () => {
    if (shown?.kind === "busy") return;
    window.clearTimeout(timer.current);
    const id = m.id;
    const mine = ++request.current;
    // Resposta de um pedido anterior (outra mídia, já trocada) não pode apagar o aviso do atual.
    const settle = (next: CopyStatus, ms: number) => {
      if (mine !== request.current) return;
      setStatus(next);
      timer.current = window.setTimeout(() => setStatus(null), ms);
    };
    setStatus({ id, kind: "busy", text: "Copiando…" });
    copyMedia(m).then(
      (text) => settle({ id, kind: "done", text }, 2500),
      (e: unknown) => settle({ id, kind: "error", text: (e as Error).message }, 6000),
    );
  };
  return { status: shown, run };
}

export const when = (at: number) => new Date(at).toLocaleString("pt-BR", { timeZone: "America/Sao_Paulo", day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });

/** Quem mandou: "Você", o autor no grupo ou o nome da conversa. */
export const senderLabel = (m: Message, chatName?: string) => (m.fromMe ? "Você" : (messageBody(m, m.chatJid.endsWith("@g.us")).author ?? chatName ?? "Recebido"));

const isTyping = (t: EventTarget | null) => t instanceof HTMLElement && !!t.closest("input, textarea, select, video, audio, [contenteditable]");

/** Clique no fundo do palco (fora da imagem/documento) fecha o visualizador. */
const closeOnBackdrop = (onClose: () => void) => (e: React.MouseEvent<HTMLDivElement>) => {
  const t = e.target as HTMLElement;
  if (t === e.currentTarget || t.classList.contains("zoomable") || t.classList.contains("viewer-shell__center")) onClose();
};

/** Imagem que demora mais que isto para ter tamanho entra sem crescer da miniatura (não espera a rede). */
const READY_WAIT = 150;
const REST = "translate(0px, 0px) scale(1)";

/** Parte de `el` que aparece na janela, recortada pelos pais que rolam ou escondem o excesso. */
function visibleShare(el: HTMLElement): number {
  const r = el.getBoundingClientRect();
  if (r.width < 2 || r.height < 2) return 0;
  if (typeof el.checkVisibility === "function" && !el.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return 0;
  let top = Math.max(r.top, 0), bottom = Math.min(r.bottom, innerHeight), left = Math.max(r.left, 0), right = Math.min(r.right, innerWidth);
  for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
    if (getComputedStyle(p).overflow === "visible") continue;
    const b = p.getBoundingClientRect();
    top = Math.max(top, b.top);
    bottom = Math.min(bottom, b.bottom);
    left = Math.max(left, b.left);
    right = Math.min(right, b.right);
  }
  return bottom > top && right > left ? ((bottom - top) * (right - left)) / (r.width * r.height) : 0;
}

/**
 * Miniatura à vista da mídia `id`, fora do visualizador: a de quem abriu, se ainda mostra essa mídia,
 * senão a que estiver na tela (a conversa pode ter rolado; a galeria pode ter trocado de foto).
 * Sem id (foto de perfil), só a imagem de quem abriu.
 */
function findThumb(panel: HTMLElement, id: string | null, opener: Element | null): HTMLElement | null {
  const list: HTMLElement[] = [];
  const own = opener?.isConnected ? (opener instanceof HTMLImageElement ? opener : opener.querySelector("img")) : null;
  if (own && (id === null || own.dataset.mediaId === id)) list.push(own);
  if (id) list.push(...[...document.querySelectorAll<HTMLElement>(`img[data-media-id="${CSS.escape(id)}"]`)].reverse());
  return list.find((el) => !panel.contains(el) && visibleShare(el) >= 0.5) ?? null;
}

const radiusOf = (el: Element, w: number, h: number) => {
  const v = getComputedStyle(el).borderTopLeftRadius;
  return v.endsWith("%") ? (parseFloat(v) / 100) * Math.min(w, h) : parseFloat(v) || 0;
};

type Box = { left: number; top: number; right: number; bottom: number; width: number; height: number };
const rect = (left: number, top: number, width: number, height: number): Box => ({ left, top, width, height, right: left + width, bottom: top + height });

/**
 * Palco e imagem medidos pelo layout, sem o transform que a animação estiver aplicando no palco: dá para
 * refazer as poses no meio do voo (a tira de miniaturas da galeria chega depois e encolhe o palco).
 * Sem zoom, o `ZoomableImage` centraliza a imagem no palco.
 */
function measure(box: HTMLElement, img: HTMLElement): { S: Box; I: Box } {
  const P = (box.offsetParent ?? box.parentElement!).getBoundingClientRect();
  const S = rect(P.left + box.offsetLeft, P.top + box.offsetTop, box.offsetWidth, box.offsetHeight);
  const w = img.offsetWidth, h = img.offsetHeight;
  return { S, I: rect(S.left + (S.width - w) / 2, S.top + (S.height - h) / 2, w, h) };
}

/** Imagem parada no visualizador, recortada no próprio contorno (o palco também tem os botões de zoom). */
function restPose(box: HTMLElement, img: HTMLElement): Keyframe {
  const { S, I } = measure(box, img);
  const r = radiusOf(img, I.width, I.height);
  return { transform: REST, clipPath: `inset(${I.top - S.top}px ${S.right - I.right}px ${S.bottom - I.bottom}px ${I.left - S.left}px round ${r}px)` };
}

/**
 * Palco (`box`, transform-origin 0 0) posto de modo que a imagem cubra exatamente a miniatura, como
 * `object-fit: cover`: escala uniforme (nada distorce) e `clip-path` corta o que a miniatura não mostra.
 */
function thumbPose(box: HTMLElement, img: HTMLElement, thumb: HTMLElement): Keyframe {
  const { S, I } = measure(box, img), T = thumb.getBoundingClientRect();
  const s = Math.max(T.width / I.width, T.height / I.height);
  const vw = T.width / s, vh = T.height / s;
  const left = I.left - S.left + (I.width - vw) / 2, top = I.top - S.top + (I.height - vh) / 2;
  const r = radiusOf(thumb, T.width, T.height) / s;
  return {
    transform: `translate(${T.left - S.left - s * left}px, ${T.top - S.top - s * top}px) scale(${s})`,
    clipPath: `inset(${top}px ${S.width - left - vw}px ${S.height - top - vh}px ${left}px round ${r}px)`,
  };
}

/** Plano B (sem miniatura à vista, vídeo, imagem que demorou, zoom aplicado): encolhe um pouco pelo centro. */
const shrunk = (box: HTMLElement, k = 0.96) => `translate(${(box.offsetWidth * (1 - k)) / 2}px, ${(box.offsetHeight * (1 - k)) / 2}px) scale(${k})`;

/**
 * Abrir e fechar do visualizador: a imagem cresce da miniatura enquanto o fundo escurece (CSS) e, ao
 * fechar, volta para a miniatura da mídia aberta agora. Anima o palco `.zoomable` (o `ZoomableImage`
 * cuida do transform da própria imagem), só com transform, opacity e clip-path, sem deixar nada preso:
 * a entrada termina sem `fill` e a saída segura o último quadro até o visualizador desmontar.
 * Com `enabled` falso, `close` é o `onClose` puro.
 */
function useViewerMotion(panel: React.RefObject<HTMLElement | null>, id: string | null, image: boolean, onClose: () => void, enabled: boolean) {
  const [closing, exit] = useExit(onClose);
  const opener = useRef<Element | null | undefined>(undefined);
  if (opener.current === undefined) opener.current = typeof document === "undefined" ? null : document.activeElement;
  const st = useRef({ t0: 0, shown: false, leaving: false, anim: null as Animation | null, img: null as HTMLImageElement | null });
  const idRef = useRef(id);
  idRef.current = id;
  const box = () => panel.current?.querySelector<HTMLElement>(".zoomable, .viewer-shell__center") ?? null;

  useLayoutEffect(() => {
    st.current.t0 = performance.now();
    if (!enabled || image) return;
    // Vídeo: não há miniatura para crescer; entra pelo plano B.
    const b = box();
    st.current.shown = true;
    if (b) st.current.anim = animate(b, [{ opacity: 0, transform: shrunk(b) }, { opacity: 1, transform: REST }], MOTION.move);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const ready = useCallback(
    (img: HTMLImageElement) => {
      const s = st.current, p = panel.current, b = img.closest<HTMLElement>(".zoomable");
      if (!enabled || !p || !b || s.leaving) return;
      s.img = img;
      s.anim?.cancel();
      if (s.shown) {
        s.anim = animate(b, [{ opacity: 0 }, { opacity: 1 }], MOTION.fade);
        return;
      }
      s.shown = true;
      const thumb = performance.now() - s.t0 <= READY_WAIT ? findThumb(p, idRef.current, opener.current ?? null) : null;
      if (thumb) {
        const fly = animate(b, [thumbPose(b, img, thumb), restPose(b, img)], MOTION.move);
        s.anim = fly;
        if (!fly) return;
        // Palco ou imagem mudaram de tamanho no voo (a tira de miniaturas da galeria chega depois):
        // refaz as poses antes da pintura, e a imagem pousa no lugar novo.
        const ro = new ResizeObserver(() => {
          if (fly.playState === "running" && s.anim === fly && thumb.isConnected) (fly.effect as KeyframeEffect).setKeyframes([thumbPose(b, img, thumb), restPose(b, img)]);
        });
        ro.observe(b);
        ro.observe(img);
        void fly.finished.catch(() => undefined).finally(() => ro.disconnect());
        return;
      }
      s.anim = animate(b, [{ opacity: 0, transform: shrunk(b) }, { opacity: 1, transform: REST }], MOTION.move);
    },
    [panel, enabled],
  );

  const close = useCallback(() => {
    const s = st.current, p = panel.current, b = box();
    if (!enabled || !p || !b || motionOff()) return exit();
    if (s.leaving) return;
    s.leaving = true;
    // Fechar no meio da entrada parte de onde a imagem está agora.
    const cs = getComputedStyle(b);
    const from: Keyframe = { transform: cs.transform === "none" ? REST : cs.transform, opacity: cs.opacity };
    const clip = cs.clipPath;
    s.anim?.cancel();
    const img = s.img?.isConnected && b.contains(s.img) ? s.img : null;
    const thumb = img && !b.classList.contains("zoomable--zoomed") ? findThumb(p, idRef.current, opener.current ?? null) : null;
    s.anim =
      img && thumb
        ? animate(b, [{ ...from, clipPath: clip && clip !== "none" ? clip : restPose(b, img).clipPath }, { ...thumbPose(b, img, thumb), opacity: 1 }], { ...MOTION.exit, fill: "forwards" })
        : animate(b, [from, { transform: shrunk(b), opacity: 0 }], { ...MOTION.exit, fill: "forwards" });
    exit();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [panel, enabled, exit]);

  return { closing: enabled && closing, close: enabled ? close : onClose, ready };
}

/**
 * Visualizador em tela cheia: barra fixa em cima, palco que ocupa o resto sem rolar, rodapé opcional (miniaturas).
 * Clique no fundo fecha; setas navegam; Ctrl+C copia (se não houver texto selecionado).
 */
export function ViewerShell({ m, label, title, meta, onClose, onKey, nav, extra, footer, motion = false, children }: {
  m: Message;
  label: string;
  title: string;
  meta: string;
  onClose: () => void;
  /** Teclas do conteúdo (zoom): devolve true se tratou. */
  onKey?: (e: KeyboardEvent) => boolean;
  nav?: { prev: (() => void) | null; next: (() => void) | null; position?: string };
  extra?: React.ReactNode;
  footer?: React.ReactNode;
  /** Imagem cresce da miniatura ao abrir e volta para ela ao fechar (ui/motion.ts). */
  motion?: boolean;
  children: React.ReactNode;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const copy = useCopyMedia(m);
  const copyable = canCopyMedia(m);
  const image = m.media?.type === "image" || m.media?.type === "sticker";
  const fly = useViewerMotion(panel, m.id, image, onClose, motion);
  onClose = fly.close;
  useDialog(panel, close, onClose);
  useEffect(() => warmCopy(m), [m]);
  const keys = useRef({ copy: copy.run, copyable, onKey, nav, closing: fly.closing });
  keys.current = { copy: copy.run, copyable, onKey, nav, closing: fly.closing };
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const k = keys.current;
      if (k.closing) return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "c") {
        if (!k.copyable || window.getSelection()?.toString() || isTyping(e.target)) return;
        e.preventDefault();
        k.copy();
        return;
      }
      if (isTyping(e.target)) return;
      if (k.onKey?.(e)) e.preventDefault();
      else if (e.altKey || e.ctrlKey || e.metaKey) return;
      else if (e.key === "ArrowLeft" && k.nav?.prev) (e.preventDefault(), k.nav.prev());
      else if (e.key === "ArrowRight" && k.nav?.next) (e.preventDefault(), k.nav.next());
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  const status = copy.status;
  return (
    <div ref={panel} className="viewer-shell" role="dialog" aria-modal="true" aria-label={label} data-viewer-motion={motion || undefined} data-closing={fly.closing || undefined}>
      <header className="viewer-shell__bar">
        <div className="viewer-shell__info">
          <strong title={title}>{title}</strong>
          <span>{[nav?.position, meta].filter(Boolean).join(" · ")}</span>
        </div>
        <div className="viewer-shell__actions">
          {extra}
          {copyable && (
            <button type="button" className="viewer-shell__action" onClick={copy.run} disabled={status?.kind === "busy"} aria-busy={status?.kind === "busy" || undefined} title={`${image ? "Copiar imagem" : "Copiar arquivo"} (Ctrl+C)`}>
              {status?.kind === "busy" ? <LoaderCircle size={16} className="spin" aria-hidden /> : status?.kind === "done" ? <Check size={16} aria-hidden /> : <Copy size={16} aria-hidden />}
              <span>{status?.kind === "done" ? "Copiado" : "Copiar"}</span>
            </button>
          )}
          <a className="viewer-shell__action" href={mediaUrl(m, true)} download title="Baixar">
            <Download size={16} aria-hidden />
            <span>Baixar</span>
          </a>
          <button ref={close} type="button" className="viewer-shell__action viewer-shell__close" aria-label="Fechar (Esc)" title="Fechar (Esc)" onClick={onClose}>
            <X size={18} aria-hidden />
          </button>
        </div>
      </header>
      <div
        className="viewer-shell__stage"
        onClick={closeOnBackdrop(onClose)}
      >
        <ImageReady.Provider value={fly.ready}>{children}</ImageReady.Provider>
        {nav && (
          <>
            <button type="button" className="viewer-shell__nav viewer-shell__nav--prev" onClick={() => nav.prev?.()} disabled={!nav.prev} aria-label="Anterior (←)" title="Anterior (←)">
              <ChevronLeft size={28} aria-hidden />
            </button>
            <button type="button" className="viewer-shell__nav viewer-shell__nav--next" onClick={() => nav.next?.()} disabled={!nav.next} aria-label="Próximo (→)" title="Próximo (→)">
              <ChevronRight size={28} aria-hidden />
            </button>
          </>
        )}
        <p className={`viewer-shell__status${status ? ` viewer-shell__status--${status.kind}` : ""}`} role="status" aria-live="polite">
          {status && (
            <>
              {status.kind === "error" ? <TriangleAlert size={14} aria-hidden /> : status.kind === "done" ? <Check size={14} aria-hidden /> : <LoaderCircle size={14} className="spin" aria-hidden />}
              {status.text}
            </>
          )}
        </p>
      </div>
      {footer}
    </div>
  );
}

/** Diálogos abertos, o último por cima: só ele responde ao Esc e ao Tab (visualizador aberto sobre o painel de mídias). */
const dialogStack: object[] = [];

/** Foco preso no diálogo e devolvido a quem abriu; Esc fecha. */
export function useDialog(panel: React.RefObject<HTMLElement | null>, first: React.RefObject<HTMLElement | null>, onClose: () => void, closing = false) {
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  // Antes do efeito abaixo: guarda quem tinha o foco antes de ele ir para o diálogo.
  useReturnFocus(panel, closing);
  useEffect(() => {
    const token = {};
    dialogStack.push(token);
    first.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (dialogStack.at(-1) !== token) return;
      if (e.key === "Escape") {
        e.preventDefault();
        closeRef.current();
      } else if (e.key === "Tab" && panel.current) {
        const list = [...panel.current.querySelectorAll<HTMLElement>("a[href], button:not(:disabled), input, video, audio, iframe")];
        const i = list.indexOf(document.activeElement as HTMLElement);
        if (e.shiftKey && i <= 0) {
          e.preventDefault();
          list[list.length - 1]?.focus();
        } else if (!e.shiftKey && i === list.length - 1) {
          e.preventDefault();
          list[0]?.focus();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      dialogStack.splice(dialogStack.indexOf(token), 1);
    };
  }, [panel, first]);
}

/**
 * Abre o arquivo dentro do app, sem baixar. Formatos que o app não mostra vão para o app padrão do computador.
 * Com `items` (ordem da API, do mais recente ao mais antigo), as setas passam pelos outros documentos.
 */
export function FileViewer({ m: start, items, chatName, onClose }: { m: Message; items?: Message[]; chatName?: string; onClose: () => void }) {
  const list = useMemo(() => (items?.some((x) => x.id === start.id) ? [...items].reverse() : [start]), [items, start]);
  const [currentId, setCurrentId] = useState(start.id);
  const index = Math.max(0, list.findIndex((x) => x.id === currentId));
  const m = list[index];
  const media = m.media!;
  const src = mediaUrl(m);
  const name = media.fileName ?? "Documento";
  const kind = previewKind(media);
  const tooBig = kind === "text" && (media.size ?? 0) > TEXT_LIMIT;
  const bridge = desktop();
  const zoomable = useRef<ZoomableImageHandle>(null);
  const [error, setError] = useState<{ id: string; text: string } | null>(null);
  const [opening, setOpening] = useState(false);
  const openExternal = async () => {
    if (!bridge?.openFile) return;
    setOpening(true);
    setError(null);
    try {
      await bridge.openFile(m.chatJid, m.id);
    } catch (e) {
      setError({ id: m.id, text: bridgeError(e) });
    } finally {
      setOpening(false);
    }
  };
  const ext = (media.fileName?.split(".").pop() ?? media.mimetype.split("/").pop() ?? "").slice(0, 4).toUpperCase();
  const nav =
    list.length > 1
      ? { prev: index > 0 ? () => setCurrentId(list[index - 1].id) : null, next: index < list.length - 1 ? () => setCurrentId(list[index + 1].id) : null, position: `${index + 1} de ${list.length}` }
      : undefined;
  return (
    <ViewerShell
      m={m}
      label={`Visualizar ${name}`}
      title={name}
      meta={[ext, media.size ? fileSize(media.size) : null, senderLabel(m, chatName), when(m.at)].filter(Boolean).join(" · ")}
      onClose={onClose}
      onKey={(e) => !!zoomable.current?.key(e)}
      nav={nav}
      extra={
        bridge?.openFile && (
          <button type="button" className="viewer-shell__action" onClick={() => void openExternal()} disabled={opening} aria-busy={opening || undefined} title="Abrir no app padrão do computador">
            {opening ? <LoaderCircle size={16} className="spin" aria-hidden /> : <ExternalLink size={16} aria-hidden />}
            <span>Abrir no app</span>
          </button>
        )
      }
    >
      {error?.id === m.id && (
        <p className="viewer-shell__alert" role="alert">
          <TriangleAlert size={14} aria-hidden /> {error.text}
        </p>
      )}
      {kind === "pdf" ? (
        // O nome no fim do endereço vira o título na barra do visualizador de PDF.
        <iframe key={m.id} className="viewer-shell__frame" src={`${src}/${encodeURIComponent(name)}`} title={name} />
      ) : kind === "image" ? (
        <ZoomableImage key={m.id} ref={zoomable} src={src} alt={name} />
      ) : kind === "video" ? (
        <div className="viewer-shell__center">
          <video key={m.id} className="viewer-shell__media" src={src} controls autoPlay />
        </div>
      ) : kind === "audio" ? (
        <div className="viewer-shell__center">
          <audio key={m.id} src={src} controls autoPlay />
        </div>
      ) : kind === "text" && !tooBig ? (
        <div className="viewer-shell__doc">
          <TextPreview key={m.id} src={src} />
        </div>
      ) : (
        <div className="viewer-shell__center">
          <div className="viewer__empty viewer__empty--dark">
            <FileText size={32} aria-hidden />
            <p>
              <strong>{tooBig ? "Arquivo grande demais para mostrar aqui." : "Este tipo de arquivo não abre dentro do app."}</strong>
            </p>
            <p>{bridge?.openFile ? "Abra no app padrão do computador: o arquivo não vai para Downloads." : "Baixe o arquivo para abrir no computador."}</p>
            {bridge?.openFile ? (
              <button type="button" className="button button--primary" onClick={() => void openExternal()} disabled={opening} aria-busy={opening || undefined}>
                {opening ? <LoaderCircle size={16} className="spin" aria-hidden /> : <ExternalLink size={16} aria-hidden />} Abrir no app padrão
              </button>
            ) : (
              <a className="button button--primary" href={mediaUrl(m, true)} download>
                <Download size={16} aria-hidden /> Baixar
              </a>
            )}
          </div>
        </div>
      )}
    </ViewerShell>
  );
}

/** Miniatura no balão: primeira página do PDF (visualizador do Chromium, sem interação) ou a imagem. */
function DocThumb({ m, kind }: { m: Message; kind: PreviewKind }) {
  const src = mediaUrl(m);
  const [loaded, setLoaded] = useState(false);
  // Esconde até carregar: o visualizador do PDF começa como um quadro escuro.
  return (
    <div className={`media-doc__thumb${loaded ? "" : " media-doc__thumb--loading"}`}>
      {kind === "image" ? (
        <img className="media-doc__thumb-image" src={src} alt="" loading="lazy" onLoad={() => setLoaded(true)} />
      ) : (
        <iframe className="media-doc__thumb-pdf" src={`${src}#toolbar=0&navpanes=0&scrollbar=0&view=FitH`} title="" tabIndex={-1} aria-hidden loading="lazy" onLoad={() => setLoaded(true)} />
      )}
    </div>
  );
}

function DocCard({ m }: { m: Message }) {
  const media = m.media!;
  const [viewing, setViewing] = useState(false);
  const open = useCallback(() => setViewing(true), []);
  const closeViewer = useCallback(() => setViewing(false), []);
  useViewRequest(m, open);
  const kind = previewKind(media);
  const name = media.fileName ?? "Documento";
  const ext = (media.fileName?.split(".").pop() ?? media.mimetype.split("/").pop() ?? "").slice(0, 4).toUpperCase();
  return (
    <div className="media-doc">
      {/* O cartão inteiro abre a visualização com o mouse; no teclado, o botão "Ver" faz o mesmo. */}
      <div className="media-doc__card" onClick={open}>
        {(kind === "pdf" || kind === "image") && <DocThumb m={m} kind={kind} />}
        <div className="media-doc__row">
          <span className="media-doc__icon" aria-hidden>
            <FileText size={20} />
          </span>
          <span className="media-doc__info">
            <span className="media-doc__name" title={name}>{name}</span>
            <span className="hint">{[ext, media.size ? fileSize(media.size) : null].filter(Boolean).join(" · ")}</span>
          </span>
        </div>
      </div>
      <div className="media-doc__actions">
        <button type="button" className="media-doc__action" onClick={open} aria-label={`Ver ${name}`}>
          <Eye size={16} aria-hidden /> Ver
        </button>
        <a className="media-doc__action" href={mediaUrl(m, true)} download aria-label={`Baixar ${name}`}>
          <Download size={16} aria-hidden /> Baixar
        </a>
      </div>
      {viewing && <FileViewer m={m} onClose={closeViewer} />}
    </div>
  );
}

/** Foto de perfil ou do grupo em tela cheia, com zoom. Clique no fundo ou Esc fecha. */
export function PhotoViewer({ src, name, onClose }: { src: string; name: string; onClose: () => void }) {
  const panel = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const zoomable = useRef<ZoomableImageHandle>(null);
  const fly = useViewerMotion(panel, null, true, onClose, true);
  onClose = fly.close;
  useDialog(panel, close, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isTyping(e.target) && zoomable.current?.key(e)) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <div ref={panel} className="viewer-shell" role="dialog" aria-modal="true" aria-label={`Foto de ${name}`} data-viewer-motion data-closing={fly.closing || undefined}>
      <header className="viewer-shell__bar">
        <div className="viewer-shell__info">
          <strong title={name}>{name}</strong>
          <span>Foto do perfil</span>
        </div>
        <div className="viewer-shell__actions">
          <a className="viewer-shell__action" href={src} download={`${name}.jpg`} title="Baixar">
            <Download size={16} aria-hidden />
            <span>Baixar</span>
          </a>
          <button ref={close} type="button" className="viewer-shell__action viewer-shell__close" aria-label="Fechar (Esc)" title="Fechar (Esc)" onClick={onClose}>
            <X size={18} aria-hidden />
          </button>
        </div>
      </header>
      <div className="viewer-shell__stage" onClick={closeOnBackdrop(onClose)}>
        <ImageReady.Provider value={fly.ready}>
          <ZoomableImage ref={zoomable} src={src} alt={`Foto de ${name}`} />
        </ImageReady.Provider>
      </div>
    </div>
  );
}

export function Lightbox({ m, onClose }: { m: Message; onClose: () => void }) {
  const zoomable = useRef<ZoomableImageHandle>(null);
  const sticker = m.media?.type === "sticker";
  return (
    <ViewerShell m={m} label={sticker ? "Figurinha ampliada" : "Imagem ampliada"} title={senderLabel(m)} meta={when(m.at)} onClose={onClose} onKey={(e) => !!zoomable.current?.key(e)} motion>
      <ZoomableImage ref={zoomable} src={mediaUrl(m)} alt={sticker ? "Figurinha" : "Imagem"} />
    </ViewerShell>
  );
}

/** Transcrição sob demanda (Groq) e resumo pela IA. Ficam em cache no app; aqui só na sessão. */
const transcripts = new Map<string, string>();
const summaries = new Map<string, AudioSummary>();
export function forgetAudio(jid: string) {
  for (const cache of [transcripts, summaries]) for (const key of cache.keys()) if (key.startsWith(`${jid}|`)) cache.delete(key);
}
const PRIORITY_LABEL = { alta: "Prioridade alta", media: "Prioridade média", baixa: "Prioridade baixa" } as const;
const PRIORITY_BADGE = { alta: "badge--danger", media: "badge--warning", baixa: "badge--neutral" } as const;

function AudioSummaryView({ s }: { s: AudioSummary }) {
  return (
    <div className="audio-summary">
      <p className="audio-summary__head">
        <span className={`badge ${PRIORITY_BADGE[s.prioridade]}`} title={s.motivo || undefined}>
          {PRIORITY_LABEL[s.prioridade]}
        </span>
        <strong>{s.assunto}</strong>
      </p>
      {s.pontos.length > 0 && (
        <ul className="audio-summary__points">
          {s.pontos.map((p, i) => (
            <li key={i}>{p}</li>
          ))}
        </ul>
      )}
      {s.tratativa && (
        <p className="audio-summary__action">
          <span>Tratativa:</span> {s.tratativa}
        </p>
      )}
    </div>
  );
}

function Transcript({ m }: { m: Message }) {
  const cacheKey = `${m.chatJid}|${m.id}`;
  const [text, setText] = useState<string | null>(() => transcripts.get(cacheKey) ?? null);
  const [summary, setSummary] = useState<AudioSummary | null>(() => summaries.get(cacheKey) ?? null);
  /** Com resumo, ele aparece primeiro; o botão alterna para a transcrição original. */
  const [view, setView] = useState<"resumo" | "texto">("resumo");
  const [busy, setBusy] = useState<"transcrever" | "resumir" | null>(null);
  /** Resumo automático em andamento no servidor. */
  const [remote, setRemote] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const show = useCallback(
    (value: string) => {
      const shown = value || "(sem fala reconhecida)";
      transcripts.set(cacheKey, shown);
      setText(shown);
    },
    [cacheKey],
  );
  const showSummary = useCallback(
    (value: AudioSummary) => {
      summaries.set(cacheKey, value);
      setSummary(value);
      setView("resumo");
    },
    [cacheKey],
  );
  // Já transcrito/resumido (manual ou automático): vem do cache do app, sem chamar a IA.
  useEffect(() => {
    if (transcripts.has(cacheKey)) return;
    let alive = true;
    api
      .cachedTranscript(m.chatJid, m.id)
      .then(({ text, summary }) => {
        if (!alive) return;
        if (text !== null) show(text);
        if (summary) showSummary(summary);
      })
      .catch(() => undefined);
    const mine = (d: { chatJid: string; id: string }) => d.chatJid === m.chatJid && d.id === m.id;
    const onTranscript = (e: Event) => {
      const d = (e as CustomEvent<{ chatJid: string; id: string; text: string }>).detail;
      if (mine(d)) show(d.text);
    };
    const onSummary = (e: Event) => {
      const d = (e as CustomEvent<{ chatJid: string; id: string; summary: AudioSummary }>).detail;
      if (mine(d)) {
        setRemote(false);
        showSummary(d.summary);
      }
    };
    const onStatus = (e: Event) => {
      const d = (e as CustomEvent<{ chatJid: string; id: string; state: string }>).detail;
      if (mine(d)) setRemote(d.state === "summarizing");
    };
    window.addEventListener("inbox:transcript", onTranscript);
    window.addEventListener("inbox:audio-summary", onSummary);
    window.addEventListener("inbox:audio-status", onStatus);
    return () => {
      alive = false;
      window.removeEventListener("inbox:transcript", onTranscript);
      window.removeEventListener("inbox:audio-summary", onSummary);
      window.removeEventListener("inbox:audio-status", onStatus);
    };
  }, [cacheKey, m.chatJid, m.id, show, showSummary]);
  const run = async (what: "transcrever" | "resumir", force = false) => {
    setBusy(what);
    setError(null);
    try {
      if (what === "transcrever") show((await api.transcribe(m.chatJid, m.id)).text);
      else showSummary((await api.summarizeAudio(m.chatJid, m.id, force)).summary);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(null);
    }
  };
  const errorLine = error && (
    <span className="transcript__error" role="alert">
      {error}
    </span>
  );
  if (text === null) {
    return (
      <div className="transcript-bar">
        <Button variant="ghost" size="compact" data-ai onClick={() => void run("transcrever")} loading={busy !== null}>
          {busy ? "Transcrevendo…" : "Transcrever"}
        </Button>
        {errorLine}
      </div>
    );
  }
  const hasSpeech = text !== "(sem fala reconhecida)";
  const summarizing = busy === "resumir" || remote;
  const showingSummary = !!summary && view === "resumo";
  return (
    <div className="transcript-box">
      {summarizing ? (
        <p className="audio-summary audio-summary--loading" role="status">
          <LoaderCircle size={12} className="spin" aria-hidden /> Resumindo o áudio…
        </p>
      ) : showingSummary ? (
        <AudioSummaryView s={summary} />
      ) : (
        <p className="transcript">{text}</p>
      )}
      {hasSpeech && !summarizing && (
        <div className="transcript-bar">
          {summary ? (
            <>
              <Button variant="ghost" size="compact" onClick={() => setView((v) => (v === "resumo" ? "texto" : "resumo"))}>
                {view === "resumo" ? "Ver transcrição" : "Ver resumo"}
              </Button>
              {!m.fromMe && (
                <Button data-ai variant="ghost" size="compact" icon={<Reply size={14} aria-hidden />} onClick={() => window.dispatchEvent(new CustomEvent("inbox:suggest", { detail: { chatJid: m.chatJid } }))} title="Gerar um rascunho de resposta com base no áudio">
                  Responder
                </Button>
              )}
              <Button data-ai variant="ghost" size="compact" icon={<RefreshCw size={14} aria-hidden />} onClick={() => void run("resumir", true)} disabled={busy !== null} aria-label="Gerar o resumo de novo" title="Gerar o resumo de novo" />
            </>
          ) : (
            <Button
              data-ai
              variant="ghost"
              size="compact"
              icon={<Sparkles size={14} aria-hidden />}
              onClick={() => void run("resumir")}
              disabled={busy !== null}
              title="Resumo com os pontos principais, a tratativa e a prioridade"
            >
              Resumir
            </Button>
          )}
          {errorLine}
        </div>
      )}
    </div>
  );
}

export function MediaView({ m, caption }: { m: Message; caption: string }) {
  const [failed, setFailed] = useState(false);
  const [zoom, setZoom] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const closeZoom = useCallback(() => setZoom(false), []);
  const openZoom = useCallback(() => setZoom(true), []);
  const media = m.media!;
  const image = media.type === "image" || media.type === "sticker";
  /** Foto e vídeo abrem a galeria da conversa; figurinha abre sozinha. */
  const gallery = media.type === "image" || media.type === "video";
  useViewRequest(m, (image || gallery) && !failed ? openZoom : noop);
  const src = mediaUrl(m);
  const thumbRef = useRef<HTMLImageElement>(null);
  const crisp = useCrispSrcSet(thumbRef, src, media.type === "image");
  if (failed) {
    return (
      <p className="media-error">
        <TriangleAlert size={14} aria-hidden /> Não foi possível abrir. A mídia pode ter expirado no WhatsApp.
      </p>
    );
  }
  if (media.type === "image" || media.type === "sticker") {
    const sticker = media.type === "sticker";
    return (
      <>
        <button className={`media-thumb${loaded ? "" : " media-thumb--loading"}${sticker ? " media-thumb--sticker" : ""}`} onClick={() => setZoom(true)} aria-label="Ampliar imagem">
          <img
            ref={thumbRef}
            src={src}
            {...crisp}
            data-media-id={m.id}
            alt={caption || (sticker ? "Figurinha" : "Imagem")}
            loading="lazy"
            onLoad={() => setLoaded(true)}
            onError={() => setFailed(true)}
            className={sticker ? "media-sticker" : undefined}
          />
        </button>
        {zoom && (gallery ? <ChatGallery m={m} onClose={closeZoom} /> : <Lightbox m={m} onClose={closeZoom} />)}
      </>
    );
  }
  if (media.type === "video")
    return (
      <>
        <video className="media-video" src={src} controls preload="metadata" onError={() => setFailed(true)} />
        {zoom && <ChatGallery m={m} onClose={closeZoom} />}
      </>
    );
  if (media.type === "audio")
    return (
      <>
        <AudioPlayer src={src} seconds={media.seconds} voice={media.ptt} waveform={media.waveform} onError={() => setFailed(true)} />
        <Transcript m={m} />
      </>
    );
  return <DocCard m={m} />;
}

const noop = () => undefined;

/** Álbum: até 4 fotos/vídeos em grade; o último mostra "+N" quando há mais. Clique abre a galeria; botão direito age na foto. */
export function AlbumView({ items, onMenu }: { items: Message[]; onMenu?: (m: Message, x: number, y: number) => void }) {
  const [open, setOpen] = useState<Message | null>(null);
  const closeGallery = useCallback(() => setOpen(null), []);
  const shown = items.slice(0, 4);
  const extra = items.length - shown.length;
  return (
    <>
      <div className={`album album--${shown.length}`} role="group" aria-label={`Álbum com ${items.length} itens`}>
        {shown.map((m, i) => (
          <AlbumTile key={m.id} m={m} more={i === shown.length - 1 ? extra : 0} onOpen={() => setOpen(m)} onMenu={onMenu} />
        ))}
      </div>
      {open && <ChatGallery m={open} onClose={closeGallery} />}
    </>
  );
}

function AlbumTile({ m, more, onOpen, onMenu }: { m: Message; more: number; onOpen: () => void; onMenu?: (m: Message, x: number, y: number) => void }) {
  const [failed, setFailed] = useState(false);
  const video = m.media?.type === "video";
  const imgRef = useRef<HTMLImageElement>(null);
  const crisp = useCrispSrcSet(imgRef, mediaUrl(m), !video && !failed);
  return (
    <button
      type="button"
      className="album__tile"
      data-message-id={m.id}
      aria-label={`${video ? "Vídeo" : "Foto"} de ${new Date(m.at).toLocaleString("pt-BR")}${more ? `, mais ${more}` : ""}`}
      title={new Date(m.at).toLocaleString("pt-BR")}
      onClick={onOpen}
      onContextMenu={(e) => {
        if (!onMenu) return;
        e.preventDefault();
        e.stopPropagation();
        onMenu(m, e.clientX, e.clientY);
      }}
    >
      {failed ? (
        <TriangleAlert size={16} aria-hidden />
      ) : video ? (
        <video src={mediaUrl(m)} preload="metadata" muted onError={() => setFailed(true)} />
      ) : (
        <img ref={imgRef} src={mediaUrl(m)} {...crisp} data-media-id={m.id} alt="" loading="lazy" onError={() => setFailed(true)} />
      )}
      {video && !failed && !more && (
        <span className="profile-media__play" aria-hidden>
          <Play size={12} />
        </span>
      )}
      {more > 0 && <span className="album__more">+{more}</span>}
    </button>
  );
}

// ---- Envio

/** voice: mensagem de voz já pronta (envio que falhou volta para a bandeja e sai de novo como voz). */
export type Attachment = {
  id: number;
  file: File;
  preview: string | null;
  voice?: OutgoingMedia;
  /** Imagem já convertida em figurinha (WebP); `original` guarda a foto para "Voltar a foto". */
  sticker?: boolean;
  original?: File;
};

let nextId = 1;
export function toAttachment(file: File): Attachment {
  return { id: nextId++, file, preview: file.type.startsWith("image/") ? URL.createObjectURL(file) : null };
}

export function base64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Foto e vídeo levam a prévia (pixels, miniatura, duração); o arquivo vai inteiro, na qualidade original. */
export async function fileToOutgoing(file: File, caption?: string, sticker = false): Promise<OutgoingMedia> {
  const [bytes, preview] = await Promise.all([file.arrayBuffer(), sticker ? null : mediaPreview(file)]);
  return { fileName: file.name || "arquivo", mimetype: file.type || "application/octet-stream", data: base64(new Uint8Array(bytes)), caption, ...(sticker ? { sticker: true } : {}), ...(preview ?? {}) };
}

export const MAX_ATTACHMENT = 100 * 1024 * 1024;

/** Copia os bytes para a memória ao anexar: a referência ao disco deixa de ser lida se o arquivo for movido,
 * alterado ou estiver só na nuvem (OneDrive), e o envio falhava depois com "could not be read". */
export async function snapshotFile(file: File): Promise<File> {
  return new File([await file.arrayBuffer()], file.name, { type: file.type, lastModified: file.lastModified });
}

/** Visualização única vale para foto, vídeo e voz; documento, GIF e SVG vão como arquivo comum. */
export function canViewOnce(a: Attachment): boolean {
  if (a.sticker) return false;
  if (a.voice) return !!a.voice.ptt;
  const type = a.file.type.split(";")[0];
  return (type.startsWith("image/") && type !== "image/gif" && type !== "image/svg+xml") || type === "video/mp4";
}

export function AttachmentTray({
  items,
  onRemove,
  onEdit,
  onSticker,
  disabled,
  viewOnce,
  onViewOnce,
}: {
  items: Attachment[];
  onRemove: (id: number) => void;
  onEdit: (a: Attachment) => void;
  /** Vira figurinha (`on`) ou volta a ser foto. */
  onSticker: (a: Attachment, on: boolean) => void;
  disabled: boolean;
  viewOnce: boolean;
  onViewOnce: (on: boolean) => void;
}) {
  // Anexo tirado fica na bandeja o tempo da saída.
  const shown = useLingerList(items);
  const closing = useClosing();
  const eligible = shown.some((e) => canViewOnce(e.item));
  return (
    <ul className="attachments" aria-label="Anexos a enviar" {...exitAttrs(closing)}>
      {eligible && (
        <li className="attachments__tools">
          <Button
            variant="secondary"
            size="compact"
            className="view-once-toggle"
            icon={<Eye size={14} aria-hidden />}
            aria-pressed={viewOnce}
            disabled={disabled}
            title={viewOnce ? "Enviar como mídia comum" : "O destinatário abre uma vez e a mídia some"}
            onClick={() => onViewOnce(!viewOnce)}
          >
            Visualização única
          </Button>
        </li>
      )}
      {shown.map(({ item: a, closing: leaving, batch }) => (
        <li key={a.id} className="attachment" style={{ "--batch": batch } as CSSProperties} {...exitAttrs(leaving || closing)}>
          {a.preview ? (
            <img className={`attachment__thumb${a.sticker ? " attachment__thumb--sticker" : ""}`} src={a.preview} alt="" />
          ) : (
            <span className="attachment__thumb attachment__thumb--file" aria-hidden>
              <FileText size={18} />
            </span>
          )}
          <span className="attachment__info">
            <span className="attachment__name">{a.sticker ? "Figurinha" : a.file.name}</span>
            <span className="hint">{a.sticker ? "Sem legenda, como no WhatsApp" : fileSize(a.file.size)}</span>
          </span>
          {a.preview && !a.voice && (a.sticker || canEditImage(a.file.type)) && (
            <Button variant="ghost" size="compact" icon={<Sticker size={14} aria-hidden />} aria-label={a.sticker ? "Voltar a foto" : `Virar figurinha ${a.file.name}`} title={a.sticker ? "Voltar a foto" : "Virar figurinha"} aria-pressed={!!a.sticker} disabled={disabled} onClick={() => onSticker(a, !a.sticker)} />
          )}
          {a.preview && !a.voice && !a.sticker && canEditImage(a.file.type) && (
            <Button variant="ghost" size="compact" icon={<Pencil size={14} aria-hidden />} aria-label={`Editar ${a.file.name}`} title="Editar imagem" disabled={disabled} onClick={() => onEdit(a)} />
          )}
          <Button variant="ghost" size="compact" icon={<X size={14} aria-hidden />} aria-label={`Remover ${a.file.name}`} disabled={disabled} onClick={() => onRemove(a.id)} />
        </li>
      ))}
    </ul>
  );
}

/** Barras do medidor de nível (as mais novas à direita). */
const LEVEL_BARS = 40;
const MIC_KEY = "inbox.mic";
/** Abaixo disso por SILENCE_MS seguidos, avisa que o microfone não está captando. */
const SILENCE_LEVEL = 0.015;
const SILENCE_MS = 2500;

const savedMic = (): string => {
  try {
    return localStorage.getItem(MIC_KEY) ?? "";
  } catch {
    return "";
  }
};
const saveMic = (id: string) => {
  try {
    localStorage.setItem(MIC_KEY, id);
  } catch {
    // preferência de conveniência; sem armazenamento, segue o padrão do sistema
  }
};

type Rec = {
  ctx: AudioContext;
  dest: MediaStreamAudioDestinationNode;
  analyser: AnalyserNode;
  source: MediaStreamAudioSourceNode;
  stream: MediaStream;
  recorder: MediaRecorder;
  chunks: Blob[];
  /** Tempo gravado antes do último "continuar" (ms) e quando o trecho atual começou. */
  base: number;
  since: number | null;
  quietSince: number | null;
  buffer: Float32Array<ArrayBuffer>;
};

function micError(error: unknown): string {
  const name = error instanceof DOMException ? error.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") return "O acesso ao microfone foi negado. Libere o microfone para o app nas configurações do sistema.";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "Nenhum microfone encontrado. Conecte um microfone e tente de novo.";
  if (name === "NotReadableError") return "O microfone está em uso por outro programa ou falhou ao abrir.";
  return "Microfone indisponível. Confira se ele está conectado e liberado para o app.";
}

async function openMic(deviceId: string): Promise<MediaStream> {
  const audio = { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 };
  try {
    return await navigator.mediaDevices.getUserMedia({ audio: deviceId ? { ...audio, deviceId: { exact: deviceId } } : audio });
  } catch (error) {
    // Microfone salvo sumiu (desconectado): cai no padrão do sistema.
    if (deviceId && error instanceof DOMException && (error.name === "OverconstrainedError" || error.name === "NotFoundError")) {
      return navigator.mediaDevices.getUserMedia({ audio });
    }
    throw error;
  }
}

/**
 * Grava mensagem de voz pelo microfone e entrega Ogg/Opus pronto para o WhatsApp.
 * O áudio passa por um grafo Web Audio: dá o nível ao vivo e permite trocar de microfone
 * sem parar a gravação (o MediaRecorder grava a saída do grafo, não o microfone).
 */
export function useRecorder(onError: (text: string) => void) {
  const [recording, setRecording] = useState(false);
  const [paused, setPaused] = useState(false);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [deviceId, setDeviceId] = useState(savedMic);
  const [preview, setPreview] = useState<string | null>(null);
  const rec = useRef<Rec | null>(null);
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  const refreshDevices = useCallback(async () => {
    try {
      const list = (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === "audioinput" && d.deviceId !== "communications");
      setDevices(list);
    } catch {
      setDevices([]);
    }
  }, []);
  useEffect(() => {
    void refreshDevices();
    navigator.mediaDevices?.addEventListener?.("devicechange", refreshDevices);
    return () => navigator.mediaDevices?.removeEventListener?.("devicechange", refreshDevices);
  }, [refreshDevices]);

  const clearPreview = () =>
    setPreview((url) => {
      if (url) URL.revokeObjectURL(url);
      return null;
    });

  const teardown = () => {
    const r = rec.current;
    if (!r) return;
    rec.current = null;
    r.stream.getTracks().forEach((t) => t.stop());
    void r.ctx.close().catch(() => undefined);
    clearPreview();
    setRecording(false);
    setPaused(false);
  };
  useEffect(
    () => () => {
      if (rec.current?.recorder.state !== "inactive") rec.current?.recorder.stop();
      teardown();
    },
    [],
  );

  const total = (r: Rec) => r.base + (r.since === null ? 0 : performance.now() - r.since);

  /**
   * Nível do microfone, tempo e aviso de silêncio, lidos pela barra de gravação.
   * Fica fora do estado do React: medir 15x/s não re-renderiza a conversa inteira.
   */
  const sample = useCallback((): { level: number | null; elapsed: number; silent: boolean } => {
    const r = rec.current;
    if (!r) return { level: null, elapsed: 0, silent: false };
    const now = performance.now();
    // Sem áudio do sistema (gravação direta) não há nível para medir.
    if (r.since === null || r.ctx.state !== "running") return { level: null, elapsed: total(r) / 1000, silent: false };
    r.analyser.getFloatTimeDomainData(r.buffer);
    let sum = 0;
    for (const v of r.buffer) sum += v * v;
    const rms = Math.sqrt(sum / r.buffer.length);
    if (rms < SILENCE_LEVEL) r.quietSince ??= now;
    else r.quietSince = null;
    // Escala perceptiva: fala normal fica no meio da barra.
    return { level: Math.min(1, Math.sqrt(rms) * 2.2), elapsed: total(r) / 1000, silent: r.quietSince !== null && now - r.quietSince > SILENCE_MS };
  }, []);

  const start = async () => {
    if (rec.current) return;
    const mime = "audio/webm;codecs=opus";
    if (typeof MediaRecorder === "undefined" || !MediaRecorder.isTypeSupported(mime)) return onErrorRef.current("Este computador não grava áudio em Opus.");
    let stream: MediaStream;
    try {
      stream = await openMic(deviceId);
    } catch (error) {
      return onErrorRef.current(micError(error));
    }
    const ctx = new AudioContext();
    await ctx.resume().catch(() => undefined);
    const dest = ctx.createMediaStreamDestination();
    // Nota de voz do WhatsApp é mono: Opus estéreo não toca no iPhone ("áudio não está mais disponível").
    dest.channelCount = 1;
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 1024;
    const source = ctx.createMediaStreamSource(stream);
    source.connect(analyser);
    source.connect(dest);
    // Se o áudio do sistema não iniciar, grava direto do microfone (sem medidor e sem troca ao vivo)
    // para nunca entregar uma gravação vazia.
    const live = ctx.state === "running";
    const recorder = new MediaRecorder(live ? dest.stream : stream, { mimeType: mime, audioBitsPerSecond: 32000 });
    const r: Rec = { ctx, dest, analyser, source, stream, recorder, chunks: [], base: 0, since: performance.now(), quietSince: null, buffer: new Float32Array(analyser.fftSize) };
    recorder.ondataavailable = (e) => e.data.size && r.chunks.push(e.data);
    rec.current = r;
    recorder.start(250);
    setRecording(true);
    setPaused(false);
    // Com a permissão dada, os nomes dos microfones aparecem.
    void refreshDevices();
    const used = stream.getAudioTracks()[0]?.getSettings().deviceId;
    if (used && !deviceId) setDeviceId(used);
  };

  const pause = () => {
    const r = rec.current;
    if (!r || r.recorder.state !== "recording") return;
    r.recorder.pause();
    r.base = total(r);
    r.since = null;
    r.quietSince = null;
    setPaused(true);
    // Prévia do que já foi gravado: pede os dados pendentes e monta o arquivo.
    r.recorder.addEventListener(
      "dataavailable",
      () => {
        if (rec.current !== r || r.recorder.state !== "paused") return;
        clearPreview();
        setPreview(URL.createObjectURL(new Blob(r.chunks, { type: "audio/webm" })));
      },
      { once: true },
    );
    r.recorder.requestData();
  };

  const resume = () => {
    const r = rec.current;
    if (!r || r.recorder.state !== "paused") return;
    clearPreview();
    r.recorder.resume();
    r.since = performance.now();
    setPaused(false);
  };

  /** Troca o microfone; se estiver gravando, continua no mesmo arquivo. */
  const chooseDevice = async (id: string) => {
    setDeviceId(id);
    saveMic(id);
    const r = rec.current;
    if (!r) return;
    try {
      const stream = await openMic(id);
      if (rec.current !== r) return stream.getTracks().forEach((t) => t.stop());
      const source = r.ctx.createMediaStreamSource(stream);
      source.connect(r.analyser);
      source.connect(r.dest);
      r.source.disconnect();
      r.stream.getTracks().forEach((t) => t.stop());
      r.source = source;
      r.stream = stream;
      r.quietSince = null;
    } catch (error) {
      onErrorRef.current(micError(error));
    }
  };

  const cancel = () => {
    if (rec.current && rec.current.recorder.state !== "inactive") rec.current.recorder.stop();
    teardown();
  };

  /** Para e devolve o anexo de voz, ou null se curto demais. */
  const finish = async (): Promise<OutgoingMedia | null> => {
    const r = rec.current;
    if (!r) return null;
    const stopped = new Promise<void>((resolve) => (r.recorder.onstop = () => resolve()));
    r.recorder.stop();
    await stopped;
    const chunks = r.chunks;
    teardown();
    const webm = new Uint8Array(await new Blob(chunks).arrayBuffer());
    const { ogg, seconds } = webmToOgg(webm);
    if (seconds < 0.5) return null;
    // Forma de onda como o celular mostra; se o navegador não decodificar, a voz vai sem ela (barra lisa).
    const waveform = await computeWaveform(webm);
    return { fileName: "voz.ogg", mimetype: "audio/ogg", data: base64(ogg), ptt: true, seconds, ...(waveform ? { waveform } : {}) };
  };

  /** O que já foi gravado (pausado), para transcrever sem parar a gravação. */
  const snapshot = async (): Promise<{ data: string; mimetype: string } | null> => {
    const r = rec.current;
    if (!r || !r.chunks.length) return null;
    return { data: base64(new Uint8Array(await new Blob(r.chunks).arrayBuffer())), mimetype: "audio/webm" };
  };

  return { recording, paused, devices, deviceId, preview, start, pause, resume, cancel, finish, chooseDevice, sample, snapshot };
}

export type Recorder = ReturnType<typeof useRecorder>;

export function RecordingBar({ recorder, onTranscript, onError }: { recorder: Recorder; onTranscript: (text: string) => void; onError: (text: string) => void }) {
  const closing = useClosing();
  // Ao sair o gravador já zerou: a barra esmaece mostrando o que mostrava.
  const { paused, devices, deviceId, preview, sample } = useHeld(recorder, closing);
  const bar = useRef<HTMLDivElement>(null);
  useLeaveInPlace(bar, closing);
  const toggle = useRef<HTMLButtonElement>(null);
  const meter = useRef<HTMLDivElement>(null);
  const [elapsed, setElapsed] = useState(0);
  const [silent, setSilent] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  useEffect(() => toggle.current?.focus(), [paused]);
  // Medidor desenhado direto no DOM (~15x/s); o React só re-renderiza quando muda o segundo ou o aviso.
  useEffect(() => {
    if (closing) return;
    const levels: number[] = Array(LEVEL_BARS).fill(0);
    const tick = () => {
      const s = sample();
      // Falando, a pessoa não toca no teclado: sem isto o bloqueio automático perderia a gravação.
      if (!paused) activity.note();
      if (s.level !== null) {
        levels.shift();
        levels.push(s.level);
        const bars = meter.current?.children;
        if (bars) for (let i = 0; i < LEVEL_BARS; i++) (bars[i] as HTMLElement).style.transform = `scaleY(${Math.max(0.08, levels[i])})`;
      }
      setElapsed((prev) => (Math.floor(prev) === Math.floor(s.elapsed) ? prev : s.elapsed));
      setSilent(s.silent);
    };
    tick();
    const timer = window.setInterval(tick, 66);
    return () => window.clearInterval(timer);
  }, [sample, closing, paused]);
  const transcribe = async () => {
    setTranscribing(true);
    try {
      const audio = await recorder.snapshot();
      if (!audio) return;
      const { text } = await api.transcribeRecording(audio.data, audio.mimetype);
      if (!text.trim()) throw new Error("Nenhuma fala reconhecida na gravação.");
      onTranscript(text.trim());
    } catch (e) {
      onError((e as Error).message);
    } finally {
      setTranscribing(false);
    }
  };
  const current = devices.find((d) => d.deviceId === deviceId);
  return (
    <div
      ref={bar}
      {...exitAttrs(closing)}
      className={`recording${paused ? " recording--paused" : ""}`}
      role="group"
      aria-label="Gravação de mensagem de voz"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          recorder.cancel();
        }
      }}
    >
      <Button variant="ghost" icon={<Trash2 size={18} aria-hidden />} aria-label="Descartar gravação (Esc)" title="Descartar gravação (Esc)" onClick={recorder.cancel} />
      <span className="recording__status" aria-live="polite">
        <span className="recording__dot" aria-hidden />
        <span className="recording__time">{clock(elapsed)}</span>
        <span className="sr-only">{paused ? "Gravação pausada" : "Gravando"}</span>
      </span>
      {paused && preview ? (
        <div className="recording__preview">
          <AudioPlayer key={preview} src={preview} seconds={elapsed} voice onError={() => undefined} />
        </div>
      ) : (
        <div className="recording__meter" aria-hidden ref={meter}>
          {Array.from({ length: LEVEL_BARS }, (_, i) => (
            <span key={i} style={{ transform: "scaleY(0.08)" }} />
          ))}
          {silent && <span className="recording__silent">Sem som. Confira o microfone.</span>}
        </div>
      )}
      {devices.length > 1 && (
        <span className="recording__mic" title={current?.label || "Microfone"}>
          <Mic size={16} aria-hidden />
          <Select
            aria-label="Microfone"
            size="compact"
            searchable={false}
            clearable={false}
            placeholder="Padrão do sistema"
            value={deviceId || null}
            onChange={(v) => void recorder.chooseDevice(v ?? "")}
            options={devices.map((d, i) => ({ value: d.deviceId, label: d.label || `Microfone ${i + 1}` }))}
          />
        </span>
      )}
      {paused && (
        <Button
          variant="ghost"
          className="recording__ai"
          aria-label="Transcrever com IA e escrever como texto"
          title="Transcrever com IA (vira texto no campo da mensagem)"
          disabled={!preview}
          loading={transcribing}
          icon={<Sparkles size={18} aria-hidden />}
          onClick={() => void transcribe()}
        />
      )}
      <Button
        ref={toggle}
        variant="action"
        className="recording__toggle"
        aria-label={paused ? "Continuar gravando" : "Pausar gravação"}
        title={paused ? "Continuar gravando" : "Pausar (ouça antes de enviar)"}
        icon={paused ? <Mic size={18} aria-hidden /> : <Pause size={18} aria-hidden />}
        onClick={paused ? recorder.resume : recorder.pause}
      />
    </div>
  );
}
