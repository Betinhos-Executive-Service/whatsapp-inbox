// Chamadas de voz e vídeo na interface: hook de estado, faixa no topo e botões de "Ligar".
// Só aparece quando o servidor anuncia o recurso (`GET /api/calls`); Node/Electron não tem (cenário 9).
import { ChevronDown, Mic, MicOff, Phone, PhoneOff, Video, VideoOff } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { api, type PushToTalk } from "./api.ts";
import { Avatar } from "./avatar.tsx";
import { exitAttrs } from "./exit.tsx";
import { MOTION, motionOff, SWAP_IN, usePulse } from "./motion.ts";
import {
  applyCallEvent, callName, cameraLive, canStartCall, currentCamera, ENDED_SHOW_MS, endReasonText, formatElapsed, QUICK_REJECT_MESSAGES,
  type Call, type CallDevice, type CallsInfo, type Camera,
} from "./call-state.ts";
import { createMuteQueue, isTextField, keyLabel, PTT_OFF, pttKeyDown, pttMuted, pttReducer, worksWhileTyping } from "./ptt.ts";

/** Evento enviado por main.tsx a cada `call` do SSE. */
export const CALL_EVENT = "inbox:call";

export type CallController = {
  supported: boolean;
  call: Call | null;
  /** A faixa começou a sair (fade). */
  leaving: boolean;
  devices: CallDevice[];
  device: string | null;
  busy: boolean;
  error: string | null;
  start: (jid: string, video?: boolean) => void;
  accept: () => void;
  reject: (message?: string) => void;
  hangup: () => void;
  toggleMute: () => void;
  /** Apertar para falar valendo nesta chamada; `null` = microfone como sempre. */
  talk: { key: string; pressed: boolean; manual: boolean; stuckOpen: boolean } | null;
  pickDevice: (id: string | null) => void;
  /** Opção "chamada de vídeo"; desligada, nada da própria câmera aparece. */
  videoCalls: boolean;
  cameras: Camera[];
  /** Câmera em uso (ou a que será usada). */
  cameraId: string;
  /** Liga ou desliga a própria câmera; desligar também retira o meu pedido de vídeo. */
  setCamera: (on: boolean) => void;
  pickCamera: (id: string) => void;
  /** Pede vídeo numa chamada de voz. */
  askVideo: () => void;
  acceptVideo: () => void;
  /** Há pedido de vídeo do outro lado esperando e não foi ignorado. */
  videoAsked: boolean;
  ignoreVideo: () => void;
};

const onFocusChange = (changed: () => void) => {
  document.addEventListener("focusin", changed);
  document.addEventListener("focusout", changed);
  return () => {
    document.removeEventListener("focusin", changed);
    document.removeEventListener("focusout", changed);
  };
};
const inTextField = () => isTextField(document.activeElement as HTMLInputElement | null);

