import type { CallHistoryPage } from "./call-history-state.ts";
import type { Call, CallsInfo } from "./call-state.ts";
import type { LockStatus } from "./lock-state.ts";

export type Status = "aberta" | "aguardando" | "resolvida";
export type Priority = "alta" | "media" | "baixa";
export type Classifier = "jev" | "deepseek";
export type DeepSeekModel = "deepseek-v4-pro" | "deepseek-flash";
export type ClaudeModel = "sonnet" | "opus" | "fable" | "haiku";
export type ClaudeEffort = "default" | "low" | "medium" | "high" | "xhigh" | "max";
export type ClaudeOptions = { backend: "plan" | "api"; effort: ClaudeEffort; contextMessages: number; messageChars: number };
export type Theme = "system" | "light" | "dark";
export type UiStyle = "classic" | "minimal" | "glass";
export type Accent = "blue" | "green" | "purple" | "orange" | "graphite";
export type TextSize = "small" | "normal" | "large";
export type Density = "comfortable" | "compact";
export type Corners = "rounded" | "square";
export type Thinking = "off" | "low" | "high" | "max";
export type DeepSeekTask = "draft" | "summary" | "classify";
export type DeepSeekOptions = {
  thinking: Thinking;
  contextMessages: number;
  messageChars: number;
} & Record<DeepSeekTask, { maxTokens: number; temperature: number }>;

export type MediaGroup = "visual" | "docs" | "links";
export type MediaFilter = { q?: string; from?: "me" | "them" };

/** Contato da agenda (nome salvo). */
export type Contact = { jid: string; name: string; phone: string };

export type Chat = {
  jid: string;
  name: string;
  phone: string | null;
  isGroup: boolean;
  /** Número salvo na agenda (nunca em grupo). */
  saved: boolean;
  lastAt: number;
  lastText: string | null;
  lastFromMe: boolean;
  unread: number;
  status: Status;
  label: string | null;
  labelSource: "manual" | "jev" | null;
  ai: { label: string; confidence: number; needsReply: number; urgent: number; priority: Priority | null; reason: string | null; at: number } | null;
  aiError: string | null;
  note: string | null;
  reminderAt: number | null;
  /** Tokens e custo estimado (US$) de toda a IA usada nesta conversa. */
  aiUsage: { calls: number; tokens: number; costUsd: number };
  /** Etiquetas extras escolhidas por você (a principal é `label`). */
  extraLabels: string[];
  pinnedAt: number | null;
  archived: boolean;
  /** Trancada com código: só vem com a pasta Trancadas aberta. */
  locked?: boolean;
  mutedUntil: number | null;
  snoozedUntil: number | null;
  /** Transcrição automática: null segue a opção global. */
  autoTranscribe: "on" | "off" | null;
  /** Tradução automática das recebidas: null segue a opção global. */
  autoTranslate: "on" | "off" | null;
  /** Idioma da conversa fixado (ISO 639-1); null = detectado nas últimas mensagens. */
  translateLang: string | null;
  /** Marcada como não lida (aqui ou no celular). */
  markedUnread: boolean;
  /** Mensagens temporárias: prazo em segundos; null = desligadas. */
  ephemeral: number | null;
  /** Mensagens fixadas que ainda valem, a mais recente primeiro. */
  pins: { id: string; until: number; text: string | null; fromMe: boolean }[];
  /** Resposta proposta por uma IA (Claude Code via MCP) à espera de você enviar, editar ou descartar. */
  pendingDraft: { text: string; hasMedia: boolean; source: string; createdAt: number } | null;
};

/** Conversas trancadas. `inUse`: mostra a entrada da pasta na lista (já há código, ou trancadas sem ele). */
export type LockedStatus = { defined: boolean; inUse: boolean; open: boolean; retryAfterMs: number | null };

export type PendingDraft = {
  text: string;
  quotedId: string | null;
  quoted: Message | null;
  media: { mimetype: string; fileName: string } | null;
  source: string;
  createdAt: number;
};

export type CallInfo = { video: boolean; outcome: "ringing" | "missed" | "rejected" | "connected" | "elsewhere" | "failed"; seconds: number | null; group: boolean; outgoing: boolean };
/** Conteúdo além do texto: enquete, localização, contato, evento, convite, ligação, prévia de link. */
export type Extra =
  | { type: "poll"; question: string; options: string[]; selectable: number }
  | { type: "location"; lat: number; lng: number; name: string | null; address: string | null; url: string | null; live: boolean }
  | { type: "event"; name: string; description: string | null; start: number | null; end: number | null; place: string | null; link: string | null; canceled: boolean }
  | { type: "invite"; groupJid: string; groupName: string | null; code: string; expiration: number | null; caption: string | null }
  | ({ type: "call" } & CallInfo);

