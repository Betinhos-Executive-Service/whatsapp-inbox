import { EventEmitter } from "node:events";
import { rm } from "node:fs/promises";
import makeWASocket, {
  Browsers,
  DisconnectReason,
  fetchLatestBaileysVersion,
  fetchLatestWaWebVersion,
  generateWAMessageContent,
  generateWAMessageFromContent,
  getContentType,
  isJidGroup,
  isLidUser,
  isPnUser,
  jidNormalizedUser,
  makeCacheableSignalKeyStore,
  normalizeMessageContent,
  proto,
  S_WHATSAPP_NET,
  useMultiFileAuthState,
  type BaileysEventMap,
  type GroupMetadata,
  type SignalDataSet,
  type WACallEvent,
  type WAMessage,
  type WASocket,
} from "@whiskeysockets/baileys";
import { presenceOf, type Presence } from "./presence.ts";
import { albumParentId, type MediaRef } from "./text.ts";
import { albumCounts } from "./media.ts";
import pino from "pino";
import QRCode from "qrcode";
import { type Chat, type ChatHead, type IncomingMessage, type Message, type MessageKeyRef, type QuotedRef, type Store, WAITING_TEXT } from "./db.ts";
import type { DeliveryEntry } from "./delivery-log.ts";
import { caseSafeAppStateKeys } from "./app-state-keys.ts";
import { latestVersion, newest, parseVersion, type WaVersion } from "./wa-version.ts";
import { connectionErrorText, OFFLINE_TIMEOUT, sendErrorText, streamErrorDetail, VERSION_REJECTED } from "./connection-errors.ts";

/** Ler a sessão e consultar a versão leva segundos; passou disso, a tentativa recomeça. */
const PRE_SOCKET_LIMIT_MS = 30_000;
/** Envio feito durante uma reconexão espera a conexão voltar por até este tempo. */
const RECONNECT_WAIT_MS = 60_000;
import { buildVcard, extractContacts } from "./contacts.ts";
import { arrivalAt, chronological, isLiveArrival } from "./history.ts";
import { sendPreview } from "./link-preview.ts";
import { decryptVote, encryptVote, optionsFromHashes } from "./poll.ts";
import {
  callText,
  ephemeralChange,
  ephemeralLabel,
  editedText,
  extractAction,
  extractContext,
  extractExtra,
  extractMedia,
  extractPin,
  extractText,
  revokedId,
  sentChangeError,
  VIEW_ONCE_LABEL,
  viewOnceText,
  viewOnceWrapper,
  type Action,
  type CallInfo,
  type Extra,
  type PinAction,
} from "./text.ts";

export type ConnectionStatus = "iniciando" | "qr" | "conectado" | "reconectando" | "desconectado";
/**
 * `syncing`: conectado, mas o WhatsApp ainda entrega o que chegou enquanto o app esteve fora.
 * `received`: mensagens dessa fila desde que a conexão abriu (atualizado no máximo uma vez por segundo).
 */
export type ConnectionState = { status: ConnectionStatus; qr: string | null; me: string | null; error: string | null; syncing?: boolean; received?: number };

/** Teto de segurança da fila offline: sem aviso de fim nem pausa, "Atualizando" some mesmo assim. */
/** Validade do cache de grupo para o "@" e para o envio (o envio aceita mais, pois os eventos de grupo o limpam). */
const GROUP_TTL_MS = 5 * 60_000;
const SEND_GROUP_TTL_MS = 30 * 60_000;
const SYNC_MAX_MS = 90_000;
/** Fila offline sem mensagem nova por este tempo acabou (o aviso de fim do WhatsApp quase nunca vem). */
const SYNC_IDLE_MS = 5_000;
/** Durante a fila: solta o que o Baileys retém, publica a contagem e confere a pausa neste intervalo. */
const SYNC_TICK_MS = 1_000;

/** Mensagem com até 2 min de idade conta como "ao vivo" (ver `isLiveArrival`): mexe em não lidas e status. */
const LIVE_WINDOW_MS = 2 * 60 * 1000;
/**
 * Fatia do lote do `messages.upsert`: até 200 mensagens ou 50 ms por transação (o que vier antes; num computador
 * lento ou ocupado a fatia encolhe). Entre uma fatia e outra o servidor atende outros pedidos.
 */
export const UPSERT_SLICE = 200;
const UPSERT_SLICE_MS = 50;
/** Eventos do socket que não esperam o lote em andamento: conexão e credenciais (não leem mensagens) e presença (só repassa). */
const UNORDERED_EVENTS = new Set<keyof BaileysEventMap>(["connection.update", "creds.update", "presence.update"]);
/**
 * Eco de um envio deste aparelho (`emitOwnEvents` emite como "append"): só o envio local sai com status
 * PENDING; o que vem decifrado do servidor, inclusive o que eu mandei pelo celular com o app fechado, chega
 * como SERVER_ACK e faz parte da fila. Na dúvida conta: contar a mais só adia o fim, contar a menos o adiantaria.
 */
const sentHere = (m: WAMessage) => !!m.key?.fromMe && m.status === proto.WebMessageInfo.Status.PENDING;
/** A agenda é pedida de novo a cada 6 h: nomes salvos no celular depois chegam sozinhos. */
const CONTACTS_RESYNC_MS = 6 * 60 * 60 * 1000;
/** Tempo máximo esperando o celular subir de novo uma mídia expirada. */
const REUPLOAD_WAIT = 30_000;
/** Mensagens antigas pedidas ao celular por vez (o WhatsApp Web pede 50). */
const HISTORY_PAGE = 50;
/**
 * O Baileys descarta as respostas rápidas do WhatsApp Business ("unprocessable update"), mas avisa no
 * log de debug. O logger fica mudo e só repassa essas ações a quem estiver ouvindo.
 */
type QuickReplySync = { id: string; shortcut: string; text: string; deleted: boolean };
const quickReplyListeners = new Set<(q: QuickReplySync) => void>();
/** Passos do Baileys para recuperar mensagem que não decifrou (pedido de reenvio, sessão refeita, pedido ao celular). */
const RECOVERY_LOG = /retry receipt|recreating session|placeholder resend|PDO message without response|retry limit|Failed to send retry/;
const RECOVERY_FIELDS = ["msgId", "fromJid", "sessionJid", "participant", "retryCount", "reason", "requestId", "err", "error"] as const;
const recoveryListeners = new Set<(line: string) => void>();
const logger = pino({
  level: "debug",
  hooks: {
    logMethod(args) {
      const text = [args[0], args[1]].find((a): a is string => typeof a === "string") ?? "";
      if (recoveryListeners.size && RECOVERY_LOG.test(text)) {
        const o = { ...(typeof args[0] === "object" && args[0] ? args[0] : {}) } as Record<string, unknown>;
        // "sent retry receipt" traz o id só em msgAttrs; erros viram a mensagem, não "[object Object]".
        o.msgId ??= (o.msgAttrs as { id?: string } | undefined)?.id ?? (o.messageKey as { id?: string } | undefined)?.id;
        const detail = RECOVERY_FIELDS.filter((k) => o[k] != null)
          .map((k) => `${k}=${o[k] instanceof Error ? (o[k] as Error).message : String(o[k])}`)
          .join(" ");
        const line = `baileys: ${text}${detail ? ` (${detail})` : ""}`;
        recoveryListeners.forEach((fn) => fn(line));
      }
      const m = (args[0] as { syncAction?: { syncAction?: { value?: { quickReplyAction?: { shortcut?: string | null; message?: string | null; deleted?: boolean | null } } }; index?: string[] } })?.syncAction;
      const q = m?.syncAction?.value?.quickReplyAction;
      if (q && quickReplyListeners.size) {
        const item = { id: String(m?.index?.[1] ?? q.shortcut ?? ""), shortcut: q.shortcut ?? "", text: q.message ?? "", deleted: !!q.deleted };
        quickReplyListeners.forEach((fn) => fn(item));
      }
    },
  },
});
/** Quanto esperar o ack do servidor antes de tratar o envio como não feito. */
const ACK_TIMEOUT_MS = 20_000;
/** Por quanto tempo uma mensagem não confirmada ainda pode voltar se o ack chegar atrasado. */
const ABANDONED_TTL_MS = 10 * 60_000;
/** Status "chegou ao servidor" (um tique), o mesmo número do WhatsApp. */
const SERVER_ACK = proto.WebMessageInfo.Status.SERVER_ACK;
/** Status "lida" (tique azul); no recibo de outro aparelho meu ("read-self") quer dizer que li lá. */
const READ = proto.WebMessageInfo.Status.READ;
/** Erros do ack em texto para a pessoa; os demais ficam só com o código. */
const ackError = (code: string): string =>
  code === "463"
    ? "O WhatsApp bloqueou o envio para este número (conta restrita para iniciar conversas)."
    : code === "479"
      ? "O WhatsApp recusou a mensagem (sessão do aparelho desatualizada). Tente de novo em instantes."
      : `O WhatsApp recusou a mensagem (erro ${code}).`;
/** "Silenciar sempre" no app: a maior data possível (a mesma da tela). */
const MUTE_FOREVER = 8_640_000_000_000_000;
/** Fim do silêncio vindo do celular: null/0 = não silenciada; -1 = sempre. */
const mutedUntilOf = (raw: number | { toNumber(): number } | null | undefined): number | null => {
  const end = raw == null ? 0 : typeof raw === "object" ? raw.toNumber() : Number(raw);
  return !end ? null : end < 0 ? MUTE_FOREVER : end;
};

/** Conversas individuais e grupos; status, listas e canais ficam de fora. */
function isConversation(jid: string | null | undefined): jid is string {
  return !!jid && (isPnUser(jid) || isLidUser(jid) || isJidGroup(jid)) === true;
}

/** `viewOnce`: visualização única (só foto, vídeo e voz); o destinatário abre uma vez e a mídia some. */
export type OutgoingFile = { body: Buffer; mimetype: string; fileName: string; caption?: string; ptt?: boolean; seconds?: number; sticker?: boolean; viewOnce?: boolean; /** Voz: 64 amostras 0..100 (o Baileys só calcula com audio-decode, que não está instalado). */ waveform?: number[]; /** Foto e vídeo: pixels e miniatura JPEG gerados pela tela (sem jimp/sharp o Baileys não gera). */ width?: number; height?: number; thumbnail?: Buffer };
/** Resposta a uma mensagem (citação), menções com @ e, ao encaminhar, o score para o selo "Encaminhada". */
export type SendOptions = {
  quoted?: MessageKeyRef | null;
  mentions?: string[];
  mentionAll?: boolean;
  forwardingScore?: number;
  /** Id escolhido por quem envia: "Reenviar" usa o mesmo, e o WhatsApp não duplica a mensagem. */
  id?: string;
};

/** `contextInfo` do selo "Encaminhada" (o Baileys mescla no conteúdo da mensagem). */
function forwardedContext(opts: SendOptions) {
  return opts.forwardingScore ? { contextInfo: { isForwarded: true, forwardingScore: opts.forwardingScore } } : {};
}

export type Participant = { jid: string; name: string; phone: string | null; admin: boolean; me: boolean };
export type Profile = {
  about: string | null;
  aboutAt: number | null;
  /** Contato bloqueado por este número. */
  blocked: boolean;
  group: {
    subject: string;
    description: string | null;
    createdAt: number | null;
    size: number;
    participants: Participant[];
    /** Sou admin: posso adicionar, remover e promover. */
    meAdmin: boolean;
    /** Só admins mudam nome e descrição. */
    restrict: boolean;
  } | null;
};

/** Ação em participantes do grupo e o resultado de cada um (o WhatsApp pode recusar alguns). */
export type ParticipantAction = "add" | "remove" | "promote" | "demote";
export type ParticipantResult = { jid: string; ok: boolean; reason: string | null };

const PARTICIPANT_ERRORS: Record<string, string> = {
  "401": "sem permissão de admin",
  "403": "a privacidade da pessoa não deixa adicionar; mande o link de convite",
  "404": "número sem WhatsApp",
  "408": "saiu do grupo há pouco; mande o link de convite",
  "409": "já está no grupo",
  "500": "o grupo está cheio",
};

/** Avisos de grupo (messageStubType) que aparecem na conversa. */
const STUB = { CREATE: 20, SUBJECT: 21, ICON: 22, DESCRIPTION: 24, RESTRICT: 25, ANNOUNCE: 26, ADD: 27, REMOVE: 28, PROMOTE: 29, DEMOTE: 30, INVITE: 31, LEAVE: 32, MISSED_VOICE: 40, MISSED_VIDEO: 41, MISSED_GROUP_VOICE: 45, MISSED_GROUP_VIDEO: 46, JOIN_REQUEST: 71, EPHEMERAL: 72 } as const;

const joinNames = (names: string[]) => (names.length <= 1 ? (names[0] ?? "alguém") : `${names.slice(0, -1).join(", ")} e ${names[names.length - 1]}`);
const timestamp = (m: { messageTimestamp?: unknown }) => arrivalAt(m.messageTimestamp);

/** Aplica `fn` a cada item; o que falhar fica no log e não interrompe os demais (lote do histórico). */
function eachSafe<T>(what: string, list: Iterable<T>, fn: (item: T) => void) {
  for (const item of list) {
    try {
      fn(item);
    } catch (error) {
      process.stderr.write(`[whatsapp] ${what} do histórico não foi gravado(a): ${error instanceof Error ? error.message : error}\n`);
    }
  }
}

/** Em grupo, o texto salvo começa com "Autor: "; na citação vai só o conteúdo. */
function quoteText(ref: MessageKeyRef): string {
  if (!ref.participant || ref.fromMe) return ref.text;
  const i = ref.text.indexOf(": ");
  return i > 0 && i <= 60 ? ref.text.slice(i + 2) : ref.text;
}

/**
 * Mensagem mínima para a citação: chave + texto.
 * - Mesma conversa: a chave usa o jid de destino. Com o `rawJid` em LID e o envio para o número,
 *   o Baileys gravava `contextInfo.remoteJid` e o WhatsApp do outro lado tratava como citação de
 *   outra conversa, sem mostrar a mensagem citada.
 * - Sua mensagem em grupo com LID: o autor citado vai como o seu LID (o Baileys usaria o número).
 */
export function quotedOption(jid: string, ref: MessageKeyRef | null | undefined): { quoted: WAMessage } | undefined {
  if (!ref) return undefined;
  const remoteJid = ref.chatJid === jid ? jid : ref.rawJid;
  const myLid = ref.fromMe && ref.participant?.endsWith("@lid") ? ref.participant : null;
  return {
    quoted: {
      key: { remoteJid, id: ref.id, fromMe: myLid ? false : ref.fromMe, ...(ref.participant ? { participant: ref.participant } : {}) },
      message: { conversation: quoteText(ref) },
    },
  };
}