export function useCalls(pushToTalk?: PushToTalk, videoCalls = false, preferredCamera: string | null = null): CallController {
  const [info, setInfo] = useState<Omit<CallsInfo, "current">>({ supported: false, devices: [], device: null });
  const [call, setCall] = useState<Call | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const callRef = useRef<Call | null>(null);
  callRef.current = call;
  const timers = useRef<ReturnType<typeof setTimeout>[]>([]);
  /** Eventos `call` recebidos: resposta de um pedido mais velha que um deles não vale. */
  const events = useRef(0);

  const clearTimers = () => {
    timers.current.forEach(clearTimeout);
    timers.current = [];
  };
  const clearCall = () => {
    clearTimers();
    callRef.current = null;
    setLeaving(false);
    // Sem faixa, um erro velho viraria aviso do app (main.tsx).
    setError(null);
    setCall(null);
  };

  // Aplica o `Call` recebido (evento ou resposta de ação) e agenda o fim da faixa depois de `ended`.
  const apply = useCallback((incoming: Call | null) => {
    // Chamada de conversa trancada, com a pasta já fechada.
    if (!incoming) return clearCall();
    const next = applyCallEvent(callRef.current, incoming);
    if (next === callRef.current) return;
    callRef.current = next;
    clearTimers();
    setLeaving(false);
    setError(null);
    setCall(next);
    if (next?.state === "ended") {
      // A saída acaba junto com a remoção; sem animações a faixa fica inteira até sair.
      if (!motionOff()) timers.current.push(setTimeout(() => setLeaving(true), ENDED_SHOW_MS - MOTION.exit.duration));
      timers.current.push(setTimeout(clearCall, ENDED_SHOW_MS));
    }
  }, []);

  // Descoberta: 404 (Node/Electron) ou `supported: false` = nada aparece. Repete quando o SSE reconecta.
  useEffect(() => {
    let alive = true;
    const discover = () => {
      api.calls().then((r) => {
        if (!alive) return;
        setInfo({ supported: r.supported, devices: r.devices, device: r.device });
        if (r.supported && r.current && r.current.state !== "ended") apply(r.current);
        // O servidor já não tem chamada (ex.: caiu a conexão): limpa a faixa que ficou presa.
        else if (r.supported && !r.current && callRef.current && callRef.current.state !== "ended") clearCall();
      }).catch(() => alive && setInfo((i) => (i.supported ? { ...i, supported: false } : i)));
    };
    discover();
    const onEvent = (e: Event) => {
      events.current++;
      apply((e as CustomEvent<Call>).detail);
    };
    window.addEventListener(CALL_EVENT, onEvent);
    window.addEventListener("inbox:agent-sync", discover);
    return () => {
      alive = false;
      clearTimers();
      window.removeEventListener(CALL_EVENT, onEvent);
      window.removeEventListener("inbox:agent-sync", discover);
    };
  }, [apply]);

  // Botões ficam desabilitados enquanto a requisição corre; erro HTTP vira aviso na própria faixa.
  const act = useCallback(async (run: () => Promise<Call | null>, block = true) => {
    if (block) setBusy(true);
    setError(null);
    try {
      const answer = await run();
      // A mesma que já está na tela (resposta velha descartada) não reaplica: não remexe prazos nem avisos.
      if (answer !== callRef.current) apply(answer);
    } catch (e) {
      const message = e instanceof Error ? e.message : "Não deu certo. Tente de novo.";
      setError(message);
      // 409: a chamada que bloqueia pode não estar na tela (evento perdido); busca para a faixa aparecer.
      api.calls().then((r) => {
        if (!r.current || r.current.state === "ended") return;
        apply(r.current);
        // `apply` limpa o erro: a recusa tem que continuar à vista.
        setError(message);
      }).catch(() => undefined);
    } finally {
      if (block) setBusy(false);
    }
  }, [apply]);

  // Pedidos de câmera e de vídeo não marcam `busy`: Encerrar e Mudo seguem valendo com um deles pendurado.
  const pending = useRef<{ key: string } | null>(null);
  const picture = useCallback((key: string, run: () => Promise<Call>) => {
    // Repetir o que ainda está no ar não faz nada; o contrário (ligar → desligar) vai.
    if (pending.current?.key === key) return;
    const mine = (pending.current = { key });
    const seen = events.current;
    void act(async () => {
      const answer = await run();
      // Chegou evento (ou saiu outro pedido) no meio: a tela já tem coisa mais nova que esta resposta.
      return events.current === seen && pending.current === mine ? answer : callRef.current;
    }, false).finally(() => {
      if (pending.current === mine) pending.current = null;
    });
  }, [act]);

  // ---- apertar para falar (ver ptt.ts)
  const [ptt, dispatch] = useReducer(pttReducer, PTT_OFF);
  const talkKey = pushToTalk?.key ?? "Space";
  const enabled = !!pushToTalk?.enabled;
  useEffect(() => dispatch({ type: "sync", call: callRef.current, enabled }), [call?.id, call?.state, enabled]);

  const queueMute = useMemo(
    () =>
      createMuteQueue(
        async (callId, muted) => {
          const updated = await api.muteCall(callId, muted);
          dispatch({ type: "sent", muted, ok: true });
          if (callRef.current?.id === updated.id) apply(updated);
        },
        // Antes de conectar a mídia o pedido pode não valer ainda: ele repete ao conectar.
        (muted) => {
          if (callRef.current?.state !== "active") return;
          dispatch({ type: "sent", muted, ok: false });
          setError(muted ? "Não consegui fechar o microfone." : "Não consegui abrir o microfone.");
        },
      ),
    [apply],
  );
  const muted = pttMuted(ptt);
  useEffect(() => {
    if (ptt.callId) queueMute(ptt.callId, muted);
  }, [ptt.callId, ptt.active, muted, queueMute]);

  useEffect(() => {
    if (!ptt.active) return;
    // Só a tecla que foi engolida na descida é engolida na subida (um Espaço digitado fica como está).
    let held = false;
    const swallow = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
    };
    const down = (e: KeyboardEvent) => {
      const what = pttKeyDown(e, talkKey, isTextField(e.target as HTMLInputElement | null));
      if (!what) return;
      swallow(e);
      held = true;
      if (what === "press") dispatch({ type: "press" });
    };
    const release = () => dispatch({ type: "release" });
    const up = (e: KeyboardEvent) => {
      if (e.code !== talkKey) return;
      if (held) swallow(e);
      held = false;
      release();
    };
    const hidden = () => document.hidden && release();
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    window.addEventListener("blur", release);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
      window.removeEventListener("blur", release);
      document.removeEventListener("visibilitychange", hidden);
      // Trocar a tecla no meio da fala fecha o microfone.
      release();
    };
  }, [ptt.active, talkKey]);
  const talk = useMemo(
    () => (ptt.callId === call?.id ? { key: talkKey, pressed: ptt.pressed, manual: ptt.manual, stuckOpen: ptt.stuckOpen } : null),
    [ptt, call?.id, talkKey],
  );

  const id = call?.id ?? "";
  // ---- a própria câmera
  const [cameras, setCameras] = useState<Camera[]>([]);
  // Relida quando a câmera abre: com ela ligada o servidor devolve a lista lida nesse momento.
  const cameraOn = call?.camera === "on";
  useEffect(() => {
    if (videoCalls && info.supported) api.cameras().then((r) => setCameras(r.cameras)).catch(() => undefined);
  }, [videoCalls, info.supported, id, cameraOn]);
  // A troca vale só para esta chamada; a preferência continua em Configurações.
  const [chosen, setChosen] = useState<{ call: string; camera: string } | null>(null);
  const picked = chosen?.call === id ? chosen.camera : null;
  const cameraId = currentCamera(cameras, picked, preferredCamera);
  const setCamera = useCallback((on: boolean) => {
    picture(on ? "on" : "off", () => api.setCallCamera(id, on, on ? (picked ?? undefined) : undefined));
  }, [picture, id, picked]);
  const [ignored, setIgnored] = useState<string | null>(null);
  // Um pedido novo, depois de o anterior sumir, volta a perguntar.
  if (ignored && call?.videoRequest !== "in") setIgnored(null);
  const videoAsked = videoCalls && call?.videoRequest === "in" && ignored !== id;
  // Estável: a lista e o cabeçalho só renderizam de novo quando o recurso ou a chamada em si mudam.
  const start = useCallback((jid: string, video?: boolean) => void act(() => api.startCall(jid, video)), [act]);
  return useMemo<CallController>(() => ({
    supported: info.supported, call, leaving, devices: info.devices, device: info.device, busy, error,
    start,
    accept: () => void act(() => api.acceptCall(id)),
    reject: (message) => void act(() => api.rejectCall(id, message)),
    hangup: () => void act(() => api.hangupCall(id)),
    toggleMute: () => (talk ? dispatch({ type: "toggleMute" }) : void act(() => api.muteCall(id, !callRef.current?.muted))),
    talk,
    pickDevice: (deviceId) => {
      setBusy(true);
      setError(null);
      api.setCallDevice(deviceId)
        .then((r) => setInfo((i) => ({ ...i, device: r.device })))
        .catch((e) => setError(e instanceof Error ? e.message : "Não consegui trocar o áudio."))
        .finally(() => setBusy(false));
    },
    videoCalls,
    cameras,
    cameraId,
    setCamera,
    pickCamera: (camera) => {
      setChosen({ call: id, camera });
      picture(`pick:${camera}`, () => api.setCallCamera(id, true, camera));
    },
    // Estas rotas não levam o id: o servidor volta à câmera das Configurações, e o seletor junto.
    askVideo: () => {
      setChosen(null);
      picture("ask", () => api.callVideo(id));
    },
    acceptVideo: () => {
      setChosen(null);
      picture("accept", () => api.callVideo(id, true));
    },
    videoAsked,
    ignoreVideo: () => setIgnored(id),
  }), [info, call, leaving, busy, error, act, id, start, talk, videoCalls, cameras, cameraId, setCamera, videoAsked, picture]);
}