export type PollResult = { options: { name: string; count: number; mine: boolean; voters: string[] }[]; voters: number };

export type UsageKind = "classificar" | "rascunho" | "resumo" | "traduzir";
export type UsageProvider = "jev" | "deepseek" | "local" | "claude";
export type AiUsageSummary = {
  sinceAt: number | null;
  usdBrl: number;
  totals: { calls: number; failures: number; inputTokens: number; outputTokens: number; cachedTokens: number; costUsd: number };
  byKind: { kind: UsageKind; calls: number; tokens: number; costUsd: number }[];
  byProvider: { provider: UsageProvider; calls: number; tokens: number; costUsd: number }[];
  byDay: { day: string; calls: number; costUsd: number }[];
  classification: {
    total: number;
    failures: number;
    avgConfidence: number | null;
    needsReplyShare: number | null;
    urgentShare: number | null;
    byLabel: { label: string; count: number; avgConfidence: number }[];
  };
  topChats: { jid: string; name: string; calls: number; costUsd: number }[];
  provider: UsageProvider | null;
  claude: { apiCalls: number; apiUsd: number; planCalls: number; planTokens: number; planEquivUsd: number };
};

/** Registro do servidor MCP deste app no Claude Code do PC. */
export type McpStatus = { claudeFound: boolean; registered: boolean; command: string | null; file: string };

export type AiStatus = {
  instructions: string;
  customInstructions: boolean;
  provider: "deepseek" | "claude";
  deepseek: { configured: boolean; fromEnv: boolean; model: DeepSeekModel; models: { id: DeepSeekModel; name: string; hint: string }[]; options: DeepSeekOptions; defaults: DeepSeekOptions };
  claude: { configured: boolean; planFound: boolean; apiConfigured: boolean; apiFromEnv: boolean; model: ClaudeModel; models: { id: ClaudeModel; name: string; hint: string }[]; folder: string; options: ClaudeOptions; defaults: ClaudeOptions };
  /** Janela de mensagens da classificação pelo Jev. */
  jev: { contextMessages: number };
  /** IA do resumo (conversa e áudio); "same" segue a do rascunho. */
  summary: { provider: "same" | "deepseek" | "claude"; deepseekModel: DeepSeekModel; claudeModel: ClaudeModel };
};
export type Summary = { resumo: string; pedido: string; proximoPasso: string };
/** Perfil da pessoa gerado pela IA a partir do histórico (at: quando; messages: quantas mensagens leu). */
export type Persona = {
  resumo: string;
  trabalho: string[];
  comportamento: string[];
  personalidade: string[];
  pagamento: string[];
  atencao: string[];
  at: number;
  messages: number;
};
/** Resumo organizado de uma mensagem de voz. */
export type AudioSummary = { assunto: string; pontos: string[]; tratativa: string; prioridade: "alta" | "media" | "baixa"; motivo: string };

export type Reminder = { id: number; chatJid: string; dueAt: number; text: string; firedAt: number | null };
export type QuickReply = { shortcut: string; text: string };

export type ChatPatch = {
  status?: Status;
  label?: string | null;
  extraLabels?: string[];
  pinned?: boolean;
  archived?: boolean;
  mutedUntil?: number | null;
  snoozedUntil?: number | null;
  autoTranscribe?: "on" | "off" | null;
  autoTranslate?: "on" | "off" | null;
  translateLang?: string | null;
  markedUnread?: boolean;
};

/** Mensagem achada na busca; `snippet` marca o termo entre \u0002 e \u0003. */
export type SearchHit = { chatJid: string; id: string; at: number; fromMe: boolean; snippet: string };