export class WhatsApp extends EventEmitter<{
  connection: [ConnectionState];
  /** `offline`: veio da fila acumulada enquanto o app estava fechado; conta como não lida, mas não avisa. */
  /** `before`: a conversa como estava antes desta mensagem (null = não existia); decide a IA da fila offline. */
  message: [{ message: Message; chat: Chat; live: boolean; offline?: boolean; filled?: boolean; before?: ChatHead | null }];
  /** Mensagem existente mudou: apagada para todos, editada, reação ou status de entrega. */
  update: [{ message: Message; chat: Chat }];
  chat: [Chat];
  /** Conversa lida em outro aparelho da conta (o celular): a tela zera o contador e o app tira a notificação. */
  read: [Chat];
  /** Contato digitando, gravando áudio, online ou offline (com "visto por último" quando ele deixa ver); null = parou. */
  presence: [{ jid: string } & Presence];
  /** Mensagem que o WhatsApp não confirmou saiu da conversa (a tela tira a bolha). */
  remove: [{ chatJid: string; id: string; chat: Chat }];
  /** Resultado de cada tentativa de envio (texto, anexo, enquete…), confirmado ou não, para o log. */
  delivery: [DeliveryEntry];
  /** Linha do log de conexão: quedas, reconexões, fila offline, histórico e mensagens que não decifraram. */
  diag: [string];
  reload: [];
}> {
  state: ConnectionState = { status: "iniciando", qr: null, me: null, error: null };
  /** Mensagens da fila offline (upsert "append") desde que a conexão abriu; vai para `received` a cada tique. */
  private offlineCount = 0;
  private openedAt = 0;
  /** Última mensagem da fila (ou a abertura, se nenhuma chegou): base do fim por inatividade. */
  private lastOfflineAt = 0;
  /** Prazos da fila offline; os testes encurtam. */
  syncIdleMs = SYNC_IDLE_MS;
  syncMaxMs = SYNC_MAX_MS;
  syncTickMs = SYNC_TICK_MS;

  /** Vai para o arquivo de log de conexão (o stderr se perde no app desktop) e para o stderr. */
  private diag(line: string) {
    process.stderr.write(`[whatsapp] ${line}\n`);
    this.emit("diag", line);
  }
  /** Envios à espera do ack do servidor, por id: resolve no ack bom, rejeita no ack com erro ou na queda. */
  private pendingAcks = new Map<string, { chatJid: string; resolve: () => void; reject: (e: Error) => void }>();
  /** Enviadas sem confirmação a tempo (já fora da conversa): se o ack chegar atrasado, voltam para a tela. */
  private abandoned = new Map<string, WAMessage>();
  /** Espera pelo ack do servidor; os testes encurtam. */
  ackTimeoutMs = ACK_TIMEOUT_MS;
  private sock: WASocket | null = null;
  /** Arquivar/desarquivar feito aqui que ainda não chegou ao celular (ex.: faltava a chave). */
  private pendingArchive = new Map<string, boolean>();
  /** Silenciar à espera de conexão ou da chave do celular (fim em ms; null = reativar). */
  private pendingMute = new Map<string, number | null>();
  /** Fixar conversa à espera de conexão ou da chave do celular. */
  private pendingPin = new Map<string, boolean>();
  /** Contatos bloqueados (JID da conversa), lidos ao conectar e mantidos pelos eventos. */
  private blocked = new Set<string>();
  private retries = 0;
  /** Quanto um envio espera a conexão voltar (público para os testes). */
  reconnectWaitMs = RECONNECT_WAIT_MS;
  /** Último fechamento foi 405 (versão recusada) e quantos seguidos. */
  private versionRejected = false;
  private rejections = 0;
  /** Tentativa de abertura em curso; uma mais nova descarta as anteriores. */
  private attempt = 0;
  private stopped = false;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  /** Tique da fila offline (ver `beginSync`); só existe enquanto `syncing`. */
  private syncTimer: ReturnType<typeof setInterval> | null = null;
  /** Chaves de sincronização já pedidas ao celular nesta conexão; `keysToAsk` espera o lote. */
  private askedKeys = new Set<string>();
  private keysToAsk = new Set<string>();
  private keyTimer: ReturnType<typeof setTimeout> | null = null;
  /** Gravações de chaves e credenciais em andamento; o stop() espera por elas para a atualização não cortar uma no meio. */
  private writes = new Set<Promise<unknown>>();
  /** Conta as chamadas de stop(): quem esperou o removeAuth() confere se o app não encerrou nesse meio-tempo. */
  private stops = 0;
  private readonly store: Store;
  private readonly authDir: string;

  constructor(store: Store, authDir: string) {
    super();
    this.store = store;
    this.authDir = authDir;
  }

  /** Passos de recuperação do Baileys no log de conexão; sai no stop() para não vazar nem duplicar linhas. */
  private readonly onRecoveryLog = (line: string) => this.diag(line);

  private trackWrite<T>(write: Promise<T>): Promise<T> {
    this.writes.add(write);
    const done = () => this.writes.delete(write);
    write.then(done, done);
    return write;
  }

  /** Espera as gravações em andamento, com teto: uma gravação travada (arquivo preso no Windows) não segura o "Sair". */
  private async drainWrites(): Promise<void> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const expired = new Promise<true>((resolve) => (timer = setTimeout(() => resolve(true), 10_000)));
    try {
      while (this.writes.size) {
        if (await Promise.race([Promise.allSettled(this.writes).then(() => false), expired])) {
          this.diag(`encerrando com ${this.writes.size} gravação(ões) de chaves ainda pendente(s)`);
          return;
        }
      }
    } finally {
      clearTimeout(timer);
    }
  }

  /** Apaga a sessão salva só depois das gravações do socket antigo, senão uma atrasada cai na pasta que o start() recria. */
  private async removeAuth(): Promise<void> {
    await this.drainWrites();
    await rm(this.authDir, { recursive: true, force: true });
  }

  private setState(patch: Partial<ConnectionState>) {
    this.state = { ...this.state, ...patch };
    this.emit("connection", this.state);
  }

  /** Converte o JID bruto no JID da conversa: número quando conhecido, senão o LID. */
  private canonical(raw: string, alt?: string | null): string {
    if (isJidGroup(raw)) return raw;
    if (isPnUser(raw)) return jidNormalizedUser(raw);
    if (alt && isPnUser(alt)) {
      const pn = jidNormalizedUser(alt);
      this.learnLid(jidNormalizedUser(raw), pn);
      return pn;
    }
    return this.store.pnForLid(jidNormalizedUser(raw)) ?? jidNormalizedUser(raw);
  }

  /** Outro número no QR = outra caixa de entrada: as conversas do número anterior saem. */
  private checkAccount(me: string | null) {
    if (!me || !isPnUser(me)) return;
    if (this.store.switchAccount(me.split("@")[0])) this.emit("reload");
  }

  private learnLid(lid: string, pn: string) {
    if (!isLidUser(lid) || !isPnUser(pn) || this.store.pnForLid(lid) === pn) return;
    const merged = this.store.mapLid(lid, pn);
    if (merged) this.emit("chat", merged);
  }

  /** O JID (número ou LID) é deste aparelho? */
  private isMe(jid: string | null | undefined): boolean {
    const me = this.sock?.user;
    if (!jid || !me) return false;
    const n = jidNormalizedUser(jid);
    return n === jidNormalizedUser(me.id) || (!!me.lid && n === jidNormalizedUser(me.lid));
  }

  /** Nome de um participante (número ou LID): agenda/perfil, depois número; null se desconhecido. */
  private nameOf(raw: string, alt?: string | null): string | null {
    if (this.isMe(raw)) return "Você";
    const jid = this.canonical(raw, alt);
    return this.store.contactName(jid) ?? (isPnUser(jid) ? `+${jid.split("@")[0]}` : null);
  }

  /** "@5511…" ou "@<lid>" no texto viram "@Nome" quando o contato é conhecido. */
  private resolveMentions(text: string, mentions: string[]): string {
    let out = text;
    for (const jid of mentions) {
      const user = jid.split("@")[0];
      const name = this.nameOf(jid);
      if (user && name) out = out.split(`@${user}`).join(`@${name.replace(/^\+/, "")}`);
    }
    return out;
  }

  private quoteRef(chatJid: string, q: { id: string; participant: string | null; text: string }, group: boolean): QuotedRef {
    const saved = this.store.getMessage(chatJid, q.id);
    const fromMe = saved?.fromMe ?? this.isMe(q.participant);
    const author = fromMe ? null : group && q.participant ? this.nameOf(q.participant) : null;
    return { id: q.id, text: q.text, fromMe, author };
  }

  /**
   * Ao vivo: chegou agora ou é mais nova que a última da conversa (chegou atrasada com o Inbox fora do ar).
   * Devolve também a conversa como estava antes (`before`), lida sem as subconsultas do `getChat`.
   */
  private arrival(chatJid: string, at: number, live: boolean): { isLive: boolean; before: ChatHead | null } {
    const before = this.store.chatHead(chatJid);
    return { isLive: isLiveArrival(live, at, before?.lastAt, LIVE_WINDOW_MS), before };
  }

  /**
   * Lote de mensagens (fila offline ao reabrir, histórico): a que falhar fica no log e não leva as
   * demais junto. Antes, um erro numa mensagem parava o laço e o resto do lote se perdia (o WhatsApp
   * já tinha recebido a confirmação e não entrega de novo).
   */
  private ingestAll(list: WAMessage[], live: boolean, quiet = false, offline = false): number {
    let failed = 0;
    this.offlineBatch = offline;
    try {
      for (const m of list) {
        try {
          this.ingest(m, live, quiet);
        } catch (error) {
          failed++;
          this.diag(`mensagem ${m.key?.id ?? "?"} de ${m.key?.remoteJid ?? "?"} não foi gravada: ${error instanceof Error ? (error.stack ?? error.message) : error}`);
        }
      }
    } finally {
      this.offlineBatch = false;
    }
    return failed;
  }

  /** Durante `ingestAll` da fila offline: as mensagens emitidas levam `offline` e não viram notificação. */
  private offlineBatch = false;

  /**
   * Lote do `messages.upsert` (fila offline com milhares): uma transação por fatia (ver `UPSERT_SLICE`), em vez
   * de uma por mensagem, cedendo o loop entre as fatias para o servidor responder à lista e ao envio. A 1ª fatia
   * grava na hora; se sobrar, devolve a promessa do resto (o `on` faz os eventos seguintes esperarem por ela).
   * Uma fatia que não grava (erro no commit) vai para o log e não leva as outras junto. Fatia que não
   * avança (o `begin` falhou: banco fechado pelo app depois do teto do `stop()`) encerra o lote, senão o
   * laço giraria para sempre com uma linha de log por volta.
   */
  private ingestUpsert(list: WAMessage[], live: boolean, offline: boolean): Promise<void> | undefined {
    let next = 0;
    const slice = (): boolean => {
      const from = next;
      const started = performance.now();
      try {
        this.store.tx(() => {
          while (next < list.length && next - from < UPSERT_SLICE && (next === from || performance.now() - started < UPSERT_SLICE_MS)) {
            this.ingestAll([list[next++]], live, false, offline);
          }
        });
      } catch (error) {
        const lost = next === from ? `; ${list.length - next} mensagem(ns) do lote ficaram de fora` : "";
        this.diag(`fatia de ${next - from} mensagem(ns) não foi gravada${lost}: ${error instanceof Error ? (error.stack ?? error.message) : error}`);
      }
      return next > from;
    };
    if (!slice() || next >= list.length) return;
    return (async () => {
      while (next < list.length) {
        await new Promise((resolve) => setImmediate(resolve));
        if (!slice()) return;
      }
    })();
  }

  /**
   * Fila dos eventos do socket enquanto um lote grande ainda grava: recibo, edição ou outro lote que chega
   * no meio espera a sua vez, na ordem do socket (senão o recibo de uma mensagem viria antes dela).
   * Vazia (null), o evento roda na hora, como sempre.
   */
  private backlog: Promise<void> | null = null;

  private ordered(run: () => Promise<void> | undefined): void {
    const next = this.backlog ? this.backlog.then(run) : run();
    if (!next) return;
    // O stop() espera o lote terminar de gravar (com o teto do drainWrites) antes de o banco fechar.
    const chained = this.trackWrite(next);
    this.backlog = chained;
    void chained.finally(() => {
      if (this.backlog === chained) this.backlog = null;
    });
  }

  /** `quiet`: lote do histórico; a tela recarrega uma vez no fim, sem um evento por mensagem. */
  private ingest(m: WAMessage, live: boolean, quiet = false) {
    const raw = m.key.remoteJid;
    // Visualização única chega sem conteúdo em aparelho conectado; só marca que existe.
    // A que este número enviou volta com o conteúdo embrulhado: guarda só o aviso, sem a mídia.
    const wrapped = viewOnceWrapper(m.message);
    const viewOnce = (!!m.key.isViewOnce && !m.message) || !!wrapped;
    if (!isConversation(raw) || !m.key.id) return;
    const chatJid = this.canonical(raw, m.key.remoteJidAlt);
    if (!m.message && !viewOnce) {
      // Não decifrou: o Baileys pede reenvio e, se vier, chega com o mesmo id e substitui o aviso (como no WhatsApp).
      if (m.messageStubType === proto.WebMessageInfo.StubType.CIPHERTEXT) {
        this.diag(`mensagem ${m.key.id} de ${chatJid} não decifrou (${m.messageStubParameters?.[0] ?? "sem motivo"}); aguardando reenvio`);
        // No histórico o reenvio nunca vem: o aviso ficaria para sempre.
        if (!quiet) this.addNotice(chatJid, m, WAITING_TEXT, live, quiet, "system", null, false);
        return;
      }
      // Sem conteúdo: avisos do grupo (entrou, saiu, mudou o nome…) e ligação perdida.
      if (m.messageStubType) this.ingestStub(m, chatJid, live, quiet);
      return;
    }
    this.ingestContent(m, raw, chatJid, wrapped, viewOnce, live, quiet);
    // Reenvio que não virou mensagem própria (reação, edição, apagada, voto…): o aviso sai da conversa.
    if (this.store.dropWaiting(chatJid, m.key.id) && !quiet) this.emit("remove", { chatJid, id: m.key.id, chat: this.store.getChat(chatJid)! });
  }

  private ingestContent(m: WAMessage, raw: string, chatJid: string, wrapped: ReturnType<typeof viewOnceWrapper>, viewOnce: boolean, live: boolean, quiet: boolean) {
    if (!m.key.id) return;
    const content = normalizeMessageContent(m.message);
    const revoked = revokedId(content);
    if (revoked) {
      const message = this.store.markRevoked(chatJid, revoked);
      if (message && !quiet) this.emit("update", { message, chat: this.store.getChat(chatJid)! });
      return;
    }
    const action = extractAction(content);
    if (action) return this.applyAction(chatJid, action, m, quiet);
    const pin = extractPin({ ...content, messageContextInfo: content?.messageContextInfo ?? m.message?.messageContextInfo });
    if (pin) return this.applyPin(chatJid, pin, m, live, quiet);
    if (content?.pollUpdateMessage) return this.applyVote(chatJid, content.pollUpdateMessage, m, quiet);
    const ephemeral = ephemeralChange(content);
    if (ephemeral !== null) return this.applyEphemeral(chatJid, ephemeral, m, live, quiet);
    const extracted = viewOnce ? viewOnceText(wrapped ? VIEW_ONCE_LABEL[wrapped] : undefined, !!m.key.fromMe) : extractText(content);
    const media = viewOnce ? null : extractMedia(content);
    if (media) media.album = albumParentId(content, m.message);
    if (!extracted) return;
    const at = timestamp(m);
    const group = isJidGroup(raw) === true;
    let extra = viewOnce ? null : extractExtra(content, m.message?.messageContextInfo?.messageSecret);
    if (extra?.type === "call") {
      // Registro de ligação que o celular manda: o lado diz se foi feita ou recebida; o aviso ao vivo já pode ter entrado.
      if (this.store.hasCallNear(chatJid, at)) return;
      extra = { ...extra, outgoing: !!m.key.fromMe };
      extracted.text = callText(extra);
    }
    // Em grupo, o autor vai no início do texto: "Nome: mensagem".
    const author = group && !m.key.fromMe ? this.authorName(m) : null;
    const ctx = extractContext(content);
    const body = ctx.mentions.length ? this.resolveMentions(extracted.text, ctx.mentions) : extracted.text;
    const incoming: IncomingMessage = {
      chatJid,
      id: m.key.id,
      rawJid: raw,
      participant: group ? (m.key.participant ?? null) : null,
      fromMe: !!m.key.fromMe,
      at,
      text: author ? `${author}: ${body}` : body,
      kind: extracted.kind,
      media: media ? JSON.stringify(media) : null,
      contacts: viewOnce ? null : (() => {
        const list = extractContacts(content);
        return list ? JSON.stringify(list) : null;
      })(),
      quoted: ctx.quoted ? JSON.stringify(this.quoteRef(chatJid, ctx.quoted, group)) : null,
      extra: extra ? JSON.stringify(extra) : null,
      ack: m.key.fromMe ? (m.status ?? null) : null,
      forwarded: ctx.forwarded,
    };
    const { isLive, before } = this.arrival(chatJid, at, live);
    // Enviada agora: guarda o proto para reenviar se o WhatsApp do contato pedir retry.
    if (isLive && m.key.fromMe && m.message) incoming.raw = proto.Message.encode(m.message).finish();
    // Chegou o reenvio de uma que não tinha decifrado: troca o aviso pelo conteúdo.
    if (this.store.fillWaiting(incoming)) {
      this.diag(`mensagem ${m.key.id} de ${chatJid} chegou no reenvio`);
      if (!group && !m.key.fromMe && m.pushName) this.store.setNames(chatJid, { push: m.pushName });
      if (quiet) return;
      const message = this.store.getMessage(chatJid, m.key.id)!;
      const chat = this.store.getChat(chatJid)!;
      this.emit("update", { message, chat });
      // `filled`: a tela já tem esse id (não repassa); o "message" serve para baixar o áudio, transcrever e classificar.
      this.emit("message", { message, chat, live: isLive, offline: this.offlineBatch, filled: true, before });
      return;
    }
    if (quiet) {
      // Lote do histórico: só grava; a tela recarrega uma vez no fim, então não lê nada de volta.
      this.store.insertMessage(incoming, isLive);
      if (!group && !m.key.fromMe && m.pushName) this.store.setNames(chatJid, { push: m.pushName });
      return;
    }
    // O nome vai antes de gravar: a conversa devolvida pelo addMessage já sai com ele, sem ler de novo.
    if (!group && !m.key.fromMe && m.pushName) this.store.setNames(chatJid, { push: m.pushName });
    const result = this.store.addMessage(incoming, isLive);
    if (result) this.emit("message", { ...result, live: isLive, offline: this.offlineBatch, before });
  }

  /** Aviso na conversa (fixou, temporárias, entrou no grupo…); só ligação perdida e mensagem aguardando contam como não lida. */
  private addNotice(chatJid: string, m: WAMessage, text: string, live: boolean, quiet: boolean, kind = "system", extra: Extra | null = null, silent = kind !== "call") {
    const at = timestamp(m);
    const incoming: IncomingMessage = {
      chatJid,
      id: m.key.id!,
      rawJid: m.key.remoteJid!,
      participant: isJidGroup(m.key.remoteJid!) ? (m.key.participant ?? null) : null,
      fromMe: !!m.key.fromMe,
      at,
      text,
      kind,
      extra: extra ? JSON.stringify(extra) : null,
      silent,
    };
    const { isLive, before } = this.arrival(chatJid, at, live);
    if (quiet) return void this.store.insertMessage(incoming, isLive);
    const result = this.store.addMessage(incoming, isLive);
    if (result) this.emit("message", { ...result, live: isLive && kind === "call", offline: this.offlineBatch, before });
  }

  /** Quem fez a ação: "Você", o autor no grupo ou o contato. */
  private actorName(chatJid: string, m: WAMessage): string {
    if (m.key.fromMe) return "Você";
    if (isJidGroup(m.key.remoteJid!)) return m.key.participant ? (this.nameOf(m.key.participant, m.key.participantAlt) ?? m.pushName ?? "Alguém") : "Alguém";
    return this.store.getChat(chatJid)?.name ?? m.pushName ?? "O contato";
  }

  private applyPin(chatJid: string, pin: PinAction, m: WAMessage, live: boolean, quiet: boolean) {
    const at = timestamp(m);
    const chat = this.store.setPin(chatJid, pin.id, pin.pin ? at + pin.seconds * 1000 : null, at);
    if (pin.pin) this.addNotice(chatJid, m, `${this.actorName(chatJid, m)} fixou uma mensagem`, live, quiet);
    if (chat && !quiet) this.emit("chat", chat);
  }

  private applyEphemeral(chatJid: string, seconds: number, m: WAMessage, live: boolean, quiet: boolean) {
    const chat = this.store.setEphemeral(chatJid, seconds || null);
    const who = this.actorName(chatJid, m);
    const text = seconds
      ? `${who} ativou as mensagens temporárias. Novas mensagens somem em ${ephemeralLabel(seconds)}.`
      : `${who} desativou as mensagens temporárias.`;
    this.addNotice(chatJid, m, text, live, quiet);
    if (chat && !quiet) this.emit("chat", chat);
  }

  /** Formas do meu JID (número e LID): a enquete pode ter sido cifrada com qualquer uma. */
  private meJids(): string[] {
    const me = this.sock?.user;
    return [me?.id, me?.lid].filter((j): j is string => !!j).map((j) => jidNormalizedUser(j));
  }

  /** Um JID e o seu par (número ↔ LID), quando conhecido. */
  private withAlt(...jids: (string | null | undefined)[]): string[] {
    const out = new Set<string>();
    for (const raw of jids) {
      if (!raw) continue;
      const jid = jidNormalizedUser(raw);
      out.add(jid);
      const alt = isLidUser(jid) ? this.store.pnForLid(jid) : isPnUser(jid) ? this.store.lidForPn(jid) : null;
      if (alt) out.add(alt);
    }
    return [...out];
  }

  /** Voto que chegou (de alguém ou meu, pelo celular): decifra e soma na enquete. */
  private applyVote(chatJid: string, update: { pollCreationMessageKey?: { id?: string | null } | null; vote?: { encPayload?: Uint8Array | null; encIv?: Uint8Array | null } | null }, m: WAMessage, quiet: boolean) {
    const pollId = update.pollCreationMessageKey?.id;
    const enc = update.vote;
    if (!pollId || !enc?.encPayload || !enc.encIv) return;
    // O voto pode vir endereçado pelo LID e cair fora da conversa do número: acha a enquete pelo id.
    const pollChat = this.store.pollRef(chatJid, pollId) ? chatJid : this.store.pollChat(pollId);
    const ref = pollChat ? this.store.pollRef(pollChat, pollId) : null;
    if (!ref?.poll.secret) return void console.warn(`Voto de enquete ${pollId} sem a enquete salva (conversa ${chatJid}).`);
    const group = isJidGroup(m.key.remoteJid!) === true;
    const creators = ref.fromMe ? this.withAlt(...this.meJids()) : this.withAlt(ref.participant ?? ref.rawJid);
    const voters = m.key.fromMe ? this.withAlt(...this.meJids()) : group ? this.withAlt(m.key.participant, m.key.participantAlt) : this.withAlt(m.key.remoteJid, m.key.remoteJidAlt, pollChat);
    const got = decryptVote({ encPayload: enc.encPayload, encIv: enc.encIv }, { secret: Buffer.from(ref.poll.secret, "base64"), pollId, creators, voters });
    if (!got) return void console.warn(`Voto da enquete ${pollId} não decifrou (criador ${creators.join("|")}, votante ${voters.join("|")}).`);
    if (!quiet) console.info(`Voto da enquete ${pollId} decifrado com criador ${got.creator} e votante ${got.voter}.`);
    // A forma que serviu para "mim" (votante, se votei pelo celular; criador, se a enquete é minha) é a que
    // o WhatsApp usa nesta conversa: os votos enviados daqui passam a cifrar igual.
    const mine = m.key.fromMe ? got.voter : ref.fromMe ? got.creator : null;
    if (mine) this.rememberPollAddressing(pollChat!, isLidUser(mine) === true);
    const voter = m.key.fromMe ? "me" : this.canonical(group ? m.key.participant! : m.key.remoteJid!, group ? m.key.participantAlt : m.key.remoteJidAlt);
    const message = this.store.recordVote(pollChat!, pollId, voter, optionsFromHashes(ref.poll.options, got.hashes), timestamp(m));
    if (message && !quiet) this.emit("update", { message, chat: this.store.getChat(pollChat!)! });
  }

  /** Guarda se a conversa endereça enquetes pelo LID (por conversa e como padrão geral). */
  private rememberPollAddressing(chatJid: string, lid: boolean) {
    this.store.setSetting(`poll_lid:${chatJid}`, lid ? "1" : "0");
    this.store.setSetting("poll_lid", lid ? "1" : "0");
  }

  /**
   * Endereço das enquetes na conversa: o aprendido dos votos que chegaram; senão, o modo do grupo;
   * senão, se o contato já escreve pelo LID; senão, o padrão aprendido em outras conversas.
   */
  private async pollUsesLid(chatJid: string, rawJid: string): Promise<boolean> {
    const learned = this.store.getSetting(`poll_lid:${chatJid}`);
    if (learned !== null) return learned === "1";
    if (isJidGroup(rawJid)) return (await this.groupInfo(rawJid)).addressingMode === "lid";
    if (isLidUser(rawJid) || this.store.lastIncomingIsLid(chatJid)) return true;
    return this.store.getSetting("poll_lid") === "1";
  }

  /** Participantes citados num aviso de grupo (JSON com id/LID e número, ou o JID puro). */
  private stubPeople(m: WAMessage): string[] {
    return (m.messageStubParameters ?? []).map((p: string) => {
      try {
        const o = JSON.parse(p) as { id?: string; lid?: string; phoneNumber?: string };
        const raw = o.id ?? o.lid ?? o.phoneNumber;
        return raw ? (this.nameOf(raw, o.phoneNumber) ?? "alguém") : "alguém";
      } catch {
        return /@/.test(p) ? (this.nameOf(p) ?? "alguém") : "alguém";
      }
    });
  }

  private ingestStub(m: WAMessage, chatJid: string, live: boolean, quiet: boolean) {
    const type = Number(m.messageStubType);
    const params: string[] = m.messageStubParameters ?? [];
    const who = this.actorName(chatJid, m);
    const people = () => this.stubPeople(m);
    const plural = () => people().length > 1;
    if (type === STUB.MISSED_VOICE || type === STUB.MISSED_VIDEO || type === STUB.MISSED_GROUP_VOICE || type === STUB.MISSED_GROUP_VIDEO) {
      if (this.store.hasCallNear(chatJid, timestamp(m))) return;
      const call: CallInfo = { video: type === STUB.MISSED_VIDEO || type === STUB.MISSED_GROUP_VIDEO, group: type >= STUB.MISSED_GROUP_VOICE, outcome: "missed", seconds: null, outgoing: false };
      return this.addNotice(chatJid, m, callText(call), live, quiet, "call", { type: "call", ...call });
    }
    if (type === STUB.EPHEMERAL) {
      const seconds = Number(params[0]) || 0;
      const chat = this.store.setEphemeral(chatJid, seconds || null);
      if (chat && !quiet) this.emit("chat", chat);
    }
    if (type >= STUB.ADD && type <= STUB.LEAVE) this.groupCache.delete(m.key.remoteJid!);
    // Outro admin trocou a foto: a cópia local fica velha; a próxima abertura busca de novo.
    if (type === STUB.ICON) this.store.forgetPhoto(chatJid);
    const text = (() => {
      switch (type) {
        case STUB.CREATE:
          return `${who} criou o grupo${params[0] ? ` “${params[0]}”` : ""}`;
        case STUB.SUBJECT:
          return `${who} mudou o nome do grupo para “${params[0] ?? ""}”`;
        case STUB.ICON:
          return `${who} mudou a foto do grupo`;
        case STUB.DESCRIPTION:
          return `${who} mudou a descrição do grupo`;
        case STUB.RESTRICT:
          return params[0] === "on" || params[0] === "true" ? `${who} deixou só admins editarem os dados do grupo` : `${who} deixou todos editarem os dados do grupo`;
        case STUB.ANNOUNCE:
          return params[0] === "on" || params[0] === "true" ? `${who} deixou só admins enviarem mensagens` : `${who} deixou todos enviarem mensagens`;
        case STUB.ADD: {
          const names = people();
          return names.length === 1 && names[0] === who ? `${who} entrou no grupo` : `${who} adicionou ${joinNames(names)}`;
        }
        case STUB.REMOVE:
          return `${who} removeu ${joinNames(people())}`;
        case STUB.PROMOTE:
          return `${joinNames(people())} ${plural() ? "agora são admins" : "agora é admin"}`;
        case STUB.DEMOTE:
          return `${joinNames(people())} ${plural() ? "não são mais admins" : "não é mais admin"}`;
        case STUB.INVITE:
          return `${joinNames(people())} entrou usando o link de convite`;
        case STUB.LEAVE:
          return `${joinNames(people())} saiu`;
        case STUB.JOIN_REQUEST:
          return `${joinNames(people())} entrou no grupo`;
        case STUB.EPHEMERAL: {
          const seconds = Number(params[0]) || 0;
          return seconds ? `${who} ativou as mensagens temporárias. Novas mensagens somem em ${ephemeralLabel(seconds)}.` : `${who} desativou as mensagens temporárias.`;
        }
        default:
          return null;
      }
    })();
    if (text) this.addNotice(chatJid, m, text, live, quiet);
  }

  /** Ligações em andamento (o WhatsApp avisa oferta, atendimento e fim em eventos separados). */
  private calls = new Map<string, { chatJid: string; id: string; video: boolean; group: boolean; acceptedAt: number | null }>();

  /**
   * Ligação recebida: aparece na conversa na hora ("atenda no celular") e vira perdida, recusada ou
   * atendida quando termina. O aparelho conectado não atende: áudio e vídeo ficam no celular.
   */
  private onCall(c: WACallEvent) {
    const from = c.isGroup && c.groupJid ? c.groupJid : c.from || c.chatId;
    if (!isConversation(from)) return;
    const known = this.calls.get(c.id);
    const chatJid = known?.chatJid ?? this.canonical(from, c.callerPn);
    const id = `call-${c.id}`;
    const at = arrivalAt(c.date instanceof Date ? c.date.getTime() / 1000 : undefined);
    const info = (outcome: CallInfo["outcome"], seconds: number | null = null): CallInfo => ({
      video: known?.video ?? !!c.isVideo,
      group: known?.group ?? !!c.isGroup,
      outcome,
      seconds,
      outgoing: false,
    });
    const save = (call: CallInfo, missed: boolean) => {
      const extra = JSON.stringify({ type: "call", ...call });
      const updated = this.store.updateCall(chatJid, id, callText(call), extra, missed);
      if (updated) return this.emit("update", updated);
      const incoming: IncomingMessage = { chatJid, id, rawJid: from, fromMe: false, at, text: callText(call), kind: "call", extra, silent: !missed };
      const result = this.store.addMessage(incoming, !c.offline);
      if (result) this.emit("message", { ...result, live: !c.offline && missed, offline: !!c.offline });
    };
    switch (c.status) {
      case "offer": {
        this.calls.set(c.id, { chatJid, id, video: !!c.isVideo, group: !!c.isGroup, acceptedAt: null });
        if (c.offline) return;
        const call = info("ringing");
        const incoming: IncomingMessage = { chatJid, id, rawJid: from, fromMe: false, at, text: callText(call), kind: "call", extra: JSON.stringify({ type: "call", ...call }), silent: true };
        const result = this.store.addMessage(incoming, true);
        // Ao vivo: o app avisa como mensagem nova ("atenda no celular").
        if (result) this.emit("message", { ...result, live: true });
        return;
      }
      case "accept":
        if (known) known.acceptedAt = Date.now();
        return save(info("elsewhere"), false);
      case "reject":
        this.calls.delete(c.id);
        return save(info("rejected"), false);
      case "timeout":
        this.calls.delete(c.id);
        return save(info("missed"), true);
      case "terminate": {
        this.calls.delete(c.id);
        if (known?.acceptedAt) return save(info("connected", Math.round((Date.now() - known.acceptedAt) / 1000)), false);
        // Desligou antes de alguém atender: perdida (só se a oferta foi vista; senão não há o que dizer).
        if (known) return save(info("missed"), true);
        return;
      }
      default:
        return;
    }
  }

  /** Editar e reagir mudam uma mensagem já guardada. `quiet`: lote do histórico, sem evento. */
  private applyAction(chatJid: string, action: Action, m: WAMessage, quiet: boolean) {
    const at = timestamp(m);
    // Em grupo, a reação é muitas vezes o único sinal de quem reagiu: guarda o nome de perfil para mostrar no balão.
    const sender = m.key.participant;
    if (action.type === "reaction" && !m.key.fromMe && sender && isJidGroup(chatJid)) {
      this.canonical(sender, m.key.participantAlt);
      if (m.pushName) this.store.setNames(sender, { push: m.pushName });
    }
    const message = action.type === "reaction"
      ? this.store.setReaction(chatJid, action.id, m.key.fromMe ? "me" : (m.key.participant ?? chatJid), action.emoji, at)
      : (this.store.editMessage(chatJid, action.id, action.text, at)?.message ?? null);
    if (message && !quiet) this.emit("update", { message, chat: this.store.getChat(chatJid)! });
  }

  /** Nome do autor em grupo: agenda, depois nome do perfil, depois número. */
  private authorName(m: WAMessage): string {
    const raw = m.key.participantAlt && isPnUser(m.key.participantAlt) ? m.key.participantAlt : m.key.participant;
    if (!raw) return m.pushName || "Participante";
    const jid = this.canonical(raw, m.key.participantAlt);
    if (!isJidGroup(jid)) {
      const known = this.store.contactName(jid);
      if (known) return known;
    }
    return m.pushName || (isPnUser(jid) ? `+${jid.split("@")[0]}` : "Participante");
  }

  private setGroupName(jid: string | undefined, subject: string | undefined) {
    if (!jid || !subject || !isJidGroup(jid)) return;
    if (!this.store.setNames(jid, { saved: subject })) return;
    const chat = this.store.getChat(jid);
    if (chat && chat.lastAt > 0) this.emit("chat", chat);
  }

  /** Guarda os metadados completos (com participantes) para o envio e para o "@", e atualiza o nome. */
  private rememberGroups(list: GroupMetadata[]) {
    for (const g of list) {
      this.groupCache.set(g.id, { at: Date.now(), data: g });
      this.setGroupName(g.id, g.subject);
    }
  }

  /** Descarta a entrada: a próxima consulta busca de novo (a lista de participantes mudou). */
  private forgetGroup(jid: string) {
    this.groupCache.delete(jid);
  }

  /** Busca os nomes de todos os grupos de que o número participa. Só leitura. */
  private async loadGroups(sock: WASocket) {
    try {
      const groups = await sock.groupFetchAllParticipating();
      this.rememberGroups(Object.values(groups));
    } catch (error) {
      process.stderr.write(`[whatsapp] grupos não carregaram: ${error instanceof Error ? error.message : error}
`);
    }
  }

  /**
   * Versão do WhatsApp Web a anunciar. A consulta ao GitHub ficava no caminho da conexão
   * (segundos sem internet boa); agora vale a última conhecida e a nova fica para a próxima vez.
   * Fontes: o próprio WhatsApp Web (sw.js) e o repositório do Baileys, que fica semanas atrás;
   * vale a mais nova e a guardada nunca regride (a do Baileys já foi recusada com 405).
   * Sem versão guardada, ou depois de um 405, espera a consulta (até 6 s) antes de conectar.
   */
  private async waVersion(): Promise<WaVersion | undefined> {
    const cached = parseVersion(this.store.getSetting("wa_version"));
    const refresh = latestVersion([fetchLatestWaWebVersion, fetchLatestBaileysVersion])
      .then((fresh) => {
        const best = newest(parseVersion(this.store.getSetting("wa_version")), fresh);
        if (best) this.store.setSetting("wa_version", JSON.stringify(best));
        return best;
      })
      .catch(() => undefined);
    if (cached && !this.versionRejected) return cached;
    this.versionRejected = false;
    // Sem resposta, fica a última conhecida; sem nenhuma, a embutida na biblioteca.
    return (await refresh) ?? cached;
  }

  /**
   * Abre a conexão. Erro ao abrir (antes só ia para o stderr e deixava a tela em "Iniciando" para sempre)
   * vira nova tentativa com espera crescente, com o motivo no conexao.log e na tela.
   */
  async start(): Promise<void> {
    const attempt = ++this.attempt;
    try {
      await this.open(attempt);
    } catch (error) {
      if (attempt !== this.attempt || this.stopped) return;
      const message = error instanceof Error ? error.message : String(error);
      this.diag(`falha ao abrir a conexão: ${message}`);
      this.scheduleRetry(`Não foi possível abrir a conexão com o WhatsApp (${message}). O app tenta de novo sozinho.`);
    }
  }

  /** Nova tentativa com espera crescente (1 s, 2 s, 4 s... até 30 s). */
  private scheduleRetry(error: string | null) {
    // A tentativa em curso (ex.: presa antes do socket) não pode abrir um socket depois disto.
    this.attempt++;
    this.retries++;
    const wait = Math.min(30000, 1000 * 2 ** Math.min(this.retries - 1, 5));
    this.setState({ status: "reconectando", error, syncing: false });
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = setTimeout(() => void this.start(), wait);
  }

  private async open(attempt: number): Promise<void> {
    this.stopped = false;
    recoveryListeners.add(this.onRecoveryLog);
    this.retryTimer = null;
    this.askedKeys.clear();
    this.keysToAsk.clear();
    if (this.keyTimer) clearTimeout(this.keyTimer);
    this.keyTimer = null;
    this.setState({ status: this.retries ? "reconectando" : "iniciando", qr: null, error: null, syncing: false });
    this.diag(this.retries ? `reconectando (tentativa ${this.retries})` : "iniciando conexão");
    // Antes do socket não há prazo do Baileys: se uma etapa local travar, a tentativa recomeça.
    const watchdog = setTimeout(() => {
      if (attempt !== this.attempt || this.stopped || this.sock) return;
      this.diag(`a abertura travou antes de conectar (${PRE_SOCKET_LIMIT_MS / 1000} s); tentando de novo`);
      this.scheduleRetry("A conexão com o WhatsApp demorou para abrir. O app tenta de novo sozinho.");
    }, PRE_SOCKET_LIMIT_MS);
    watchdog.unref?.();
    const { state, saveCreds } = await useMultiFileAuthState(this.authDir);
    if (attempt !== this.attempt || this.stopped) return clearTimeout(watchdog);
    const keys = { ...state.keys, set: (data: SignalDataSet) => this.trackWrite(Promise.resolve(state.keys.set(data))) };
    // Sessão salva de outro número (ex.: data/auth trocado): separa antes de qualquer evento.
    if (state.creds.me?.id) this.checkAccount(jidNormalizedUser(state.creds.me.id));
    this.store.keepArchived = !state.creds.accountSettings?.unarchiveChats;
    const version = await this.waVersion();
    clearTimeout(watchdog);
    if (attempt !== this.attempt || this.stopped) return;
    this.diag(`versão anunciada: ${version?.join(".") ?? "padrão da biblioteca"}; abrindo o socket`);
    const sock = makeWASocket({
      ...(version ? { version } : {}),
      auth: { creds: state.creds, keys: makeCacheableSignalKeyStore(caseSafeAppStateKeys(keys, (ids) => this.askKeys(ids)), logger) },
      logger,
      browser: Browsers.windows("Desktop"),
      // Sem "online": o celular continua recebendo notificações normalmente.
      markOnlineOnConnect: false,
      syncFullHistory: false,
      generateHighQualityLinkPreview: false,
      // Pedido de retry: o contato não decifrou a mensagem e pede o conteúdo de novo.
      getMessage: async (key) => {
        const raw = key.id ? this.store.rawMessage(key.id) : null;
        return raw ? proto.Message.decode(raw) : undefined;
      },
      // Sem isto o Baileys busca os metadados do grupo na rede a cada envio.
      cachedGroupMetadata: (jid) => this.cachedGroup(jid),
    });
    this.sock = sock;
    this.listen(sock, saveCreds);
  }

  /** Liga os tratadores dos eventos do socket (fora de `open()` para os testes usarem um socket falso). */
  private listen(sock: WASocket, saveCreds: () => Promise<void>) {
    // O Baileys repassa os eventos acumulados (a fila offline inteira ao reabrir) num laço sem proteção:
    // um erro num tratador interrompia o laço e os eventos seguintes do lote nunca chegavam.
    const on = <E extends keyof BaileysEventMap>(event: E, handler: (arg: BaileysEventMap[E]) => unknown) => {
      const fail = (error: unknown) => this.diag(`erro ao tratar ${event}: ${error instanceof Error ? (error.stack ?? error.message) : error}`);
      const run = (arg: BaileysEventMap[E]): Promise<void> | undefined => {
        try {
          const result = handler(arg);
          if (result instanceof Promise) return result.then(() => undefined, fail);
        } catch (error) {
          fail(error);
        }
      };
      sock.ev.on(event, (arg) => {
        if (UNORDERED_EVENTS.has(event)) return void run(arg);
        this.ordered(() => run(arg));
      });
    };
    // Ack do servidor para cada stanza enviada. O Baileys só trata o ack com erro; o ack bom (um tique) fica conosco.
    (sock.ws as unknown as EventEmitter).on("CB:ack,class:message", (node: { attrs: Record<string, string | undefined> }) => this.applyAck(node.attrs));

    on("creds.update", (update) => {
      // Logo depois de ler o QR o número já é conhecido, antes do histórico chegar.
      if (update.me?.id) this.checkAccount(jidNormalizedUser(update.me.id));
      if (update.accountSettings) this.store.keepArchived = !update.accountSettings.unarchiveChats;
      void this.trackWrite(saveCreds());
      // Chave nova do celular (pedida em syncArchives): agora dá para enviar e receber o arquivamento.
      if (update.myAppStateKeyId && this.state.status === "conectado") {
        setTimeout(() => void this.syncArchives(sock), 3000);
        setTimeout(() => void this.pushLabels(sock).catch(() => undefined), 3500);
      }
    });

    on("connection.update", async (u) => {
      if (u.qr) {
        this.setState({ status: "qr", qr: await QRCode.toDataURL(u.qr, { margin: 1, width: 280 }) });
      }
      if (u.connection === "open") {
        this.retries = 0;
        this.rejections = 0;
        this.diag("conectado; recebendo a fila offline");
        const me = sock.user?.id ? jidNormalizedUser(sock.user.id) : null;
        this.checkAccount(me);
        this.beginSync(sock, me);
        // Depois do histórico inicial; numa reconexão recente é só uma consulta à configuração.
        setTimeout(() => void this.backfillContacts(sock), 20000);
        setTimeout(() => void this.syncArchives(sock), 25000);
        // Enquanto esta conexão durar, confere a cada hora se a agenda já venceu.
        const timer = setInterval(() => (this.sock === sock ? void this.backfillContacts(sock) : clearInterval(timer)), 60 * 60 * 1000);
        void this.loadGroups(sock);
        sock
          .fetchBlocklist()
          .then((list) => (this.blocked = new Set(list.filter((j): j is string => !!j).map((j) => this.canonical(j)))))
          .catch(() => undefined);
      }
      if (u.receivedPendingNotifications) this.endSync(sock, "aviso");
      if (u.connection === "close") {
        if (this.sock !== sock) return;
        this.sock = null;
        this.stopSyncTick();
        this.failPending("A conexão com o WhatsApp caiu antes da confirmação.");
        const code = (u.lastDisconnect?.error as { output?: { statusCode?: number } } | undefined)?.output?.statusCode;
        const reason = u.lastDisconnect?.error?.message;
        // O detalhe do erro do servidor (ex.: o nó <ack> da queda de 50 em 50 min) ia só para o stdout.
        const detail = streamErrorDetail(u.lastDisconnect?.error);
        this.diag(`conexão caiu (código ${code ?? "-"}): ${reason ?? "sem motivo"}${detail ? ` ${detail}` : ""}`);
        if (this.stopped) return;
        if (code === DisconnectReason.loggedOut) {
          // Aparelho desconectado no celular: limpa a sessão e mostra QR novo.
          await this.removeAuth();
          // O removeAuth() espera até 10 s pelas gravações: se o app encerrou nesse tempo, não reconecta.
          if (this.stopped) return;
          this.retries = 0;
          this.setState({ status: "desconectado", me: null, error: "O aparelho foi desconectado no celular." });
          void this.start();
          return;
        }
        // 405: o WhatsApp recusou a versão anunciada; a próxima tentativa espera a consulta da atual.
        this.versionRejected = code === 405;
        this.rejections = code === 405 ? this.rejections + 1 : 0;
        this.scheduleRetry(this.rejections >= 3 ? VERSION_REJECTED : connectionErrorText(code, reason));
      }
    });

    on("messaging-history.set", ({ chats, contacts, messages, lidPnMappings, syncType }) => {
      this.diag(`histórico do celular (tipo ${syncType ?? "-"}): ${chats.length} conversas, ${messages.length} mensagens`);
      // Uma transação para o lote inteiro: milhares de gravações sem um commit (fsync) cada.
      this.store.tx(() => {
        eachSafe("vínculo LID", lidPnMappings ?? [], (map) => this.learnLid(map.lid, map.pn));
        eachSafe("conversa", chats, (c) => {
          if (!isConversation(c.id)) return;
          const jid = this.canonical(c.id, c.pnJid);
          const unread = Number(c.unreadCount ?? 0);
          this.store.ensureChat(jid, { status: unread > 0 ? "aberta" : "resolvida", unread: Math.max(0, unread) });
          if (c.name) this.store.setNames(jid, { saved: c.name });
          if (typeof c.archived === "boolean") this.store.updateChat(jid, { archived: c.archived });
          if (c.muteEndTime !== undefined) this.store.updateChat(jid, { mutedUntil: mutedUntilOf(c.muteEndTime) });
          if (c.pinned && !this.store.getChat(jid)?.pinnedAt) this.store.updateChat(jid, { pinned: true });
          if (c.ephemeralExpiration != null) this.store.setEphemeral(jid, Number(c.ephemeralExpiration) || null);
          if (c.markedAsUnread) this.store.updateChat(jid, { markedUnread: true });
        });
        eachSafe("contato", contacts, (contact) => this.applyContact(contact));
        // Cronológico: o lote vem da mais nova para a mais antiga e o rowid desempata o mesmo segundo.
        this.ingestAll(chronological(messages), false, true);
      });
      this.emit("reload");
    });

    // Mudanças feitas no celular: arquivar (ou desarquivar por mensagem nova), marcar como lida/não lida, temporárias.
    on("chats.update", (list) => {
      for (const u of list) {
        if (!u.id || !isConversation(u.id)) continue;
        const jid = this.canonical(u.id);
        const current = this.store.getChat(jid);
        if (!current) continue;
        let changed = false;
        if (typeof u.archived === "boolean" && current.archived !== u.archived) {
          this.store.updateChat(jid, { archived: u.archived });
          changed = true;
        }
        // -1 = marcada como não lida; 0 = marcada como lida (só vem da sincronização, não de mensagem nova).
        if (u.unreadCount === -1 && !current.markedUnread) {
          this.store.updateChat(jid, { markedUnread: true });
          changed = true;
        } else if (u.unreadCount === 0) {
          // Patch do Baileys: horário (s) da última mensagem lida. A releitura do estado na conexão traz ações antigas,
          // então sem horário só sai a marca; as mensagens lidas chegam pelos recibos.
          const upTo = (u as { markedReadUpTo?: number }).markedReadUpTo;
          this.readElsewhere(jid, [], upTo ? upTo * 1000 + 999 : 0);
        }
        // Fixar vem com o horário em que foi fixada; null = desafixada.
        if (u.pinned !== undefined && !!u.pinned !== !!current.pinnedAt) {
          this.store.updateChat(jid, { pinned: !!u.pinned });
          changed = true;
        }
        if (u.muteEndTime !== undefined && mutedUntilOf(u.muteEndTime) !== current.mutedUntil) {
          this.store.updateChat(jid, { mutedUntil: mutedUntilOf(u.muteEndTime) });
          changed = true;
        }
        if (u.ephemeralExpiration !== undefined && (Number(u.ephemeralExpiration) || null) !== current.ephemeral) {
          this.store.setEphemeral(jid, Number(u.ephemeralExpiration) || null);
          changed = true;
        }
        const chat = changed ? this.store.getChat(jid) : null;
        if (chat && chat.lastAt > 0) this.emit("chat", chat);
      }
    });
    on("call", (list) => list.forEach((c) => this.onCall(c)));
    on("blocklist.set", ({ blocklist }) => {
      this.blocked = new Set(blocklist.map((j) => this.canonical(j)));
    });
    on("blocklist.update", ({ blocklist, type }) => {
      for (const j of blocklist) {
        if (type === "add") this.blocked.add(this.canonical(j));
        else this.blocked.delete(this.canonical(j));
      }
    });
    on("groups.upsert", (list) => this.rememberGroups(list));
    on("groups.update", (list) =>
      list.forEach((g) => {
        // Lista completa (o `groupFetchAllParticipating` emite todos os grupos, com participantes, também no
        // aviso "dirty"): guarda. Sem participantes é atualização parcial e o guardado pode ter ficado velho.
        if (g.id && Array.isArray(g.participants)) return this.rememberGroups([g as GroupMetadata]);
        if (g.id) this.forgetGroup(g.id);
        this.setGroupName(g.id, g.subject);
      }),
    );
    // Entrou, saiu, foi promovido: a lista guardada ficou velha e o envio não chegaria a quem entrou.
    on("group-participants.update", ({ id }) => this.forgetGroup(id));
    on("lid-mapping.update", (map) => this.learnLid(map.lid, map.pn));
    on("contacts.upsert", (list) => list.forEach((c) => this.applyContact(c)));
    on("contacts.update", (list) => list.forEach((c) => this.applyContact(c)));
    // A fila offline conta quando sai do socket, não quando chega a vez de gravar (`ordered`): um lote que
    // espera outro gravar já é atividade e entra no "Recebendo N" na hora.
    sock.ev.on("messages.upsert", ({ messages, type }) => {
      if (type === "append") this.countOffline(sock, messages.filter((m) => !sentHere(m)).length);
    });
    on("messages.upsert", ({ messages, type }) => {
      // "append" = fila offline (o que chegou com o app fechado) ou reenvio atrasado: conta como não lida, sem notificar.
      return this.ingestUpsert(messages, type === "notify" || type === "append", type === "append");
    });
    on("presence.update", ({ id, presences }) => {
      if (!isConversation(id)) return;
      this.emit("presence", { jid: this.canonical(id), ...presenceOf(presences, isJidGroup(id) === true) });
    });
    // Recibos das minhas mensagens (entregue, lida, ouvida), estrela dada no celular e edição.
    on("messages.update", (list) => {
      const readElsewhere = new Map<string, string[]>();
      for (const { key, update } of list) {
        if (!key.id || !isConversation(key.remoteJid)) continue;
        const chatJid = this.canonical(key.remoteJid, key.remoteJidAlt);
        // Recibo de leitura de mensagem recebida = outro aparelho meu (o celular) leu a conversa.
        if (!key.fromMe && typeof update.status === "number" && update.status >= READ) {
          readElsewhere.set(chatJid, [...(readElsewhere.get(chatJid) ?? []), key.id]);
        }
        let message: Message | null = null;
        const edited = editedText(update);
        if (edited !== null) {
          const at = timestamp(update);
          message = this.store.editMessage(chatJid, key.id, edited, at)?.message ?? null;
        }
        if (key.fromMe && typeof update.status === "number") message = this.store.setAck(chatJid, key.id, update.status);
        if (typeof update.starred === "boolean") message = this.store.setStarred(chatJid, key.id, update.starred) ?? message;
        if (message) this.emit("update", { message, chat: this.store.getChat(chatJid)! });
      }
      for (const [chatJid, ids] of readElsewhere) this.readElsewhere(chatJid, ids);
    });
    // Etiquetas do WhatsApp Business: definições e associações mudadas no celular (e o eco das nossas).
    on("labels.edit", (label) => {
      if (this.store.applyWaLabel(label)) this.emit("reload");
    });
    on("labels.association", ({ type, association }) => {
      if (association.type !== "label_jid") return;
      const jid = this.canonical(association.chatId);
      const chat = this.store.applyWaAssociation(jid, association.labelId, type === "add");
      if (chat) this.emit("chat", chat);
    });
    // Recibos por participante (só grupos): quem recebeu, leu ou ouviu cada mensagem minha. Em 1:1 vem só o status acima.
    on("message-receipt.update", (list) => {
      for (const { key, receipt } of list) {
        const remote = key.remoteJid;
        // Em grupo, a leitura feita no celular chega como recibo com o meu próprio número.
        if (key.id && remote && isJidGroup(remote) === true && receipt.readTimestamp && this.isMe(receipt.userJid)) {
          this.readElsewhere(this.canonical(remote), [key.id]);
          continue;
        }
        if (!key.id || !key.fromMe || !remote || isJidGroup(remote) !== true || !receipt.userJid || this.isMe(receipt.userJid)) continue;
        const chatJid = this.canonical(remote);
        const ms = (v: unknown) => (v ? Number(v) * 1000 : null);
        const result = this.store.recordReceipt(chatJid, key.id, this.canonical(receipt.userJid), {
          deliveredAt: ms(receipt.receiptTimestamp),
          readAt: ms(receipt.readTimestamp),
          playedAt: ms(receipt.playedTimestamp),
        });
        if (!result) continue;
        this.emit("update", { message: result.message, chat: this.store.getChat(chatJid)! });
        // Lida por todos (menos eu): tique azul, como o celular.
        const id = key.id;
        void this.participants(chatJid)
          .then((people) => {
            const others = people.filter((p) => !p.me).length;
            if (!others || result.readCount < others) return;
            const read = this.store.setAck(chatJid, id, 4);
            if (read) this.emit("update", { message: read, chat: this.store.getChat(chatJid)! });
          })
          .catch(() => undefined);
      }
    });
  }

  /**
   * Conexão aberta: "Atualizando" até a fila offline acabar. Com sessão salva, o Baileys retém os eventos
   * (`ev.buffer()` ao criar o socket) até o aviso de fim, que quase nunca vem, ou até 30 s; a cada tique
   * soltamos o que estiver retido para as mensagens aparecerem conforme chegam. Soltar é o mesmo que o
   * Baileys já faz a cada nó ao vivo (`processNodeWithBuffer`) e no limite de 30 s: o retido sai uma vez
   * só e o que vier depois segue em lotes de 100 ms (`createBufferedFunction`).
   */
  private beginSync(sock: WASocket, me: string | null) {
    this.stopSyncTick();
    this.offlineCount = 0;
    this.openedAt = this.lastOfflineAt = Date.now();
    this.setState({ status: "conectado", qr: null, error: null, me, syncing: true, received: 0 });
    this.syncTimer = setInterval(() => this.syncTick(sock), this.syncTickMs);
    this.syncTimer.unref?.();
  }

  private syncTick(sock: WASocket) {
    if (this.sock !== sock || !this.state.syncing) return this.stopSyncTick();
    // Primeiro solta o retido: o que estava preso conta como recente antes de julgar a pausa.
    try {
      if (sock.ev.isBuffering()) sock.ev.flush();
    } catch (error) {
      this.diag(`erro ao soltar os eventos retidos da fila offline: ${error instanceof Error ? (error.stack ?? error.message) : error}`);
    }
    const now = Date.now();
    if (now - this.openedAt >= this.syncMaxMs) return this.endSync(sock, "teto");
    // Lote ainda gravando ou esperando a vez (fila `ordered` não vazia) também é atividade.
    if (this.backlog) this.lastOfflineAt = now;
    if (now - this.lastOfflineAt >= this.syncIdleMs) return this.endSync(sock, "inatividade");
    if (this.state.received !== this.offlineCount) this.setState({ received: this.offlineCount });
  }

  /**
   * Mensagens da fila offline ("append"), contadas ao sair do socket: só elas adiam o fim. As ao vivo
   * ("notify") e o eco dos envios deste aparelho não contam.
   */
  private countOffline(sock: WASocket, count: number) {
    // Lote atrasado de um socket que já caiu: é gravado, mas não mexe na fila da conexão nova.
    if (this.sock !== sock || count <= 0) return;
    // Depois do fim da fila: entrega atrasada, vale registrar uma a uma.
    if (!this.state.syncing) return this.diag(`${count} mensagem(ns) atrasada(s) depois da fila offline`);
    this.offlineCount += count;
    this.lastOfflineAt = Date.now();
  }

  private stopSyncTick() {
    if (this.syncTimer) clearInterval(this.syncTimer);
    this.syncTimer = null;
  }

  /**
   * Fim da fila: aviso do WhatsApp (`receivedPendingNotifications`), pausa sem mensagem nova ou teto.
   * No aviso não soltamos nada: o próprio Baileys já soltou e, na 1ª conexão, volta a reter para o histórico.
   */
  private endSync(sock: WASocket, reason: "aviso" | "inatividade" | "teto") {
    if (this.sock !== sock) return;
    this.stopSyncTick();
    if (!this.state.syncing) return;
    // Aviso (ou inatividade) com lote da fila ainda gravando: termina quando a fila `ordered` esvaziar.
    // O teto não espera: é a rede de segurança contra uma gravação presa.
    const pending = this.backlog;
    if (pending && reason !== "teto") {
      const retry = () => this.endSync(sock, reason);
      void pending.then(retry, retry);
      return;
    }
    const why =
      reason === "aviso"
        ? "aviso do WhatsApp"
        : reason === "inatividade"
          ? `inatividade: ${this.syncIdleMs / 1000} s sem mensagem nova`
          : `teto de ${this.syncMaxMs / 1000} s, sem aviso de fim`;
    this.diag(`fila offline terminou em ${Math.round((Date.now() - this.openedAt) / 1000)}s (${why}): ${this.offlineCount} mensagem(ns)`);
    this.setState({ syncing: false, received: this.offlineCount });
  }

  /**
   * O computador voltou da suspensão: a conexão antiga costuma estar morta sem aviso e só cairia no
   * próximo keepalive (até um minuto sem mensagens). Reconecta já; se já esperava para reconectar, não espera mais.
   */
  wake(reason = "O computador voltou da suspensão."): void {
    if (this.stopped) return;
    this.diag(reason);
    if (this.sock) {
      this.sock.end(new Error(reason));
      return;
    }
    // Sem socket: esperando a próxima tentativa ou presa antes de conectar. Recomeça já; a antiga é descartada.
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    void this.start();
  }

  private applyContact(c: { id?: string; lid?: string; phoneNumber?: string; name?: string; notify?: string; verifiedName?: string; imgUrl?: string | null }) {
    if (!c.id) return;
    if (c.lid && c.phoneNumber) this.learnLid(jidNormalizedUser(c.lid), jidNormalizedUser(c.phoneNumber));
    const raw = c.phoneNumber ?? c.id;
    if (!isConversation(raw) || isJidGroup(raw)) return;
    const jid = this.canonical(raw);
    // Foto trocada: a próxima consulta busca de novo.
    if ("imgUrl" in c) this.store.forgetPhoto(jid);
    const changed = this.store.setNames(jid, { saved: c.name, push: c.notify ?? c.verifiedName });
    const chat = changed ? this.store.getChat(jid) : null;
    if (chat && chat.lastAt > 0) this.emit("chat", chat);
  }

  /**
   * A cada 6 h: pede de novo ao WhatsApp a agenda completa (coleção de contatos do app state).
   * Recupera nomes que chegaram antes de a conversa existir ou foram salvos no celular depois. Só leitura.
   */
  private async backfillContacts(sock: WASocket) {
    // Guarda a hora da última sincronização; o antigo "1" conta como vencido.
    const last = Number(this.store.getSetting("contacts_backfill") ?? 0);
    if (this.sock !== sock || Date.now() - last < CONTACTS_RESYNC_MS) return;
    try {
      await sock.authState.keys.set({ "app-state-sync-version": { critical_unblock_low: null } });
      await sock.resyncAppState(["critical_unblock_low"], true);
      this.store.setSetting("contacts_backfill", String(Date.now()));
      this.emit("reload");
    } catch (error) {
      process.stderr.write(`[whatsapp] agenda não sincronizou: ${error instanceof Error ? error.message : error}\n`);
    }
  }

  /**
   * Relê do celular as respostas rápidas do WhatsApp Business. Zera a versão das coleções do app state
   * para receber o retrato completo (o que já existe é reaplicado sem efeito). Só leitura no celular.
   */
  /**
   * Força o celular a reenviar o app state "regular" (onde vivem as etiquetas do WhatsApp Business); os eventos
   * labels.* gravam o espelho. Devolve quantas etiquetas ativas existem depois disso.
   */
  async businessLabels(): Promise<{ found: number }> {
    const sock = this.ready();
    if (!(await this.hasAppStateKey(sock))) {
      await this.requestAppStateKey(sock);
      throw new Error("Falta a chave de sincronização do celular. Abra o WhatsApp no celular e tente de novo em instantes.");
    }
    await sock.authState.keys.set({ "app-state-sync-version": { regular: null } });
    await sock.resyncAppState(["regular"], false);
    return { found: this.store.listWaLabels().filter((l) => !l.deleted).length };
  }

  /** Associa/desassocia etiquetas do WhatsApp Business a uma conversa, no celular. Sem conexão ou chave, fica pendente. */
  async setChatLabels(jid: string, add: string[], remove: string[]): Promise<void> {
    const pending = this.pendingLabels.get(jid) ?? new Map<string, boolean>();
    for (const id of add) pending.set(id, true);
    for (const id of remove) pending.set(id, false);
    this.pendingLabels.set(jid, pending);
    if (this.sock) await this.pushLabels(this.sock);
  }

  private pendingLabels = new Map<string, Map<string, boolean>>();

  private async pushLabels(sock: WASocket): Promise<void> {
    for (const [jid, pending] of [...this.pendingLabels]) {
      const rawJid = this.store.lastMessageKey(jid)?.rawJid ?? jid;
      for (const [labelId, add] of [...pending]) {
        try {
          if (add) await sock.addChatLabel(rawJid, labelId);
          else await sock.removeChatLabel(rawJid, labelId);
        } catch (error) {
          if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(sock);
          throw error;
        }
        if (pending.get(labelId) === add) pending.delete(labelId);
      }
      if (!pending.size) this.pendingLabels.delete(jid);
    }
  }

  async businessQuickReplies(): Promise<{ shortcut: string; text: string }[]> {
    const sock = this.ready();
    if (!(await this.hasAppStateKey(sock))) {
      await this.requestAppStateKey(sock);
      throw new Error("Falta a chave de sincronização do celular. Abra o WhatsApp no celular e tente de novo em instantes.");
    }
    const found = new Map<string, QuickReplySync>();
    const listen = (q: QuickReplySync) => void found.set(q.id, q);
    quickReplyListeners.add(listen);
    try {
      const names = ["regular", "regular_low", "regular_high"] as const;
      await sock.authState.keys.set({ "app-state-sync-version": Object.fromEntries(names.map((n) => [n, null])) });
      await sock.resyncAppState([...names], false);
    } finally {
      quickReplyListeners.delete(listen);
    }
    return [...found.values()]
      .filter((q) => !q.deleted && q.shortcut.trim() && q.text.trim())
      .map((q) => ({ shortcut: q.shortcut.trim().replace(/^\//, ""), text: q.text }));
  }

  private ready(): WASocket {
    if (!this.sock || this.state.status !== "conectado") throw new Error("O WhatsApp não está conectado.");
    return this.sock;
  }

  /** `<ack class="message">` do servidor: sem `error` a mensagem chegou ao WhatsApp (um tique); com `error`, foi recusada. */
  private applyAck(attrs: Record<string, string | undefined>) {
    const id = attrs.id;
    if (!id) return;
    const waiting = this.pendingAcks.get(id);
    if (attrs.error) {
      if (waiting) {
        this.pendingAcks.delete(id);
        waiting.reject(new Error(ackError(attrs.error)));
      }
      return;
    }
    const late = this.abandoned.get(id);
    if (late) {
      // Confirmação atrasada de algo que já tinha saído da tela: a mensagem chegou, então volta.
      this.abandoned.delete(id);
      this.ingest(late, true);
    }
    const chatJid = waiting?.chatJid ?? (late?.key.remoteJid ? this.canonical(late.key.remoteJid, late.key.remoteJidAlt) : null);
    if (chatJid) {
      // `t` é o horário do servidor para esta mensagem: passa a valer no lugar do relógio deste computador,
      // com o mesmo limite das recebidas (nunca no futuro), para as duas seguirem a mesma régua.
      const moved = Number(attrs.t) > 0 && this.store.setSentAt(chatJid, id, arrivalAt(attrs.t));
      const message = this.store.setAck(chatJid, id, SERVER_ACK) ?? (moved ? this.store.getMessage(chatJid, id) : null);
      if (message) this.emit("update", { message, chat: this.store.getChat(chatJid)! });
    }
    if (waiting) {
      this.pendingAcks.delete(id);
      waiting.resolve();
    }
  }

  /** Mede e registra a tentativa (sucesso ou erro) no evento `delivery`; o erro continua subindo. */
  private async tracked(kind: string, jid: string, run: () => Promise<string | null>): Promise<string | null> {
    const startedAt = Date.now();
    try {
      await this.waitConnected();
      const id = await run();
      this.emit("delivery", { kind, jid, id, ok: true, ms: Date.now() - startedAt });
      return id;
    } catch (error) {
      // O log guarda o erro técnico; a tela recebe o motivo em português e o que fazer.
      const message = (error as Error).message;
      this.emit("delivery", { kind, jid, ok: false, ms: Date.now() - startedAt, error: message });
      throw new Error(sendErrorText(message));
    }
  }

  /**
   * Envio feito enquanto a conexão volta (queda de rede, a do WhatsApp de 50 em 50 min) espera ela reabrir,
   * em vez de falhar na hora. Sem conexão em `reconnectWaitMs`, falha com o motivo.
   */
  private waitConnected(): Promise<void> {
    if (this.sock && this.state.status === "conectado") return Promise.resolve();
    if (this.stopped || this.state.status === "qr" || this.state.status === "desconectado") {
      return Promise.reject(new Error("O WhatsApp não está conectado."));
    }
    return new Promise((resolve, reject) => {
      const finish = (ok: boolean) => {
        clearTimeout(timer);
        this.off("connection", onState);
        if (ok) resolve();
        else reject(new Error(OFFLINE_TIMEOUT));
      };
      const onState = (s: ConnectionState) => {
        if (s.status === "conectado" && this.sock) finish(true);
        else if (s.status === "qr" || s.status === "desconectado") finish(false);
      };
      const timer = setTimeout(() => finish(false), this.reconnectWaitMs);
      this.on("connection", onState);
    });
  }

  private failPending(reason: string) {
    for (const [id, waiting] of this.pendingAcks) {
      this.pendingAcks.delete(id);
      waiting.reject(new Error(reason));
    }
  }

  /**
   * Garante o envio: a mensagem só conta como enviada depois do ack do servidor. Sem ack a tempo, ou com
   * ack de erro, ela sai da conversa (para não parecer enviada) e o erro sobe até a tela.
   */
  private async confirm(sent: WAMessage | undefined): Promise<WAMessage> {
    const id = sent?.key.id;
    if (!sent || !id || !sent.key.remoteJid) throw new Error("O WhatsApp não devolveu a mensagem enviada.");
    const chatJid = this.canonical(sent.key.remoteJid, sent.key.remoteJidAlt);
    this.ingest(sent, true);
    try {
      await new Promise<void>((resolve, reject) => {
        const timer = setTimeout(() => {
          this.pendingAcks.delete(id);
          reject(new Error(`O WhatsApp não confirmou o recebimento em ${Math.round(this.ackTimeoutMs / 1000)} s. Confira a conexão e tente de novo.`));
        }, this.ackTimeoutMs);
        this.pendingAcks.set(id, {
          chatJid,
          resolve: () => (clearTimeout(timer), resolve()),
          reject: (e) => (clearTimeout(timer), reject(e)),
        });
      });
    } catch (error) {
      this.abandoned.set(id, sent);
      setTimeout(() => this.abandoned.delete(id), ABANDONED_TTL_MS).unref();
      if (this.store.deleteMessage(chatJid, id)) this.emit("remove", { chatJid, id, chat: this.store.getChat(chatJid)! });
      throw error;
    }
    return sent;
  }

  /** Citação e, com mensagens temporárias ligadas, o prazo (a mensagem some como as do celular). */
  private sendOptions(jid: string, quoted?: MessageKeyRef | null) {
    const ephemeral = this.store.getChat(jid)?.ephemeral;
    return { ...quotedOption(jid, quoted), ...(ephemeral ? { ephemeralExpiration: ephemeral } : {}) };
  }

  /** Texto. Só resolve depois do ack do servidor; devolve o id enviado. */
  async send(jid: string, text: string, opts: SendOptions = {}): Promise<string | null> {
    return this.tracked("texto", jid, () => this.sendText(jid, text, opts));
  }

  private async sendText(jid: string, text: string, opts: SendOptions): Promise<string | null> {
    const sock = this.ready();
    // "Reenviar" de algo que o WhatsApp confirmou depois de a tela dar como falha: já saiu, não manda de novo.
    if (opts.id && (this.store.getMessage(jid, opts.id)?.ack ?? 0) >= SERVER_ACK) return opts.id;
    const all = opts.mentionAll && isJidGroup(jid);
    // "@todos": marca o grupo (nonJidMentions) e menciona cada participante, para todos serem
    // notificados também nos aparelhos que ainda não conhecem a menção ao grupo.
    const everyone = all ? (await this.groupInfo(jid)).participants.map((p) => p.id).filter((id) => !this.isMe(id)) : [];
    const list = [...new Set([...(opts.mentions ?? []), ...everyone])];
    const mentions = list.length || all ? { ...(list.length ? { mentions: list } : {}), ...(all ? { mentionAll: true } : {}) } : {};
    // Prévia do primeiro link (título, descrição e miniatura), como o WhatsApp faz ao digitar.
    const preview = await sendPreview(text).catch(() => null);
    const sent = await sock.sendMessage(
      jid,
      { text, ...mentions, ...(preview ? { linkPreview: preview } : {}), ...forwardedContext(opts) },
      { ...this.sendOptions(jid, opts.quoted), ...(opts.id ? { messageId: opts.id } : {}) },
    );
    return (await this.confirm(sent)).key.id ?? null;
  }

  /** Enquete; `multiple` deixa marcar mais de uma opção. */
  async sendPoll(jid: string, question: string, options: string[], multiple: boolean): Promise<string | null> {
    return this.tracked("enquete", jid, async () => {
      const sent = await this.ready().sendMessage(jid, { poll: { name: question, values: options, selectableCount: multiple ? 0 : 1 } }, this.sendOptions(jid));
      return (await this.confirm(sent)).key.id ?? null;
    });
  }

  /** Meu voto (lista vazia tira o voto). Vai cifrado como o do celular e já conta aqui. */
  async votePoll(jid: string, pollId: string, options: string[]): Promise<Message | null> {
    const sock = this.ready();
    const ref = this.store.pollRef(jid, pollId);
    if (!ref) throw new Error("Enquete não encontrada.");
    if (!ref.poll.secret) throw new Error("Esta enquete chegou antes desta versão do app; vote pelo celular.");
    const valid = options.filter((o) => ref.poll.options.includes(o));
    if (ref.poll.selectable === 1 && valid.length > 1) throw new Error("Esta enquete aceita só uma opção.");
    // A cifra usa os JIDs como a conversa endereça: LID ou número.
    const lidMode = await this.pollUsesLid(jid, ref.rawJid);
    const me = sock.user!;
    const myJid = jidNormalizedUser(lidMode && me.lid ? me.lid : me.id);
    // Quem criou, na mesma forma (o par número/LID vem do mapa, quando conhecido).
    const author = jidNormalizedUser(ref.participant ?? ref.rawJid);
    const authorAlt = isLidUser(author) ? this.store.pnForLid(author) : this.store.lidForPn(author);
    const creator = ref.fromMe ? myJid : (isLidUser(author) === lidMode ? author : (authorAlt ?? author));
    const vote = encryptVote(valid, { secret: Buffer.from(ref.poll.secret, "base64"), pollId, creator, voter: myJid });
    // Conversa 1:1 em LID: o voto segue para o LID do contato (como o WhatsApp Web), para o outro lado ver
    // o remetente no mesmo JID da cifra. Em grupo, o participant da chave vai na mesma forma do criador.
    const group = isJidGroup(ref.rawJid) === true;
    const peerLid = group ? null : isLidUser(ref.rawJid) ? ref.rawJid : this.store.lidForPn(jidNormalizedUser(ref.rawJid));
    const destination = !group && lidMode && peerLid ? peerLid : ref.rawJid;
    console.info(`Voto da enquete ${pollId}: criador ${creator}, votante ${myJid}, destino ${destination}.`);
    await sock.relayMessage(
      destination,
      {
        pollUpdateMessage: {
          pollCreationMessageKey: { remoteJid: destination, id: pollId, fromMe: ref.fromMe, ...(group ? { participant: creator } : {}) },
          vote,
          senderTimestampMs: Date.now(),
        },
      },
      // Como o WhatsApp Web: o voto vai marcado como de enquete; sem isso o servidor não entrega aos outros aparelhos.
      { additionalNodes: [{ tag: "meta", attrs: { polltype: "vote" } }] },
    );
    const message = this.store.recordVote(jid, pollId, "me", valid);
    if (message) this.emit("update", { message, chat: this.store.getChat(jid)! });
    return message;
  }

  async sendLocation(jid: string, place: { lat: number; lng: number; name?: string; address?: string }): Promise<string | null> {
    return this.tracked("local", jid, async () => {
      const location = { degreesLatitude: place.lat, degreesLongitude: place.lng, ...(place.name ? { name: place.name } : {}), ...(place.address ? { address: place.address } : {}) };
      const sent = await this.ready().sendMessage(jid, { location }, this.sendOptions(jid));
      return (await this.confirm(sent)).key.id ?? null;
    });
  }

  async sendContacts(jid: string, contacts: { name: string; phone: string }[]): Promise<string | null> {
    return this.tracked("contato", jid, async () => {
      const cards = contacts.map((c) => ({ displayName: c.name, vcard: buildVcard(c.name, c.phone) }));
      const displayName = cards.length === 1 ? cards[0].displayName : `${cards.length} contatos`;
      const sent = await this.ready().sendMessage(jid, { contacts: { displayName, contacts: cards } }, this.sendOptions(jid));
      return (await this.confirm(sent)).key.id ?? null;
    });
  }

  /** Chave de uma mensagem guardada, no formato do WhatsApp. */
  private keyOf(jid: string, id: string) {
    const ref = this.store.messageKey(jid, id);
    if (!ref) throw new Error("Mensagem não encontrada.");
    return { remoteJid: ref.rawJid, id, fromMe: ref.fromMe, ...(ref.participant ? { participant: ref.participant } : {}) };
  }

  /**
   * Mídia expirada no servidor do WhatsApp: pede ao celular para subir o arquivo de novo e grava o
   * caminho novo. Só funciona com o celular online e se ele ainda tiver o arquivo.
   */
  async reuploadMedia(jid: string, id: string, ref: MediaRef): Promise<{ directPath: string; url: string }> {
    const sock = this.ready();
    const field = `${ref.type}Message`;
    const message: WAMessage = {
      key: this.keyOf(jid, id),
      message: { [field]: { mediaKey: Buffer.from(ref.mediaKey, "base64"), directPath: ref.directPath, url: ref.url, mimetype: ref.mimetype } },
    };
    let timer: NodeJS.Timeout | undefined;
    const timeout = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error("O celular não respondeu. Deixe-o online com o WhatsApp aberto e tente de novo.")), REUPLOAD_WAIT);
    });
    let updated: WAMessage;
    try {
      updated = await Promise.race([sock.updateMediaMessage(message), timeout]);
    } catch (error) {
      if ((error as { output?: { statusCode?: number } }).output?.statusCode === 404) {
        throw new Error("O celular não tem mais esta mídia.");
      }
      throw error;
    } finally {
      clearTimeout(timer);
    }
    const content = (updated.message as Record<string, { directPath?: string | null; url?: string | null }> | null | undefined)?.[field];
    if (!content?.directPath || !content.url) throw new Error("O celular não devolveu a mídia.");
    this.store.updateMediaPath(jid, id, content.directPath, content.url);
    return { directPath: content.directPath, url: content.url };
  }

  /**
   * Pede ao celular até `count` mensagens anteriores à mais antiga guardada. A resposta não volta aqui:
   * chega depois pelo "messaging-history.set" (tipo ON_DEMAND), que já grava e avisa a tela com "reload".
   * Devolve false quando não há mensagem guardada para servir de ponto de partida.
   */
  async fetchOlder(jid: string, count = HISTORY_PAGE): Promise<boolean> {
    const sock = this.ready();
    const oldest = this.store.oldestMessageKey(jid);
    if (!oldest) return false;
    await sock.fetchMessageHistory(count, this.keyOf(jid, oldest.id), oldest.at);
    return true;
  }

  /** Estrela: vai para o celular pela sincronização; sem a chave, fica só aqui. Devolve se sincronizou. */
  async star(jid: string, id: string, starred: boolean): Promise<boolean> {
    const key = this.keyOf(jid, id);
    let synced = true;
    try {
      await this.ready().chatModify({ star: { messages: [{ id, fromMe: key.fromMe }], star: starred } }, key.remoteJid);
    } catch (error) {
      synced = false;
      if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey && this.sock) await this.requestAppStateKey(this.sock).catch(() => undefined);
    }
    const message = this.store.setStarred(jid, id, starred);
    if (message) this.emit("update", { message, chat: this.store.getChat(jid)! });
    return synced;
  }

  /** Fixa para todos por `seconds` (24 h, 7 ou 30 dias) ou desafixa (null). */
  async pinMessage(jid: string, id: string, seconds: number | null): Promise<void> {
    const key = this.keyOf(jid, id);
    await this.ready().sendMessage(jid, seconds ? { pin: key, type: proto.PinInChat.Type.PIN_FOR_ALL, time: seconds as 86400 } : { pin: key, type: proto.PinInChat.Type.UNPIN_FOR_ALL });
    const chat = this.store.setPin(jid, id, seconds ? Date.now() + seconds * 1000 : null);
    if (chat) this.emit("chat", chat);
  }

  private readElsewhere(chatJid: string, ids: string[], untilAt?: number): void {
    if (!this.store.markReadElsewhere(chatJid, ids, untilAt)) return;
    const chat = this.store.getChat(chatJid);
    if (chat) this.emit("read", chat);
  }

  /** Últimas mensagens da conversa: o WhatsApp exige ao arquivar ou marcar como lida/não lida. */
  private lastMessages(jid: string) {
    const last = this.store.lastMessageKey(jid);
    if (!last) return null;
    const key = { remoteJid: last.rawJid, id: last.id, fromMe: last.fromMe, ...(last.participant ? { participant: last.participant } : {}) };
    return { rawJid: last.rawJid, lastMessages: [{ key, messageTimestamp: Math.floor(last.at / 1000) }] };
  }

  /** Marca como lida/não lida também no celular. Cortesia: sem a chave, vale só aqui. */
  async syncUnread(jid: string, unread: boolean): Promise<void> {
    const last = this.lastMessages(jid);
    if (!this.sock || !last) return;
    try {
      await this.sock.chatModify({ markRead: !unread, lastMessages: last.lastMessages }, last.rawJid);
    } catch (error) {
      if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(this.sock).catch(() => undefined);
      throw error;
    }
  }

  async setBlocked(jid: string, blocked: boolean): Promise<void> {
    if (isJidGroup(jid)) throw new Error("Grupos não podem ser bloqueados.");
    await this.ready().updateBlockStatus(jid, blocked ? "block" : "unblock");
    if (blocked) this.blocked.add(jid);
    else this.blocked.delete(jid);
  }

  /** Liga (segundos) ou desliga (0) as mensagens temporárias para todos da conversa. */
  async setEphemeral(jid: string, seconds: number): Promise<void> {
    const sock = this.ready();
    if (isJidGroup(jid)) await sock.groupToggleEphemeral(jid, seconds);
    else {
      const sent = await sock.sendMessage(jid, { disappearingMessagesInChat: seconds || false });
      if (sent) this.ingest(sent, true);
    }
    const chat = this.store.setEphemeral(jid, seconds || null);
    if (chat) this.emit("chat", chat);
  }

  /** Número tem WhatsApp? Devolve o JID da conversa ou null. */
  async checkNumber(digits: string): Promise<string | null> {
    const [hit] = (await this.ready().onWhatsApp(`${digits}@s.whatsapp.net`)) ?? [];
    return hit?.exists ? jidNormalizedUser(hit.jid) : null;
  }

  /** Grava na conta e pede para ir à agenda do celular. Sem as chaves de sincronização, pede de novo e devolve o erro. */
  async syncContact(jid: string, fullName: string, firstName: string): Promise<void> {
    const sock = this.ready();
    const lid = this.store.lidForPn(jid);
    await this.withAppStateKey(sock, () => sock.addOrEditContact(jid, { fullName, firstName, saveOnPrimaryAddressbook: true, ...(lid ? { lidJid: lid } : {}) }));
  }

  async removeContact(jid: string): Promise<void> {
    const sock = this.ready();
    await this.withAppStateKey(sock, () => sock.removeContact(jid));
  }

  private async withAppStateKey(sock: WASocket, run: () => Promise<unknown>): Promise<void> {
    try {
      await run();
    } catch (error) {
      if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(sock).catch(() => undefined);
      throw error;
    }
  }

  /** Conversa de um participante (pode vir como LID): o número quando conhecido. */
  conversationOf(jid: string): string {
    return this.canonical(jid);
  }

  async createGroup(subject: string, participants: string[]): Promise<string> {
    const meta = await this.ready().groupCreate(subject, participants);
    this.store.ensureChat(meta.id, { status: "aberta" });
    this.store.setNames(meta.id, { saved: meta.subject || subject });
    return meta.id;
  }

  async updateParticipants(jid: string, participants: string[], action: ParticipantAction): Promise<ParticipantResult[]> {
    const results = await this.ready().groupParticipantsUpdate(jid, participants, action);
    this.groupCache.delete(jid);
    return results.map((r) => ({
      jid: r.jid ?? "",
      ok: r.status === "200",
      reason: r.status === "200" ? null : (PARTICIPANT_ERRORS[r.status] ?? `recusado pelo WhatsApp (${r.status})`),
    }));
  }

  async updateGroupInfo(jid: string, info: { subject?: string; description?: string }): Promise<void> {
    const sock = this.ready();
    if (info.subject !== undefined) {
      await sock.groupUpdateSubject(jid, info.subject);
      this.setGroupName(jid, info.subject);
    }
    if (info.description !== undefined) await sock.groupUpdateDescription(jid, info.description || undefined);
    this.groupCache.delete(jid);
  }

  /**
   * Troca (JPEG já redimensionado pela tela) ou remove (null) a foto do grupo. Só admin consegue; o WhatsApp recusa o resto.
   * O `updateProfilePicture` do Baileys exige jimp/sharp para redimensionar, que não estão instalados, então o IQ vai direto.
   */
  async setGroupPhoto(jid: string, jpeg: Buffer | null): Promise<void> {
    if (!isJidGroup(jid)) throw new Error("Só grupos têm foto editável aqui.");
    const sock = this.ready();
    await sock.query({
      tag: "iq",
      attrs: { to: S_WHATSAPP_NET, type: "set", xmlns: "w:profile:picture", target: jid },
      ...(jpeg ? { content: [{ tag: "picture", attrs: { type: "image" }, content: jpeg }] } : {}),
    });
    this.store.forgetPhoto(jid);
    this.groupCache.delete(jid);
  }

  /** Sai do grupo: os participantes veem o aviso de saída. A conversa continua aqui, só leitura. */
  async leaveGroup(jid: string): Promise<void> {
    if (!isJidGroup(jid)) throw new Error("Só dá para sair de grupos.");
    await this.ready().groupLeave(jid);
    this.groupCache.delete(jid);
  }

  /** Apaga a conversa também no celular. Cortesia: sem a chave de sincronização, vale só aqui. */
  async syncDeleteChat(jid: string): Promise<void> {
    const last = this.lastMessages(jid);
    if (!this.sock || !last) return;
    try {
      await this.sock.chatModify({ delete: true, lastMessages: last.lastMessages }, last.rawJid);
    } catch (error) {
      if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(this.sock).catch(() => undefined);
      throw error;
    }
  }

  /** Aceita o convite de grupo recebido numa mensagem. Devolve o JID do grupo. */
  async acceptInvite(jid: string, id: string): Promise<string> {
    const extra = this.store.messageExtra(jid, id);
    if (extra?.type !== "invite") throw new Error("Esta mensagem não é um convite de grupo.");
    if (extra.expiration && extra.expiration < Date.now()) throw new Error("O convite venceu. Peça um novo a quem enviou.");
    const key = this.keyOf(jid, id);
    await this.ready().groupAcceptInviteV4(key, {
      groupJid: extra.groupJid,
      inviteCode: extra.code,
      inviteExpiration: Math.floor((extra.expiration ?? Date.now() + 86400_000) / 1000),
      groupName: extra.groupName ?? undefined,
    });
    this.store.ensureChat(extra.groupJid, { status: "aberta" });
    if (extra.groupName) this.store.setNames(extra.groupJid, { saved: extra.groupName });
    return extra.groupJid;
  }

  /** Apaga para todos (só mensagens enviadas por mim). */
  async deleteForEveryone(ref: MessageKeyRef): Promise<void> {
    await this.ready().sendMessage(ref.rawJid, { delete: { remoteJid: ref.rawJid, id: ref.id, fromMe: true } });
  }

  /** Apaga para mim também no celular e nos outros aparelhos (sincronização do WhatsApp). */
  async deleteForMe(ref: MessageKeyRef): Promise<void> {
    await this.ready().chatModify(
      {
        deleteForMe: {
          deleteMedia: false,
          key: { remoteJid: ref.rawJid, id: ref.id, fromMe: ref.fromMe, ...(ref.participant ? { participant: ref.participant } : {}) },
          timestamp: Math.floor(ref.at / 1000),
        },
      },
      ref.rawJid,
    );
  }

  /** Chave de uma mensagem minha, depois de conferir o prazo do WhatsApp para editá-la. */
  private sentKey(jid: string, id: string) {
    const message = this.store.getMessage(jid, id);
    const key = this.store.messageKey(jid, id);
    if (!message || !key) throw new Error("Mensagem não encontrada.");
    const error = sentChangeError({ ...message, deletedAt: message.deleted ? 1 : null }, "edit");
    if (error) throw new Error(error);
    return { remoteJid: key.rawJid, id, fromMe: true };
  }

  async editSent(jid: string, id: string, text: string): Promise<void> {
    await this.ready().sendMessage(jid, { text, edit: this.sentKey(jid, id) });
    const result = this.store.editMessage(jid, id, text);
    if (result) this.emit("update", result);
  }

  /** Passa a receber "digitando" deste contato. Cortesia: falha não atrapalha. */
  async watchPresence(jid: string): Promise<void> {
    await this.sock?.presenceSubscribe(jid).catch(() => undefined);
  }

  async typing(jid: string, state: "composing" | "paused"): Promise<void> {
    await this.sock?.sendPresenceUpdate(state, jid).catch(() => undefined);
  }

  /** Emoji vazio tira a reação. */
  async react(jid: string, id: string, emoji: string): Promise<void> {
    const sock = this.ready();
    const key = this.store.messageKey(jid, id);
    if (!key) throw new Error("Mensagem não encontrada.");
    await sock.sendMessage(jid, {
      react: { text: emoji, key: { remoteJid: key.rawJid, id, fromMe: key.fromMe, ...(key.participant ? { participant: key.participant } : {}) } },
    });
    const message = this.store.setReaction(jid, id, "me", emoji);
    if (message) this.emit("update", { message, chat: this.store.getChat(jid)! });
  }

  /** Metadados do grupo (cache de 5 min: o "@" consulta a cada conversa aberta). */
  private groupCache = new Map<string, { at: number; data: Awaited<ReturnType<WASocket["groupMetadata"]>> }>();
  private async groupInfo(jid: string) {
    const hit = this.groupCache.get(jid);
    if (hit && Date.now() - hit.at < GROUP_TTL_MS) return hit.data;
    const data = await this.ready().groupMetadata(jid);
    this.groupCache.set(jid, { at: Date.now(), data });
    this.setGroupName(jid, data.subject);
    return data;
  }

  /**
   * Metadados para o Baileys no envio a grupo, sem rede quando já estão guardados. Os eventos de grupo
   * descartam a entrada, então ela vale mais que a do "@" (30 min, rede de segurança caso um evento se
   * perca). Ausente ou vencida, busca de novo e guarda; falha vira undefined e o Baileys segue sozinho
   * (ex.: grupo de que o usuário saiu).
   */
  private async cachedGroup(jid: string) {
    const hit = this.groupCache.get(jid);
    if (hit && Date.now() - hit.at < SEND_GROUP_TTL_MS) return hit.data;
    try {
      return await this.groupInfo(jid);
    } catch {
      return undefined;
    }
  }

  async participants(jid: string): Promise<Participant[]> {
    if (!isJidGroup(jid)) return [];
    const meta = await this.groupInfo(jid);
    return meta.participants
      .map((p) => {
        const alt = p.phoneNumber ?? null;
        const canonical = this.canonical(p.id, alt);
        return {
          jid: p.id,
          name: this.nameOf(p.id, alt) ?? "Participante",
          phone: isPnUser(canonical) ? canonical.split("@")[0] : null,
          admin: !!p.admin,
          me: this.isMe(p.id),
        };
      })
      .sort((a, b) => Number(b.me) - Number(a.me) || Number(b.admin) - Number(a.admin) || a.name.localeCompare(b.name, "pt-BR"));
  }

  /** Recado do contato e, em grupo, descrição e participantes. O que for privado volta null. */
  async profile(jid: string): Promise<Profile> {
    const sock = this.ready();
    if (isJidGroup(jid)) {
      const meta = await this.groupInfo(jid);
      const participants = await this.participants(jid);
      return {
        about: null,
        aboutAt: null,
        blocked: false,
        group: {
          subject: meta.subject,
          description: meta.desc?.trim() || null,
          createdAt: meta.creation ? meta.creation * 1000 : null,
          size: meta.size ?? meta.participants.length,
          participants,
          meAdmin: participants.some((p) => p.me && p.admin),
          restrict: !!meta.restrict,
        },
      };
    }
    const list = await sock.fetchStatus(jid).catch(() => undefined);
    const status = (list?.[0] as { status?: { status?: string | null; setAt?: Date } } | undefined)?.status;
    const about = typeof status?.status === "string" && status.status.trim() ? status.status.trim() : null;
    const setAt = status?.setAt instanceof Date && status.setAt.getTime() > 0 ? status.setAt.getTime() : null;
    return { about, aboutAt: about ? setAt : null, blocked: this.blocked.has(this.canonical(jid)), group: null };
  }

  /** URL temporária da foto de perfil; null = sem foto ou foto privada. Erro de rede sobe. */
  async photoUrl(jid: string, full = false): Promise<string | null> {
    try {
      return (await this.ready().profilePictureUrl(jid, full ? "image" : "preview", 10_000)) ?? null;
    } catch (error) {
      const code = (error as { output?: { statusCode?: number } })?.output?.statusCode;
      // 404 = sem foto; 401/403 = privacidade.
      if (code === 404 || code === 401 || code === 403) return null;
      if (/item-not-found|not-authorized|forbidden/i.test(String((error as Error)?.message))) return null;
      throw error;
    }
  }

  /** Envia anexo; o tipo da mensagem (imagem, vídeo, voz, documento) sai do mimetype. Devolve o id enviado. */
  async sendMedia(jid: string, file: OutgoingFile, opts: SendOptions = {}): Promise<string | null> {
    const kind = file.sticker ? "figurinha" : file.ptt ? "voz" : file.mimetype.split("/")[0] === "image" ? "imagem" : file.mimetype.startsWith("video/") ? "vídeo" : file.mimetype.startsWith("audio/") ? "áudio" : "arquivo";
    return this.tracked(kind, jid, () => this.sendFile(jid, file, opts));
  }

  /**
   * Álbum: várias fotos/vídeos que o celular do destinatário agrupa numa bolha só. Como o WhatsApp Web:
   * primeiro um `albumMessage` com as contagens, depois cada mídia com `messageAssociation` apontando
   * para a chave do cabeçalho. A citação vai só na primeira mídia. Devolve os ids das mídias.
   */
  async sendAlbum(jid: string, files: OutgoingFile[], opts: SendOptions = {}): Promise<string[]> {
    const ids: string[] = [];
    await this.tracked("álbum", jid, async () => {
      const sock = this.ready();
      const counts = albumCounts(files.map((f) => f.mimetype));
      const header = await sock.sendMessage(jid, { album: counts }, this.sendOptions(jid, null));
      const parent = header?.key;
      if (!parent?.id || !parent.remoteJid) throw new Error("O WhatsApp não devolveu o cabeçalho do álbum.");
      const albumParentKey = { remoteJid: parent.remoteJid, id: parent.id, fromMe: true };
      for (const [i, file] of files.entries()) {
        const sent = await this.confirm(
          await sock.sendMessage(jid, { ...this.fileContent(file), albumParentKey, ...forwardedContext(opts) }, this.sendOptions(jid, i === 0 ? opts.quoted : null)),
        );
        if (sent.key.id) ids.push(sent.key.id);
      }
      return parent.id;
    });
    return ids;
  }

  /** Conteúdo de mídia como o `sendMessage` do Baileys espera, pelo mimetype. */
  private fileContent(file: OutgoingFile) {
    const { body, fileName } = file;
    const caption = file.caption?.trim() || undefined;
    const base = file.mimetype.split(";")[0];
    const preview = {
      ...(file.width && file.height ? { width: file.width, height: file.height } : {}),
      // Visualização única não leva miniatura: ela apareceria na bolha antes de abrir.
      ...(file.thumbnail?.length && !file.viewOnce ? { jpegThumbnail: file.thumbnail.toString("base64") } : {}),
    };
    return file.sticker
      ? { sticker: body, mimetype: "image/webp" }
      : file.ptt
      ? { audio: body, ptt: true, mimetype: "audio/ogg; codecs=opus", ...(file.seconds ? { seconds: Math.round(file.seconds) } : {}), ...(file.waveform?.length ? { waveform: Uint8Array.from(file.waveform) } : {}) }
      : base.startsWith("image/") && base !== "image/gif" && base !== "image/svg+xml"
        ? { image: body, mimetype: base, caption, ...preview }
        : base === "video/mp4"
          ? { video: body, mimetype: base, caption, ...preview, ...(file.seconds ? { seconds: Math.round(file.seconds) } : {}) }
          : base.startsWith("audio/")
            ? { audio: body, mimetype: base }
            : { document: body, mimetype: base || "application/octet-stream", fileName, caption };
  }

  private async sendFile(jid: string, file: OutgoingFile, opts: SendOptions): Promise<string | null> {
    const sock = this.ready();
    const content = this.fileContent(file);
    if (file.viewOnce) {
      if (!("image" in content || "video" in content || ("audio" in content && file.ptt))) {
        throw new Error("Visualização única só vale para foto, vídeo e mensagem de voz.");
      }
      return this.sendViewOnce(sock, jid, content, opts);
    }
    const sent = await this.confirm(await sock.sendMessage(jid, { ...content, ...forwardedContext(opts) }, this.sendOptions(jid, opts.quoted)));
    return sent.key.id ?? null;
  }

  /**
   * Visualização única como o WhatsApp Web monta: `viewOnceMessageV2` (voz: `V2Extension`) com `viewOnce` na
   * própria mídia. O embrulho antigo (`viewOnceMessage`) que o `sendMessage` do Baileys usa passa pelo servidor,
   * mas os aparelhos atuais descartam a mensagem (fica com um tique só).
   */
  private async sendViewOnce(sock: WASocket, jid: string, content: Parameters<WASocket["sendMessage"]>[1], opts: SendOptions): Promise<string | null> {
    const userJid = sock.user?.id;
    if (!userJid) throw new Error("Conta do WhatsApp ainda não identificada.");
    const inner = await generateWAMessageContent(content, { upload: sock.waUploadToServer, logger, jid });
    const type = getContentType(inner);
    if (!type) throw new Error("Não foi possível montar a mídia.");
    (inner[type] as { viewOnce?: boolean | null }).viewOnce = true;
    const wrapped = type === "audioMessage" ? { viewOnceMessageV2Extension: { message: inner } } : { viewOnceMessageV2: { message: inner } };
    const full = generateWAMessageFromContent(jid, wrapped, { userJid, ...this.sendOptions(jid, opts.quoted) });
    // Como o WhatsApp Web: o stanza leva <meta view_once="true"/> (PR WhiskeySockets/Baileys#2837); o mediatype no
    // <enc> vem do patch em patches/@whiskeysockets__baileys@7.0.0-rc14.patch.
    await sock.relayMessage(jid, full.message!, { messageId: full.key.id!, additionalNodes: [{ tag: "meta", attrs: { view_once: "true" } }] });
    const sent = await this.confirm(full);
    return sent.key.id ?? null;
  }

  async markRead(keys: { id: string; rawJid: string; participant: string | null }[]): Promise<void> {
    if (!this.sock || !keys.length) return;
    await this.sock.readMessages(
      keys.map((k) => ({ remoteJid: k.rawJid, id: k.id, fromMe: false, ...(k.participant ? { participant: k.participant } : {}) })),
    );
  }

  /** Arquiva ou desarquiva também no celular. Sem conexão ou sem a chave, fica pendente. */
  async setArchived(jid: string, archived: boolean): Promise<void> {
    this.pendingArchive.set(jid, archived);
    if (this.sock) await this.pushArchives(this.sock);
  }

  /** Silencia ou reativa também no celular. Sem conexão ou sem a chave, fica pendente. */
  async setMuted(jid: string, until: number | null): Promise<void> {
    this.pendingMute.set(jid, until);
    if (this.sock) await this.pushMutes(this.sock);
  }

  private async pushMutes(sock: WASocket): Promise<void> {
    for (const [jid, until] of [...this.pendingMute]) {
      const rawJid = this.store.lastMessageKey(jid)?.rawJid ?? jid;
      try {
        // No WhatsApp, "sempre" é -1; o resto é o fim em ms.
        await sock.chatModify({ mute: until === null ? null : until >= MUTE_FOREVER ? -1 : until }, rawJid);
      } catch (error) {
        if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(sock);
        throw error;
      }
      if (this.pendingMute.get(jid) === until) this.pendingMute.delete(jid);
    }
  }

  /** Fixa ou desafixa a conversa também no celular (lá o limite é 3). Sem conexão ou sem a chave, fica pendente. */
  async setChatPinned(jid: string, pinned: boolean): Promise<void> {
    this.pendingPin.set(jid, pinned);
    if (this.sock) await this.pushPins(this.sock);
  }

  private async pushPins(sock: WASocket): Promise<void> {
    for (const [jid, pinned] of [...this.pendingPin]) {
      const rawJid = this.store.lastMessageKey(jid)?.rawJid ?? jid;
      try {
        await sock.chatModify({ pin: pinned }, rawJid);
      } catch (error) {
        if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(sock);
        throw error;
      }
      if (this.pendingPin.get(jid) === pinned) this.pendingPin.delete(jid);
    }
  }

  /** O WhatsApp pede a última mensagem da conversa junto com o arquivar. */
  private async pushArchives(sock: WASocket): Promise<void> {
    for (const [jid, archived] of [...this.pendingArchive]) {
      const last = this.store.lastMessageKey(jid);
      if (last) {
        const key = { remoteJid: last.rawJid, id: last.id, fromMe: last.fromMe, ...(last.participant ? { participant: last.participant } : {}) };
        try {
          await sock.chatModify({ archive: archived, lastMessages: [{ key, messageTimestamp: Math.floor(last.at / 1000) }] }, last.rawJid);
        } catch (error) {
          if ((error as { data?: { isMissingKey?: boolean } }).data?.isMissingKey) await this.requestAppStateKey(sock);
          throw error;
        }
      }
      if (this.pendingArchive.get(jid) === archived) this.pendingArchive.delete(jid);
    }
  }

  /**
   * Arquivar e fixar viajam no "estado do app", cifrado com uma chave que o celular troca de tempos
   * em tempos. Sem a chave atual, nada vai nem vem: pede ao celular. Com ela, envia o que ficou
   * pendente e relê o arquivamento inteiro do celular (o histórico inicial não traz isso direito).
   */
  private async syncArchives(sock: WASocket): Promise<void> {
    if (this.sock !== sock) return;
    try {
      if (!(await this.hasAppStateKey(sock))) return void (await this.requestAppStateKey(sock));
      await this.pushArchives(sock);
      await this.pushMutes(sock);
      await this.pushPins(sock);
      await sock.authState.keys.set({ "app-state-sync-version": { regular_low: null } });
      await sock.resyncAppState(["regular_low"], false);
    } catch (error) {
      console.warn(`Sincronizar arquivadas com o celular falhou: ${(error as Error).message}`);
    }
  }

  private async hasAppStateKey(sock: WASocket): Promise<boolean> {
    const id = sock.authState.creds.myAppStateKeyId;
    if (!id) return false;
    const found = await sock.authState.keys.get("app-state-sync-key", [id]);
    return !!found[id];
  }

  /** Chaves que faltaram ao decifrar o estado do app: pede todas de uma vez ao celular, uma vez por conexão. */
  private askKeys(ids: string[]) {
    for (const id of ids) {
      if (this.askedKeys.has(id)) continue;
      this.askedKeys.add(id);
      this.keysToAsk.add(id);
    }
    const sock = this.sock;
    if (!sock || !this.keysToAsk.size || this.keyTimer) return;
    this.keyTimer = setTimeout(() => {
      this.keyTimer = null;
      const batch = [...this.keysToAsk];
      this.keysToAsk.clear();
      if (this.sock !== sock || !batch.length) return;
      void this.requestAppStateKey(sock, batch).catch((e: Error) => {
        batch.forEach((id) => this.askedKeys.delete(id));
        console.warn(`Pedir chaves de sincronização falhou: ${e.message}`);
      });
    }, 2000);
  }

  /**
   * Pede ao celular chaves do estado do app; elas voltam numa mensagem que o Baileys guarda sozinho.
   * A atual vai por último: o Baileys passa a usar a última chave recebida para enviar.
   */
  private async requestAppStateKey(sock: WASocket, others: string[] = []): Promise<void> {
    const id = sock.authState.creds.myAppStateKeyId;
    const me = sock.authState.creds.me?.id;
    const keyIds = [...others.filter((k) => k !== id), ...(id ? [id] : [])];
    if (!me || !keyIds.length) return;
    // Já vão neste pedido: o lote de `askKeys` não repete (hasAppStateKey também passa por `onMissing`).
    for (const k of keyIds) {
      this.askedKeys.add(k);
      this.keysToAsk.delete(k);
    }
    console.warn(`Chaves de sincronização ${keyIds.join(", ")} ausentes; pedindo ao celular.`);
    await sock.relayMessage(
      jidNormalizedUser(me),
      {
        protocolMessage: {
          type: proto.Message.ProtocolMessage.Type.APP_STATE_SYNC_KEY_REQUEST,
          appStateSyncKeyRequest: { keyIds: keyIds.map((k) => ({ keyId: Buffer.from(k, "base64") })) },
        },
      },
      { additionalAttributes: { category: "peer", push_priority: "high_force" }, additionalNodes: [{ tag: "meta", attrs: { appdata: "default" } }] },
    );
  }

  /** Desconecta este aparelho do WhatsApp e volta a mostrar o QR. */
  async logout(): Promise<void> {
    this.stopped = true;
    const stops = this.stops;
    const sock = this.sock;
    this.sock = null;
    await sock?.logout().catch(() => undefined);
    await this.removeAuth();
    // stop() chamado durante a espera (app encerrando): não reabre a conexão depois do encerramento.
    if (this.stops !== stops) return;
    this.setState({ status: "desconectado", me: null, qr: null, error: null });
    await this.start();
  }

  async stop(): Promise<void> {
    this.stopped = true;
    this.stops++;
    recoveryListeners.delete(this.onRecoveryLog);
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.stopSyncTick();
    if (this.keyTimer) clearTimeout(this.keyTimer);
    this.keyTimer = null;
    this.sock?.end(undefined);
    this.sock = null;
    await this.drainWrites();
  }
}