/**
 * O controle com o foco sumiu da tela (pedido respondido, aviso fechado): o foco vai para o botão de câmera ou
 * o Mudo de `root`, em vez de cair no `body`.
 */
export function useKeepFocus(root: RefObject<HTMLElement | null>) {
  const held = useRef<Element | null>(null);
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const enter = (e: FocusEvent) => (held.current = e.target as Element);
    const leave = (e: FocusEvent) => {
      const left = e.target as Element;
      // Saiu por vontade de quem usa (o controle continua na tela): nada a devolver.
      if (!e.relatedTarget) queueMicrotask(() => left.isConnected && held.current === left && (held.current = null));
    };
    el.addEventListener("focusin", enter);
    el.addEventListener("focusout", leave);
    return () => {
      el.removeEventListener("focusin", enter);
      el.removeEventListener("focusout", leave);
    };
  }, [root]);
  useLayoutEffect(() => {
    if (!held.current || held.current.isConnected || document.activeElement !== document.body) return;
    held.current = null;
    root.current?.querySelector<HTMLElement>("[data-focus-home]")?.focus();
  });
}

/** O que a lista e o cabeçalho precisam saber para mostrar "Ligar". */
type CallAccess = { supported: boolean; connected: boolean; busy: boolean; video: boolean; start: (jid: string, video?: boolean) => void };
const CallAccessContext = createContext<CallAccess>({ supported: false, connected: false, busy: false, video: false, start: () => undefined });
export const CallAccessProvider = CallAccessContext.Provider;