export type Message = {
  chatJid: string;
  id: string;
  fromMe: boolean;
  at: number;
  text: string;
  kind: string;
  media: { type: string; mimetype: string; fileName: string | null; size: number | null; seconds: number | null; ptt: boolean; /** Voz: forma de onda (64 amostras 0..100) quando o aparelho mandou. */ waveform: number[] | null; /** Id da mensagem-cabeçalho do álbum, quando a foto/vídeo veio num álbum. */ album: string | null } | null;
  /** Mensagem respondida (citação). */
  quoted: { id: string; text: string; fromMe: boolean; author: string | null } | null;
  /** Cartões de contato (mensagem de contato). */
  contacts: ContactCard[] | null;
  /** Apagada para todos. */
  deleted: boolean;
  /** Só na apagada para todos: o que ela dizia (vem do servidor; mensagens apagadas antes da v0.0.130 não têm). */
  original?: Pick<Message, "text" | "kind" | "media">;
  /** Autor em grupo (JID do participante), para abrir o perfil. */
  sender: string | null;
  /** Só nas enviadas: 1 pendente, 2 enviada, 3 entregue, 4 lida, 5 ouvida. */
  ack: number | null;
  editedAt: number | null;
  /** `name`: quem reagiu ("Você" nas minhas). */
  reactions: { emoji: string; fromMe: boolean; name: string }[];
  extra: Extra | null;
  /** Só em enquete: votos somados por opção. */
  poll: PollResult | null;
  /** Favoritada (estrela). */
  starred: boolean;
  /** 0 = normal, 1 = "Encaminhada", 2 = "Encaminhada muitas vezes". */
  forwarded: 0 | 1 | 2;
  /** Só no cliente: envio otimista ainda sem confirmação do servidor. */
  pending?: "sending" | "failed";
};

export type Receipt = { participant: string; name: string; deliveredAt: number | null; readAt: number | null; playedAt: number | null };
export type MessageInfo = { message: Message; receipts: Receipt[] };

/** Presença do contato vinda do servidor (evento SSE "presence"). */
export type Presence = { state: "composing" | "recording" | "available" | "unavailable" | null; lastSeen: number | null };

export type ContactCard = { name: string; phones: { number: string; wa: string | null }[] };

export type LinkPreview = { url: string; title: string; description: string | null; image: string | null; site: string };

/** Anexo saindo: conteúdo em base64 (a API só aceita JSON). */
export type OutgoingMedia = { fileName: string; mimetype: string; data: string; caption?: string; ptt?: boolean; seconds?: number; viewOnce?: boolean; quotedId?: string; /** Voz: 64 amostras 0..100. */ waveform?: number[]; /** Imagem já convertida em figurinha (WebP 512×512). */ sticker?: boolean; /** Foto e vídeo: pixels e miniatura JPEG em base64 (ver media-preview.ts). */ width?: number; height?: number; thumbnail?: string };

export type Participant = { jid: string; name: string; phone: string | null; admin: boolean; me: boolean };
export type Profile = {
  about: string | null;
  aboutAt: number | null;
  blocked: boolean;
  group: {
    subject: string;
    description: string | null;
    createdAt: number | null;
    size: number;
    participants: Participant[];
    meAdmin: boolean;
    /** Só admins mudam nome e descrição. */
    restrict: boolean;
    /** Ausente no servidor Node: a tela esconde a seção. */
    permissions?: GroupPermissions;
  } | null;
};
export type GroupWho = "all" | "admins";
export type GroupPermissions = { editInfo: GroupWho; sendMessages: GroupWho; addMembers: GroupWho; approval: boolean };
export type ParticipantAction = "add" | "remove" | "promote" | "demote";
export type ParticipantResult = { jid: string; ok: boolean; reason: string | null };

/** Foto de perfil servida pelo app (miniatura em cache; full = tamanho cheio). */
export const photoUrl = (jid: string, full = false, v = 0) =>
  `/api/photo/${encodeURIComponent(jid)}${full ? "?full=1" : v ? `?v=${v}` : ""}`;

/** `download=2`: a resposta fica um ano no cache com o nome do arquivo; o `=1` guardou nomes sem extensão. */
export const mediaUrl = (m: Message, download = false) =>
  `/api/media/${encodeURIComponent(m.chatJid)}/${encodeURIComponent(m.id)}${download ? "?download=2" : ""}`;
