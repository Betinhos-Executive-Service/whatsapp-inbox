// Chamadas de voz na interface: hook de estado, faixa no topo e botões de "Ligar".
// Só aparece quando o servidor anuncia o recurso (`GET /api/calls`); Node/Electron não tem (cenário 9).
import { ChevronDown, Mic, MicOff, Phone, PhoneOff, Video } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore } from "react";
import { api, type PushToTalk } from "./api.ts";
import { Avatar } from "./avatar.tsx";
import { exitAttrs } from "./exit.tsx";
import { MOTION, motionOff, SWAP_IN, usePulse } from "./motion.ts";
import {
  applyCallEvent, callName, canStartCall, ENDED_SHOW_MS, endReasonText, formatElapsed, QUICK_REJECT_MESSAGES,
  type Call, type CallDevice, type CallsInfo,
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
  start: (jid: string) => void;
  accept: () => void;
  reject: (message?: string) => void;
  hangup: () => void;
  toggleMute: () => void;
  /** Apertar para falar valendo nesta chamada; `null` = microfone como sempre. */
  talk: { key: string; pressed: boolean; manual: boolean; stuckOpen: boolean } | null;
  pickDevice: (id: string | null) => void;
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

export function useCalls(pushToTalk?: PushToTalk): CallController {
  const [info, setInfo] = useState<Omit<CallsInfo, "current">>({ supported: false, devices: [], device: null });
  const [call, setCall] = useState<Call | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const callRef = useRef<Call | null>(null);
  callRef.current = call;
  const timers = useRef<ReturnType<typeof setTimeout>[]>([]);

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
    const onEvent = (e: Event) => apply((e as CustomEvent<Call>).detail);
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
  const act = useCallback(async (run: () => Promise<Call | null>) => {
    setBusy(true);
    setError(null);
    try {
      apply(await run());
    } catch (e) {
      setError(e instanceof Error ? e.message : "Não deu certo. Tente de novo.");
      // 409: a chamada que bloqueia pode não estar na tela (evento perdido); busca para a faixa aparecer.
      api.calls().then((r) => r.current && r.current.state !== "ended" && apply(r.current)).catch(() => undefined);
    } finally {
      setBusy(false);
    }
  }, [apply]);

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
  // Estável: a lista e o cabeçalho só renderizam de novo quando o recurso ou a chamada em si mudam.
  const start = useCallback((jid: string) => void act(() => api.startCall(jid)), [act]);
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
  }), [info, call, leaving, busy, error, act, id, start, talk]);
}

/** O que a lista e o cabeçalho precisam saber para mostrar "Ligar". */
type CallAccess = { supported: boolean; connected: boolean; busy: boolean; start: (jid: string) => void };
const CallAccessContext = createContext<CallAccess>({ supported: false, connected: false, busy: false, start: () => undefined });
export const CallAccessProvider = CallAccessContext.Provider;

export function useCallAccess(jid: string) {
  const a = useContext(CallAccessContext);
  return {
    canCall: canStartCall({ supported: a.supported, connected: a.connected, jid }),
    /** Já há chamada: o botão fica desabilitado em vez de sumir (a rota daria 409). */
    inCall: a.busy,
    start: () => a.start(jid),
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
    <button type="button" className={round ? "call-round" : "call-pill call-pill--glass"} aria-pressed={locked} aria-label={round ? label : undefined} title={round ? label : undefined} disabled={ctl.busy} onClick={ctl.toggleMute}>
      <Icon size={round ? 20 : 15} aria-hidden />
      {!round && ` ${label}`}
    </button>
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
  const tone = incoming ? "incoming" : ended ? "ended" : "live";
  const name = (
    <button type="button" className="call-bar__name" onClick={() => onOpenChat(call.chatJid)} title="Abrir a conversa">{label}</button>
  );

  return (
    <section className={`call-bar call-bar--${tone}`} role="region" aria-label={video ? "Chamada de vídeo" : "Chamada de voz"} aria-live="polite" {...exitAttrs(ctl.leaving)}>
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
          <button type="button" className="call-pill call-pill--end" disabled={busy} onClick={ctl.hangup}>
            <PhoneOff size={15} aria-hidden /> Cancelar
          </button>
        )}
        {call.state === "active" && (
          <>
            {onShowVideo && (
              <button type="button" className="call-pill call-pill--glass call-pill--video" onClick={onShowVideo}>
                <Video size={15} aria-hidden /> Ver vídeo
              </button>
            )}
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
    </section>
  );
}