export function useCallAccess(jid: string) {
  const a = useContext(CallAccessContext);
  return {
    canCall: canStartCall({ supported: a.supported, connected: a.connected, jid }),
    /** Já há chamada: o botão fica desabilitado em vez de sumir (a rota daria 409). */
    inCall: a.busy,
    video: a.video,
    start: () => a.start(jid),
    startVideo: () => a.start(jid, true),
  };
}

/** Ícone de telefone no cabeçalho da conversa. */
export function CallButton({ jid }: { jid: string }) {
  const { canCall, inCall, start } = useCallAccess(jid);
  if (!canCall) return null;
  const label = inCall ? "Já há uma chamada em andamento" : "Ligar (voz)";
  return (
    <button type="button" className="call-icon-btn" aria-label="Ligar (voz)" title={label} disabled={inCall} onClick={start}>
      <Phone size={18} aria-hidden />
    </button>
  );
}

/** Câmera no cabeçalho da conversa; só com a chamada de vídeo ligada nas Configurações. */
export function VideoCallButton({ jid }: { jid: string }) {
  const { canCall, inCall, video, startVideo } = useCallAccess(jid);
  if (!canCall || !video) return null;
  return (
    <button type="button" className="call-icon-btn" aria-label="Ligar com vídeo" title={inCall ? "Já há uma chamada em andamento" : "Ligar com vídeo"} disabled={inCall} onClick={startVideo}>
      <Video size={18} aria-hidden />
    </button>
  );
}

export function Elapsed({ startedAt }: { startedAt: number | null }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [startedAt]);
  return <span className="call-bar__timer">{formatElapsed(startedAt, now)}</span>;
}