/** `waId`: ligada a uma etiqueta do WhatsApp Business (sincroniza com o celular). */
export type Label = { name: string; description: string; waId?: string | null };
export type Connection = {
  status: "iniciando" | "qr" | "conectado" | "reconectando" | "desconectado";
  qr: string | null;
  me: string | null;
  error: string | null;
  /** Conectado, mas o WhatsApp ainda entrega o que chegou enquanto o app esteve fora. */
  syncing?: boolean;
  /** Mensagens da fila offline recebidas até agora (ausente em servidor antigo). */
  received?: number;
  /** O código de pareamento por número deixou de valer por aviso do WhatsApp. */
  pairError?: string;
};
/** `key` é o `KeyboardEvent.code` da tecla. */
export type PushToTalk = { enabled: boolean; key: string };
export type Prefs = {
  notifyEnabled: boolean;
  notifySound: boolean;
  notifyPreview: boolean;
  quietStart: string | null;
  quietEnd: string | null;
  startWithWindows: boolean;
  startMinimized: boolean;
  theme: Theme;
  uiStyle: UiStyle;
  accent: Accent;
  textSize: TextSize;
  density: Density;
  corners: Corners;
  reduceMotion: boolean;
  sendTyping: boolean;
  useStatus: boolean;
  useLabels: boolean;
  useAiClassify: boolean;
  usePriority: boolean;
  usePersona: boolean;
  /** Ausente em servidor sem o recurso (Node/Electron): a tela esconde a opção. */
  pushToTalk?: PushToTalk;
  /** Chamada de vídeo (experimental). Ausente em servidor sem o recurso. */
  videoCalls?: boolean;
  /** Câmera escolhida (`null` = a primeira). Só tem uso onde `GET /api/calls/cameras` existe. */
  camera?: string | null;
};
export type AppState = {
  prefs: Prefs;
  connection: Connection;
  jev: { configured: boolean; fromEnv: boolean; autoClassify: boolean };
  /** Quem classifica de fato (já com o fallback aplicado) e se tem chave. */
  classifier: { provider: Classifier; configured: boolean; deepseekConfigured: boolean };
  /** Transcrição de áudio (Groq Whisper). */
  groq: { configured: boolean; fromEnv: boolean; autoTranscribe: boolean; autoSummarize: boolean };
  /** Tradução de mensagens: idioma padrão (ISO 639-1), opção geral e lista de idiomas aceitos com nomes em pt-BR. */
  /** Ausente no servidor Rust (app Tauri) enquanto ele não traduz: a UI esconde a tradução. */
  translate?: { lang: string; auto: boolean; languages: Record<string, string> };
  labels: Label[];
};

/** Erro da API: `status` é o HTTP; `retryAfterMs` vem com senha errada no bloqueio do app. */
export type ApiError = Error & { status?: number; retryAfterMs?: number };

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers: body === undefined ? undefined : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    // Servidor local fora do ar: o navegador só diz "Failed to fetch".
    throw new Error("Sem comunicação com o WhatsApp Inbox. Confira se o app está aberto e tente de novo.");
  }
  const data = await res.json().catch(() => null);
  if (!res.ok) throw Object.assign(new Error(data?.error ?? `Falha na comunicação com o app (${res.status}).`), { status: res.status, retryAfterMs: data?.retryAfterMs });
  return data as T;
}

const chatPath = (jid: string) => `/api/chats/${encodeURIComponent(jid)}`;

const callPath = (id: string) => `/api/calls/${encodeURIComponent(id)}`;

