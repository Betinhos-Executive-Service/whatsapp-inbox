// Lógica pura das chamadas de voz (sem React): tipos do contrato, regras de estado e textos.
// Contrato: docs/features/chamadas-voz-video/contrato.md.

export type CallState = "ringing" | "calling" | "connecting" | "active" | "ended";
export type CallEndReason = "rejected" | "missed" | "hangup" | "remoteHangup" | "elsewhere" | "busy" | "failed";

export type Call = {
  id: string;
  peer: string;
  chatJid: string;
  /** `null` quando o contato não tem nome salvo: use `callName`. */
  name: string | null;
  direction: "in" | "out";
  state: CallState;
  muted: boolean;
  /** Epoch em ms de quando ficou `active`. */
  startedAt: number | null;
  endReason: CallEndReason | null;
  /** Chamada de vídeo: há imagem do outro lado (ausente na de voz). */
  video?: boolean;
  /** O outro lado está com a câmera desligada. */
  peerCameraOff?: boolean;
  /** A própria câmera; ausente = desligada. */
  camera?: "starting" | "on" | "unavailable";
  /** Texto pronto para a tela, só com `unavailable`. */
  cameraReason?: string;
  /** Pedido de vídeo esperando resposta: `in` do outro lado, `out` meu. */
  videoRequest?: "in" | "out";
};

export type Camera = { id: string; name: string };

/** A câmera está ligada ou abrindo. */
export const cameraLive = (call: Pick<Call, "camera">) => call.camera === "starting" || call.camera === "on";

/** A que o servidor usa: a escolhida nesta chamada, senão a das Configurações, senão a primeira. */
export function currentCamera(cameras: Camera[], chosen: string | null, preferred: string | null): string {
  return (cameras.find((c) => c.id === chosen) ?? cameras.find((c) => c.id === preferred) ?? cameras[0])?.id ?? "";
}

export type CallDevice = { id: string; name: string };

export type CallsInfo = { supported: boolean; current: Call | null; devices: CallDevice[]; device: string | null };

/** Quanto tempo a faixa mostra o motivo depois de `ended`. */
export const ENDED_SHOW_MS = 2000;

/** Textos prontos do botão "Mensagem" ao recusar. */
export const QUICK_REJECT_MESSAGES = [
  "Não posso atender agora, já te retorno.",
  "Estou em outra ligação, te chamo em seguida.",
  "Pode me mandar por mensagem?",
] as const;

const END_TEXT: Record<CallEndReason, string> = {
  rejected: "Chamada recusada",
  missed: "Não atendeu",
  hangup: "Chamada encerrada",
  remoteHangup: "Chamada encerrada",
  elsewhere: "Atendida em outro aparelho",
  busy: "Ocupado",
  failed: "Falha na conexão",
};

export function endReasonText(reason: CallEndReason | null): string {
  return reason ? END_TEXT[reason] : "Chamada encerrada";
}

const PHASE_RANK: Record<CallState, number> = { ringing: 0, calling: 0, connecting: 1, active: 2, ended: 3 };

/**
 * Aplica um evento `call` à chamada atual. A faixa é de uma chamada só: evento de outra chamada
 * (ex.: a segunda, recusada sozinha pelo servidor) não derruba a que está em andamento, e um
 * `ended` sem chamada na tela não abre faixa nova.
 */
export function applyCallEvent(current: Call | null, incoming: Call): Call | null {
  if (current && current.id !== incoming.id && current.state !== "ended") return current;
  if (!current && incoming.state === "ended") return null;
  // Resposta HTTP atrasada não desfaz o que o SSE já trouxe: a fase da mesma chamada só avança.
  if (current && current.id === incoming.id && PHASE_RANK[incoming.state] < PHASE_RANK[current.state]) return current;
  return incoming;
}

/** Nome do contato ou, sem ele, o número (de `peer`/`chatJid`, sem o `@...`). */
export function callName(call: Pick<Call, "name" | "peer" | "chatJid">): string {
  return call.name || (call.peer || call.chatJid).split(/[@:]/)[0] || "Contato";
}

/** mm:ss a partir de `startedAt`; passa de uma hora vira h:mm:ss. Nunca negativo. */
export function formatElapsed(startedAt: number | null, now: number): string {
  const total = startedAt === null ? 0 : Math.max(0, Math.floor((now - startedAt) / 1000));
  const s = total % 60;
  const m = Math.floor(total / 60) % 60;
  const h = Math.floor(total / 3600);
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

/** Só conversa individual com WhatsApp conectado e backend com o recurso. */
export function canStartCall(opts: { supported: boolean; connected: boolean; jid: string }): boolean {
  return opts.supported && opts.connected && !opts.jid.endsWith("@g.us");
}