/** Estado do apertar para falar (faixa e painel de vídeo). */
export function TalkBadge({ talk }: { talk: CallController["talk"] }) {
  // O foco é escutado só aqui, com o selo na tela: fora de chamada, entrar e sair de um campo não renderiza nada.
  const inField = useSyncExternalStore(onFocusChange, inTextField);
  if (!talk || (talk.manual && !talk.stuckOpen)) return null;
  // O cursor está num campo de texto e a tecla escolhida só digita ali.
  const typing = inField && !worksWhileTyping(talk.key);
  return (
    // Sem aria-live: anunciar a cada aperto falaria por cima de quem está na chamada.
    <span className={`call-bar__talk${talk.pressed || talk.stuckOpen ? " call-bar__talk--on" : ""}`} aria-live="off">
      {talk.stuckOpen ? <><Mic size={13} aria-hidden /> Microfone aberto</> : talk.pressed ? <><Mic size={13} aria-hidden /> Falando</> : typing ? "Clique fora do campo para falar" : `Segure ${keyLabel(talk.key)} para falar`}
    </span>
  );
}

/** Mudo: pílula com texto na faixa, botão redondo (`round`) no painel de vídeo. */
export function MuteButton({ ctl, round }: { ctl: CallController; round?: boolean }) {
  // Com apertar para falar o microfone vive fechado: o botão mostra só a trava manual.
  const locked = ctl.talk ? ctl.talk.manual : !!ctl.call?.muted;
  const label = locked ? "Mudo ligado" : "Mudo";
  const Icon = locked ? MicOff : Mic;
  return (
    <button type="button" data-focus-home="" className={round ? "call-round" : "call-pill call-pill--glass"} aria-pressed={locked} aria-label={round ? label : undefined} title={round ? label : undefined} disabled={ctl.busy} onClick={ctl.toggleMute}>
      <Icon size={round ? 20 : 15} aria-hidden />
      {!round && ` ${label}`}
    </button>
  );
}

/** Liga e desliga a própria câmera: pílula na faixa, botão redondo (`round`) no painel. */
export function CameraButton({ ctl, round }: { ctl: CallController; round?: boolean }) {
  const on = !!ctl.call && cameraLive(ctl.call);
  const label = on ? "Desligar câmera" : "Ligar câmera";
  const Icon = on ? Video : VideoOff;
  return (
    <button
      type="button"
      className={round ? "call-round" : "call-pill call-pill--glass"}
      data-off={on ? undefined : ""}
      data-focus-home=""
      aria-label={round ? label : undefined}
      title={round ? label : undefined}
      // O 2º clique de um duplo não desfaz o 1º.
      onClick={(e) => e.detail < 2 && ctl.setCamera(!on)}
    >
      <Icon size={round ? 20 : 15} aria-hidden />
      {!round && ` ${label}`}
    </button>
  );
}

/** A câmera não abriu ou parou: o motivo inteiro e como tentar de novo. */
export function CameraProblem({ ctl }: { ctl: CallController }) {
  const { call } = ctl;
  if (!ctl.videoCalls || call?.camera !== "unavailable") return null;
  // Conversa trancada com a pasta fechada chega sem `chatJid`: não dá para saber se é de vídeo.
  const retry = call.video ? () => ctl.setCamera(true) : call.chatJid ? ctl.askVideo : null;
  return (
    <div className="call-camera-problem" role="alert">
      <span>{call.cameraReason}</span>
      {retry && (
        <button type="button" className="call-pill" disabled={ctl.busy} onClick={retry}>Tentar de novo</button>
      )}
    </div>
  );
}

export function HangupButton({ ctl, round }: { ctl: CallController; round?: boolean }) {
  return (
    <button type="button" className={round ? "call-round call-round--end" : "call-pill call-pill--end"} aria-label={round ? "Encerrar" : undefined} title={round ? "Encerrar" : undefined} disabled={ctl.busy} onClick={ctl.hangup}>
      <PhoneOff size={round ? 20 : 15} aria-hidden />
      {!round && " Encerrar"}
    </button>
  );
}