export const api = {
  state: () => request<AppState>("GET", "/api/state"),
  /** Chamadas de voz (só o servidor Rust): 404 no Node/Electron. */
  calls: () => request<CallsInfo>("GET", "/api/calls"),
  startCall: (jid: string, video = false) => request<Call>("POST", `${chatPath(jid)}/call`, video ? { video } : {}),
  /** Liga (ou troca, com `id`) e desliga a própria câmera. */
  setCallCamera: (callId: string, on: boolean, id?: string) => request<Call>("POST", `${callPath(callId)}/camera`, { on, ...(id && { id }) }),
  /** Pede vídeo numa chamada de voz; com `accept`, aceita o pedido do outro lado. */
  callVideo: (callId: string, accept = false) => request<Call>("POST", `${callPath(callId)}/video`, accept ? { accept } : {}),
  acceptCall: (id: string) => request<Call>("POST", `${callPath(id)}/accept`, {}),
  rejectCall: (id: string, message?: string) => request<Call>("POST", `${callPath(id)}/reject`, message ? { message } : {}),
  hangupCall: (id: string) => request<Call>("POST", `${callPath(id)}/hangup`, {}),
  muteCall: (id: string, muted: boolean) => request<Call>("POST", `${callPath(id)}/mute`, { muted }),
  /** Câmeras do aparelho (só o app Rust no PC: 404 sem o recurso). */
  cameras: () => request<{ cameras: { id: string; name: string }[] }>("GET", "/api/calls/cameras"),
  /** Ligações de todas as conversas, mais recentes primeiro (só o servidor Rust: 404 no Node). */
  callHistory: (missed = false, before?: string) =>
    request<CallHistoryPage>("GET", `/api/calls/history?${new URLSearchParams({ ...(missed && { missed: "1" }), ...(before && { before }) })}`),
  setCallDevice: (id: string | null) => request<{ device: string | null }>("POST", "/api/calls/device", { id }),
  /** Bloqueio do app (só o servidor Rust): 404 no Node/Electron. */
  lock: () => request<LockStatus>("GET", "/api/lock"),
  lockNow: () => request<LockStatus>("POST", "/api/lock/lock", {}),
  unlock: (password: string) => request<LockStatus>("POST", "/api/lock/unlock", { password }),
  lockActivity: () => request<LockStatus>("POST", "/api/lock/activity", {}),
  /** Define a senha; se já há uma, troca (exige a atual). */
  setLockPassword: (password: string, current: string) => request<LockStatus>("POST", "/api/lock/password", { password, current }),
  removeLockPassword: (current: string) => request<LockStatus>("POST", "/api/lock/remove", { current }),
  setAutoLock: (minutes: number) => request<LockStatus>("POST", "/api/lock/auto", { minutes }),
  /** Conversas trancadas (só o servidor Rust): 404 no Node/Electron. Fechar também devolve o estado. */
  locked: () => request<LockedStatus>("GET", "/api/locked"),
  lockedChats: () => request<Chat[]>("GET", "/api/locked/chats"),
  defineLockedCode: (code: string) => request<LockedStatus>("POST", "/api/locked/code", { code }),
  openLocked: (code: string) => request<LockedStatus>("POST", "/api/locked/open", { code }),
  closeLocked: () => request<LockedStatus>("POST", "/api/locked/close", {}),
  lockChat: (jid: string, locked: boolean) => request<{ locked: boolean }>("POST", `${chatPath(jid)}/lock`, { locked }),
  chats: () => request<Chat[]>("GET", "/api/chats"),
  messages: (jid: string, before?: number) =>
    request<Message[]>("GET", `${chatPath(jid)}/messages${before ? `?before=${before}` : ""}`),
  read: (jid: string) => request<Chat>("POST", `${chatPath(jid)}/read`, {}),
  /** Pede ao celular mensagens anteriores à mais antiga guardada; elas chegam depois, pelo histórico. */
  fetchOlder: (jid: string) => request<{ requested: boolean }>("POST", `${chatPath(jid)}/history`, {}),
  pendingDraft: (jid: string) => request<PendingDraft>("GET", `${chatPath(jid)}/pending-draft`),
  sendPendingDraft: (jid: string) => request<Chat>("POST", `${chatPath(jid)}/pending-draft/send`, {}),
  clearPendingDraft: (jid: string) => request<Chat>("DELETE", `${chatPath(jid)}/pending-draft`, {}),
  pendingDraftMediaUrl: (jid: string) => `${chatPath(jid)}/pending-draft/media`,
  send: (jid: string, text: string, opts: { quotedId?: string; quotedChat?: string; mentions?: string[]; mentionAll?: boolean; id?: string } = {}) =>
    request<Chat>("POST", `${chatPath(jid)}/send`, { text, ...opts }),
  sendLog: () => request<{ file: string; lines: string[] }>("GET", "/api/send-log"),
  sendPoll: (jid: string, poll: { question: string; options: string[]; multiple: boolean }) => request<Chat>("POST", `${chatPath(jid)}/poll`, poll),
  vote: (jid: string, id: string, options: string[]) => request<Message | null>("POST", `${chatPath(jid)}/vote`, { id, options }),
  sendLocation: (jid: string, place: { lat: number; lng: number; name?: string; address?: string }) => request<Chat>("POST", `${chatPath(jid)}/location`, place),
  sendSticker: (jid: string, from: { chatJid: string; id: string }) => request<Chat>("POST", `${chatPath(jid)}/sticker`, from),
  stickers: () => request<{ chatJid: string; id: string }[]>("GET", "/api/stickers"),
  star: (jid: string, id: string, starred: boolean) => request<{ message: Message | null; synced: boolean }>("POST", `${chatPath(jid)}/star`, { id, starred }),
  starred: () => request<Message[]>("GET", "/api/starred"),
  /** seconds null desafixa. */
  pin: (jid: string, id: string, seconds: number | null) => request<Chat>("POST", `${chatPath(jid)}/pin`, { id, seconds }),
  setEphemeral: (jid: string, seconds: number) => request<Chat>("POST", `${chatPath(jid)}/ephemeral`, { seconds }),
  setBlocked: (jid: string, blocked: boolean) => request<{ blocked: boolean }>("POST", `${chatPath(jid)}/block`, { blocked }),
  leaveGroup: (jid: string) => request<Chat>("POST", `${chatPath(jid)}/leave`, {}),
  /** synced=false: apagou só neste computador. */
  deleteChat: (jid: string) => request<{ synced: boolean }>("DELETE", chatPath(jid), {}),
  /** Conversa com um número (conferido no WhatsApp) ou com um contato/participante conhecido. */
  openChat: (target: { phone: string } | { jid: string }) => request<Chat>("POST", "/api/open-chat", target),
  contacts: () => request<Contact[]>("GET", "/api/contacts"),
  checkContact: (phone: string) => request<{ jid: string | null; savedName: string | null }>("GET", `/api/contacts/check?phone=${encodeURIComponent(phone)}`),
  /** Grava primeiro na conta do WhatsApp; se ela recusar, nada muda aqui. */
  saveContact: (input: { phone: string; firstName: string; lastName?: string }) => request<Contact>("POST", "/api/contacts", input),
  deleteContact: (jid: string) => request<void>("DELETE", `/api/contacts/${encodeURIComponent(jid)}`, {}),
  createGroup: (subject: string, participants: string[]) => request<Chat>("POST", "/api/groups", { subject, participants }),
  updateParticipants: (jid: string, action: ParticipantAction, participants: string[]) =>
    request<ParticipantResult[]>("POST", `${chatPath(jid)}/participants`, { action, participants }),
  updateGroupInfo: (jid: string, info: { subject?: string; description?: string }) => request<Chat>("POST", `${chatPath(jid)}/group-info`, info),
  /** Link de convite e permissões (só o servidor Rust). */
  inviteLink: (jid: string) => request<{ link: string }>("GET", `${chatPath(jid)}/invite-link`),
  resetInviteLink: (jid: string) => request<{ link: string }>("POST", `${chatPath(jid)}/invite-link/reset`, {}),
  setGroupSettings: (jid: string, settings: Partial<GroupPermissions>) => request<{ ok: true }>("POST", `${chatPath(jid)}/group-settings`, settings),
  /** Foto do grupo: JPEG em base64 (já redimensionado) ou remoção. */
  setGroupPhoto: (jid: string, data: string) => request<{ ok: true }>("POST", `${chatPath(jid)}/photo`, { data }),
  removeGroupPhoto: (jid: string) => request<{ ok: true }>("DELETE", `${chatPath(jid)}/photo`, {}),
  /** Busca na conversa pelo histórico inteiro (Ctrl+F): ids da mais recente para a mais antiga. */
  searchInChat: (jid: string, q: string) => request<{ id: string; at: number }[]>("GET", `${chatPath(jid)}/search?q=${encodeURIComponent(q)}`),
  /** Info da mensagem: entregue/lida/ouvida por quem (grupos). */
  messageInfo: (jid: string, id: string) => request<MessageInfo>("GET", `${chatPath(jid)}/info?id=${encodeURIComponent(id)}`),
  /** Link do export da conversa (.txt ou .zip com mídia), para baixar fora do app desktop. */
  exportUrl: (jid: string, withMedia: boolean) => `${chatPath(jid)}/export?media=${withMedia ? 1 : 0}`,
  acceptInvite: (jid: string, id: string) => request<Chat>("POST", `${chatPath(jid)}/accept-invite`, { id }),
  deleteMessage: (jid: string, id: string, mode: "everyone" | "me") =>
    request<{ chat: Chat; synced: boolean }>("POST", `${chatPath(jid)}/delete`, { id, mode }),
  participants: (jid: string) => request<Participant[]>("GET", `${chatPath(jid)}/participants`),
  profile: (jid: string) => request<Profile>("GET", `/api/profile/${encodeURIComponent(jid)}`),
  /** Emoji vazio tira a reação. */
  react: (jid: string, id: string, emoji: string) => request<Message>("POST", `${chatPath(jid)}/react`, { id, emoji }),
  editMessage: (jid: string, id: string, text: string) => request<Message>("POST", `${chatPath(jid)}/edit`, { id, text }),
  forward: (jid: string, id: string, to: string) => request<Chat>("POST", `${chatPath(jid)}/forward`, { id, to }),
  watch: (jid: string) => request<{ ok: true }>("POST", `${chatPath(jid)}/watch`, {}),
  typing: (jid: string, state: "composing" | "paused") => request<{ ok: true }>("POST", `${chatPath(jid)}/typing`, { state }),
  sendMedia: (jid: string, file: OutgoingMedia) => request<Chat>("POST", `${chatPath(jid)}/send-media`, file),
  /** Álbum: ≥ 2 fotos/vídeos numa bolha só no celular do destinatário; a citação vale para o álbum inteiro. */
  sendAlbum: (jid: string, files: OutgoingMedia[], quotedId?: string) => request<Chat>("POST", `${chatPath(jid)}/album`, { files, quotedId }),
  update: (jid: string, patch: ChatPatch & { note?: string | null }) => request<Chat>("PATCH", chatPath(jid), patch),
  sendContacts: (jid: string, contacts: { name: string; phone: string }[]) => request<Chat>("POST", `${chatPath(jid)}/send-contacts`, { contacts }),
  linkPreview: (url: string) => request<LinkPreview | null>("GET", `/api/link-preview?url=${encodeURIComponent(url)}`),
  search: (q: string) => request<SearchHit[]>("GET", `/api/search?q=${encodeURIComponent(q)}`),
  /** Da mensagem achada até a mais nova, para abrir a conversa nela. */
  messagesAround: (jid: string, id: string) => request<Message[]>("GET", `${chatPath(jid)}/messages?around=${encodeURIComponent(id)}`),
  reminders: (jid: string) => request<Reminder[]>("GET", `${chatPath(jid)}/reminders`),
  addReminder: (jid: string, dueAt: number, text: string) => request<Reminder>("POST", `${chatPath(jid)}/reminders`, { dueAt, text }),
  doneReminder: (id: number) => request<Chat>("POST", `/api/reminders/${id}/done`, {}),
  deleteReminder: (id: number) => request<Chat>("DELETE", `/api/reminders/${id}`, {}),
  ai: () => request<AiStatus>("GET", "/api/ai"),
  mcpStatus: () => request<McpStatus>("GET", "/api/mcp/status"),
  mcpRegister: () => request<McpStatus>("POST", "/api/mcp/register", {}),
  mcpUnregister: () => request<McpStatus>("POST", "/api/mcp/unregister", {}),
  setAiProvider: (provider: AiStatus["provider"]) => request<AiStatus>("PUT", "/api/ai/provider", { provider }),
  setDeepseekModel: (model: DeepSeekModel) => request<AiStatus>("PUT", "/api/ai/deepseek-model", { model }),
  setSummaryModel: (choice: Partial<AiStatus["summary"]>) => request<AiStatus>("PUT", "/api/ai/summary-model", choice),
  setClaudeModel: (model: ClaudeModel) => request<AiStatus>("PUT", "/api/ai/claude-model", { model }),
  /** null volta tudo ao padrão. */
  setClaudeOptions: (options: ClaudeOptions | null) => request<AiStatus>("PUT", "/api/ai/claude-options", { options }),
  setJevContext: (messages: number | null) => request<AiStatus>("PUT", "/api/ai/jev-context", { messages }),
  /** null volta tudo ao padrão. */
  setDeepseekOptions: (options: DeepSeekOptions | null) => request<AiStatus>("PUT", "/api/ai/deepseek-options", { options }),
  setAiInstructions: (text: string | null) => request<AiStatus>("PUT", "/api/ai/instructions", { text }),
  aiUsage: (days: number | null, provider: UsageProvider | null = null) =>
    request<AiUsageSummary>("GET", `/api/ai/usage?days=${days ?? "all"}${provider ? `&provider=${provider}` : ""}`),
  setAiUsageRate: (rate: number) => request<{ ok: true }>("PUT", "/api/ai/usage/rate", { rate }),
  draft: (jid: string, text?: string) => request<{ text: string }>("POST", `${chatPath(jid)}/draft`, text ? { text } : {}),
  summary: (jid: string) => request<Summary>("POST", `${chatPath(jid)}/summary`, {}),
  persona: (jid: string) => request<{ persona: Persona | null }>("GET", `${chatPath(jid)}/persona`),
  generatePersona: (jid: string) => request<{ persona: Persona }>("POST", `${chatPath(jid)}/persona`, {}),
  media: (jid: string, type: MediaGroup, before?: number, filter: MediaFilter = {}) => {
    const query = new URLSearchParams({ type });
    if (before) query.set("before", String(before));
    if (filter.q?.trim()) query.set("q", filter.q.trim());
    if (filter.from) query.set("from", filter.from);
    return request<Message[]>("GET", `${chatPath(jid)}/media?${query}`);
  },
  quickReplies: () => request<QuickReply[]>("GET", "/api/quick-replies"),
  saveQuickReplies: (list: QuickReply[]) => request<QuickReply[]>("PUT", "/api/quick-replies", list),
  importQuickReplies: () =>
    request<{ list: QuickReply[]; added: number; updated: number; found: number }>("POST", "/api/quick-replies/import", {}),
  cachedTranscript: (jid: string, id: string) =>
    request<{ text: string | null; summary: AudioSummary | null }>("GET", `/api/transcribe/${encodeURIComponent(jid)}/${encodeURIComponent(id)}`),
  summarizeAudio: (jid: string, id: string, force = false) =>
    request<{ summary: AudioSummary }>("POST", `/api/transcribe/${encodeURIComponent(jid)}/${encodeURIComponent(id)}/summary`, force ? { force } : {}),
  /** Tradução da mensagem recebida (só do cache); null se não houve ou não precisou. */
  cachedTranslations: (jid: string) => request<Record<string, { from: string; text: string }>>("GET", `/api/translations/${encodeURIComponent(jid)}`),
  /** Botão "Traduzir": traduz agora uma recebida (grava no cache e chega também pelo evento "translation"). */
  translateMessage: (jid: string, id: string) => request<{ from: string; text: string }>("POST", `/api/translations/${encodeURIComponent(jid)}/${encodeURIComponent(id)}`, {}),
  /** Idioma da conversa: o fixado (`fixed`) ou o detectado nas últimas recebidas (ou o padrão). */
  chatLanguage: (jid: string) => request<{ lang: string; fixed: boolean }>("GET", `/api/chat-language/${encodeURIComponent(jid)}`),
  /** Traduz o texto do campo de mensagem para o idioma da conversa. */
  translate: (jid: string, text: string) => request<{ to: string; text: string }>("POST", "/api/translate", { jid, text }),
  transcribeRecording: (data: string, mimetype: string) => request<{ text: string }>("POST", "/api/transcribe-recording", { data, mimetype }),
  transcribe: (jid: string, id: string) =>
    request<{ text: string }>("POST", `/api/transcribe/${encodeURIComponent(jid)}/${encodeURIComponent(id)}`, {}),
  classify: (jid: string) => request<Chat>("POST", `${chatPath(jid)}/classify`, {}),
  saveLabels: (labels: Label[]) => request<Label[]>("PUT", "/api/labels", labels),
  importLabels: () => request<{ labels: Label[]; found: number; created: number; skipped: number }>("POST", "/api/labels/import", {}),
  saveSettings: (s: { jevApiKey?: string | null; deepseekApiKey?: string | null; groqApiKey?: string | null; anthropicApiKey?: string | null; autoTranscribe?: boolean; translateLang?: string; autoTranslate?: boolean; autoSummarize?: boolean; autoClassify?: boolean; classifyProvider?: Classifier; prefs?: Partial<Prefs> }) =>
    request<AppState>("PUT", "/api/settings", s),
  logout: () => request<AppState>("POST", "/api/logout", {}),
  reconnect: () => request<AppState>("POST", "/api/reconnect", {}),
  /** Conectar por número (só o servidor Rust): 404 no Node/Electron. */
  pairSupported: () => request<{ supported: boolean }>("GET", "/api/pair-code"),
  pairCode: (phone: string) => request<{ code: string; expiresIn: number }>("POST", "/api/pair-code", { phone }),
  cancelPairCode: () => request<null>("DELETE", "/api/pair-code", {}),
  reset: (reconnect: boolean) => request<AppState>("POST", "/api/reset", { reconnect }),
};