/** Menu curto do "Mensagem": recusa e já manda o texto pronto. Esc fecha só o menu. */
function QuickRejectMenu({ onPick, onClose, disabled }: { onPick: (text: string) => void; onClose: () => void; disabled: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("button")?.focus();
    // A âncora inclui o botão "Mensagem": clicar nele fecha pelo próprio toggle, sem reabrir.
    const down = (e: MouseEvent) => !ref.current?.parentElement?.contains(e.target as Node) && onClose();
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        // O foco volta ao botão que abriu o menu, não cai no body.
        ref.current?.parentElement?.querySelector<HTMLButtonElement>("button[aria-haspopup]")?.focus();
        onClose();
        return;
      }
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      const items = [...(ref.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
      if (!step || !items.length) return;
      e.preventDefault();
      const at = items.indexOf(document.activeElement as HTMLButtonElement);
      items[(at + step + items.length) % items.length]?.focus();
    };
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("mousedown", down);
      document.removeEventListener("keydown", key, true);
    };
  }, [onClose]);
  return (
    <div className="call-bar__menu" role="menu" aria-label="Recusar com mensagem" ref={ref}>
      {QUICK_REJECT_MESSAGES.map((text) => (
        <button key={text} type="button" role="menuitem" disabled={disabled} onClick={() => onPick(text)}>{text}</button>
      ))}
    </div>
  );
}

/** Faixa no topo da janela. Empurra o app para baixo (grid), sem cobrir nada. */
export function CallBar({ ctl, onOpenChat, video, onShowVideo }: { ctl: CallController; onOpenChat: (jid: string) => void; video: boolean; onShowVideo: (() => void) | undefined }) {
  const { call } = ctl;
  if (!ctl.supported || !call) return null;
  return <CallStrip ctl={ctl} call={call} onOpenChat={onOpenChat} video={video && !!call.video} onShowVideo={onShowVideo} />;
}

/** A faixa em si, montada só enquanto há chamada: aparecer não troca nada, só a mudança de estado. */
function CallStrip({ ctl, call, onOpenChat, video, onShowVideo }: { ctl: CallController; call: Call; onOpenChat: (jid: string) => void; video: boolean; onShowVideo: (() => void) | undefined }) {
  const { busy, error } = ctl;
  const [menu, setMenu] = useState(false);
  const bar = useRef<HTMLElement>(null);
  useKeepFocus(bar);
  // Estável: o menu registra os listeners e foca o 1º item uma vez, não a cada render da faixa.
  const closeMenu = useCallback(() => setMenu(false), []);
  useEffect(() => setMenu(false), [call.id, call.state]);
  // Tocando → em chamada → encerrada: o conteúdo troca no lugar, a faixa não entra de novo.
  const who = usePulse<HTMLSpanElement>(call.state, SWAP_IN, MOTION.fast);
  const text = usePulse<HTMLSpanElement>(call.state, SWAP_IN, MOTION.fast);
  const actions = usePulse<HTMLSpanElement>(call.state, SWAP_IN, MOTION.fast);

  const label = callName(call);
  const incoming = call.state === "ringing";
  const ended = call.state === "ended";
  const dialing = call.state === "calling" || call.state === "connecting";
  // Vídeo (só com a opção): o que há para decidir ocupa uma linha própria, embaixo.
  const picture = ctl.videoCalls && !ended && !incoming;
  const asking = picture && call.videoRequest === "out";
  const problem = picture && call.camera === "unavailable";
  const notice = ctl.videoAsked || asking || problem;
  const canAsk = ctl.videoCalls && call.state === "active" && !call.video && !!call.chatJid && !call.camera && !call.videoRequest;
  // Com o painel recolhido, ou a conversa trancada, a câmera ligada se desliga por aqui.
  const cameraHere = picture && !asking && (!!call.video || cameraLive(call));
  const tone = incoming ? "incoming" : ended ? "ended" : "live";
  const name = (
    <button type="button" className="call-bar__name" onClick={() => onOpenChat(call.chatJid)} title="Abrir a conversa">{label}</button>
  );

  return (
    <section ref={bar} className={`call-bar call-bar--${tone}${notice ? " call-bar--notice" : ""}`} role="region" aria-label={video ? "Chamada de vídeo" : "Chamada de voz"} aria-live="polite" {...exitAttrs(ctl.leaving)}>
      <span ref={who} className={`call-bar__who${incoming ? " call-bar__who--ring" : ""}`}>
        {incoming ? <Avatar jid={call.chatJid} name={label} className="call-bar__avatar" /> : <span className={`call-bar__dot${dialing ? " call-bar__dot--pulse" : ""}`} aria-hidden />}
      </span>
      <span ref={text} className="call-bar__text">
        {incoming && <>{name} <span className="call-bar__muted">está ligando · chamada de {video ? "vídeo" : "voz"}</span></>}
        {call.state === "calling" && <>Chamando {name}…</>}
        {call.state === "connecting" && <>Conectando com {name}…</>}
        {call.state === "active" && <>Em chamada com {name}</>}
        {ended && <>{label} <span className="call-bar__muted">· {endReasonText(call.endReason)}</span></>}
      </span>
      {call.state === "active" && <Elapsed startedAt={call.startedAt} />}
      {call.state === "active" && <TalkBadge talk={ctl.talk} />}
      {error && <span className="call-bar__error" role="alert">{error}</span>}
      <span ref={actions} className="call-bar__actions">
        {incoming && (
          <>
            <button type="button" className="call-pill" disabled={busy} onClick={() => ctl.reject()}>Recusar</button>
            <span className="call-bar__menu-anchor">
              <button type="button" className="call-pill" disabled={busy} aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu((v) => !v)}>
                Mensagem
              </button>
              {menu && <QuickRejectMenu disabled={busy} onClose={closeMenu} onPick={(t) => { closeMenu(); ctl.reject(t); }} />}
            </span>
            <button type="button" className="call-pill call-pill--accept" disabled={busy} onClick={ctl.accept}>
              <Phone size={15} className="call-pill__ring" aria-hidden /> Atender
            </button>
          </>
        )}
        {dialing && (
          <>
            {onShowVideo && (
              <button type="button" className="call-pill call-pill--glass call-pill--video" onClick={onShowVideo}>
                <Video size={15} aria-hidden /> Ver vídeo
              </button>
            )}
            {cameraHere && <CameraButton ctl={ctl} />}
            <button type="button" className="call-pill call-pill--end" disabled={busy} onClick={ctl.hangup}>
              <PhoneOff size={15} aria-hidden /> Cancelar
            </button>
          </>
        )}
        {call.state === "active" && (
          <>
            {onShowVideo && (
              <button type="button" className="call-pill call-pill--glass call-pill--video" onClick={onShowVideo}>
                <Video size={15} aria-hidden /> Ver vídeo
              </button>
            )}
            {canAsk && (
              <button type="button" className="call-pill call-pill--glass" disabled={busy} onClick={ctl.askVideo}>
                <Video size={15} aria-hidden /> Pedir vídeo
              </button>
            )}
            {cameraHere && <CameraButton ctl={ctl} />}
            <MuteButton ctl={ctl} />
            {ctl.devices.length > 0 && (
              <label className="call-pill call-pill--glass call-pill--select">
                <span className="sr-only">Saída de áudio</span>
                <select value={ctl.device ?? ""} disabled={busy} onChange={(e) => ctl.pickDevice(e.target.value || null)}>
                  {/* Sempre presente: depois de escolher uma saída dá para voltar ao padrão. */}
                  <option value="">Padrão do sistema</option>
                  {ctl.devices.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
                </select>
                <ChevronDown size={13} aria-hidden />
              </label>
            )}
            <HangupButton ctl={ctl} />
          </>
        )}
      </span>
      {notice && (
        <div className="call-bar__notice">
          {ctl.videoAsked && (
            <>
              <span>Pedido de vídeo</span>
              <button type="button" className="call-pill call-pill--glass" disabled={busy} onClick={ctl.ignoreVideo}>Ignorar</button>
              <button type="button" className="call-pill call-pill--accept" disabled={busy} onClick={ctl.acceptVideo}>
                <Video size={15} aria-hidden /> Aceitar
              </button>
            </>
          )}
          {asking && (
            <>
              <span>Aguardando resposta do vídeo</span>
              <button type="button" className="call-pill call-pill--glass" onClick={() => ctl.setCamera(false)}>Cancelar pedido</button>
            </>
          )}
          <CameraProblem ctl={ctl} />
        </div>
      )}
    </section>
  );
}
