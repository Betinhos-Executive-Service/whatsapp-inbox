import { timingSafeEqual } from "node:crypto";
import { createReadStream } from "node:fs";
import { readFile, rm, stat } from "node:fs/promises";
import type { IncomingMessage, ServerResponse } from "node:http";
import { extname, join, normalize } from "node:path";
import { z } from "zod";
import { claudeOptionsSchema, type ClaudeOptions } from "./claude.ts";
import { deepseekOptionsSchema, type DeepSeekOptions } from "./deepseek.ts";
import { STATUSES, type Contact, type Store } from "./db.ts";
import { linkPreview } from "./link-preview.ts";
import { albumKind } from "./media.ts";
import { downloadName, TYPE_BY_EXT } from "./mime.ts";
import { prefsSchema, type Prefs } from "./prefs.ts";
import { LANGUAGE_CODES, type LanguageCode } from "./translate.ts";
import { voucherSchema, type Voucher } from "./voucher.ts";

/**
 * O tipo que quem enviou declarou, reduzido a `tipo/subtipo` em minúsculas. Parâmetros e o que não for um nome
 * de tipo ficam de fora: o navegador lê `image/png, text/html` como HTML.
 */
function cleanType(declared: string): string | null {
  const base = declared.split(";")[0].trim().toLowerCase();
  return /^[a-z0-9!#$&^_.+-]+\/[a-z0-9!#$&^_.+-]+$/.test(base) ? base : null;
}

/**
 * O que o navegador pode abrir na origem do app: mídia, PDF e texto puro. O resto só sai como download, porque
 * HTML, SVG e XML abertos como página rodam script com acesso à API local.
 */
export function opensInline(served: string): boolean {
  const base = cleanType(served);
  if (!base) return false;
  if (/^(image|video|audio)\//.test(base)) return !base.endsWith("+xml");
  return ["application/pdf", "text/plain", "text/csv", "application/json"].includes(base);
}

/**
 * Cabeçalhos de um arquivo que veio de fora: o que o navegador abriria como página sai como download. `nosniff`: o
 * arquivo abre só pelo tipo devolvido (um "PDF" com HTML dentro não vira página). `sandbox` é a segunda barreira:
 * aberto mesmo assim, não roda script. O PDF fica sem ela porque o visualizador do Chromium não abre em página isolada.
 */
function fileHeaders(mimetype: string, fileName: string | null, download: boolean): Record<string, string> {
  const served = servedType(mimetype, fileName);
  const inline = opensInline(served);
  return {
    "content-type": served,
    "x-content-type-options": "nosniff",
    ...(served === "application/pdf" ? {} : { "content-security-policy": "sandbox" }),
    // Meio caractere solto no nome faria o encodeURIComponent lançar erro.
    "content-disposition": `${download || !inline ? "attachment" : "inline"}; filename*=UTF-8''${encodeURIComponent(downloadName(mimetype, fileName).replace(/\p{Cs}/gu, "\uFFFD"))}`,
  };
}

/** O tipo devolvido ao navegador: nunca o texto que veio de fora, só um nome de tipo válido ou um fixo daqui. */
export function servedType(mimetype: string, fileName: string | null): string {
  const declared = cleanType(mimetype);
  if (declared && declared !== "application/octet-stream") return declared;
  return TYPE_BY_EXT[extname(fileName ?? "").toLowerCase()] ?? "application/octet-stream";
}

export type McpStatus = {
  /** Claude Code instalado neste PC. */
  claudeFound: boolean;
  /** Registrado no Claude Code (escopo do usuário). */
  registered: boolean;
  /** Comando copiável para registrar à mão; null quando este modo não tem entrada MCP. */
  command: string | null;
  /** Arquivo de descoberta (porta + token) desta execução. */
  file: string;
};

export type Api = {
  store: Store;
  distDir: string;
  port: number;
  /** Segredo desta execução: outro processo local (MCP) o envia em `x-inbox-token`. */
  token: string;
  state: () => unknown;
  /** `quotedChat`: a mensagem citada é de outra conversa (responder em particular a alguém do grupo). */
  send: (jid: string, text: string, opts: { quotedId?: string; quotedChat?: string; mentions?: string[]; mentionAll?: boolean; id?: string }) => Promise<void>;
  sendMedia: (jid: string, file: { body: Buffer; mimetype: string; fileName: string; caption?: string; ptt?: boolean; seconds?: number }, quotedId?: string) => Promise<void>;
  /** Álbum de fotos/vídeos (≥ 2): o destinatário vê uma bolha só. */
  sendAlbum: (jid: string, files: { body: Buffer; mimetype: string; fileName: string; caption?: string }[], quotedId?: string) => Promise<void>;
  sendPoll: (jid: string, question: string, options: string[], multiple: boolean) => Promise<void>;
  businessQuickReplies: () => Promise<{ shortcut: string; text: string }[]>;
  /** Etiquetas do WhatsApp Business: força o celular a reenviar as definições; devolve quantas existem. */
  businessLabels: () => Promise<{ found: number }>;
  /** Reflete no celular as etiquetas (ids do WhatsApp) adicionadas e removidas numa conversa. */
  syncLabels: (jid: string, add: string[], remove: string[]) => void;
  vote: (jid: string, id: string, options: string[]) => Promise<unknown>;
  sendLocation: (jid: string, place: { lat: number; lng: number; name?: string; address?: string }) => Promise<void>;
  sendContacts: (jid: string, contacts: { name: string; phone: string }[]) => Promise<void>;
  /** Reenvia como figurinha uma figurinha já recebida. */
  sendSticker: (jid: string, from: { chatJid: string; id: string }) => Promise<void>;
  /** Figurinhas recebidas mais recentes, para escolher e enviar. */
  stickers: () => unknown;
  /** Favoritar; synced = o celular também recebeu. */
  star: (jid: string, id: string, starred: boolean) => Promise<{ synced: boolean }>;
  /** Fixar por `seconds` ou desafixar (null). */
  pin: (jid: string, id: string, seconds: number | null) => Promise<void>;
  /** Abre (ou começa) a conversa com um número ou JID; o número é conferido no WhatsApp. */
  openChat: (target: { phone?: string; jid?: string }) => Promise<unknown>;
  checkContact: (phone: string) => Promise<{ jid: string | null; savedName: string | null }>;
  /** Grava primeiro no WhatsApp; se a conta recusar, nada muda aqui. */
  saveContact: (input: { phone: string; firstName: string; lastName?: string }) => Promise<Contact>;
  deleteContact: (jid: string) => Promise<void>;
  setBlocked: (jid: string, blocked: boolean) => Promise<void>;
  leaveGroup: (jid: string) => Promise<void>;
  /** Apaga daqui e tenta apagar no celular; synced=false quando ficou só aqui. */
  deleteChat: (jid: string) => Promise<{ synced: boolean }>;
  setEphemeral: (jid: string, seconds: number) => Promise<void>;
  /** Marcar como lida/não lida também no celular (sem bloquear a tela). */
  syncUnread: (jid: string, unread: boolean) => void;
  createGroup: (subject: string, participants: string[]) => Promise<unknown>;
  updateParticipants: (jid: string, participants: string[], action: "add" | "remove" | "promote" | "demote") => Promise<unknown>;
  updateGroupInfo: (jid: string, info: { subject?: string; description?: string }) => Promise<void>;
  /** Troca (JPEG) ou remove (null) a foto do grupo. */
  setGroupPhoto: (jid: string, jpeg: Buffer | null) => Promise<void>;
  acceptInvite: (jid: string, id: string) => Promise<unknown>;
  /** everyone = apagar para todos; me = só deste lado. synced = o celular também apagou. */
  deleteMessage: (jid: string, id: string, mode: "everyone" | "me") => Promise<{ synced: boolean }>;
  participants: (jid: string) => Promise<unknown>;
  profile: (jid: string) => Promise<unknown>;
  /** Foto de perfil (miniatura em cache ou tamanho cheio); null = sem foto. */
  photo: (jid: string, full: boolean) => Promise<Buffer | null>;
  /** Emoji vazio tira a reação. */
  react: (jid: string, id: string, emoji: string) => Promise<void>;
  editMessage: (jid: string, id: string, text: string) => Promise<void>;
  forward: (from: string, id: string, to: string) => Promise<void>;
  /** Conversa aberta na tela: assina o "digitando" do contato. */
  watch: (jid: string) => Promise<void>;
  typing: (jid: string, state: "composing" | "paused") => Promise<void>;
  markRead: (jid: string) => Promise<void>;
  /** Pede ao celular mensagens anteriores à mais antiga guardada; false = nada guardado para partir. */
  fetchOlder: (jid: string) => Promise<boolean>;
  /** Leva ao celular o arquivar/desarquivar feito aqui (sem bloquear a tela). */
  syncArchive: (jid: string, archived: boolean) => void;
  syncMute: (jid: string, until: number | null) => void;
  syncPin: (jid: string, pinned: boolean) => void;
  classify: (jid: string) => Promise<unknown>;
  saveSettings: (s: { jevApiKey?: string | null; deepseekApiKey?: string | null; groqApiKey?: string | null; anthropicApiKey?: string | null; autoTranscribe?: boolean; autoSummarize?: boolean; autoClassify?: boolean; classifyProvider?: "jev" | "deepseek"; translateLang?: LanguageCode; autoTranslate?: boolean; prefs?: Partial<Prefs> }) => void;
  logout: () => Promise<void>;
  /** Reconecta o WhatsApp na hora: o servidor reenvia o que chegou enquanto a conexão estava morta. */
  reconnect: () => void;
  /** Apaga as conversas deste computador; com reconnect, desconecta para ler o QR de novo. */
  reset: (reconnect: boolean) => Promise<void>;
  media: (jid: string, id: string) => Promise<{ body: Buffer; mimetype: string; fileName: string | null }>;
  transcribe: (jid: string, id: string) => Promise<string>;
  transcribeRecording: (body: Buffer, mimetype: string) => Promise<string>;
  /** Tradução da mensagem recebida, só do cache: `null` se não houve (ou não precisou). */
  cachedTranslations: (jid: string) => Promise<Record<string, { from: string; text: string }>>;
  /** Idioma da conversa: o fixado (`fixed`) ou o detectado nas últimas recebidas (ou o padrão). */
  chatLanguage: (jid: string) => { lang: string; fixed: boolean };
  /** Traduz o texto do campo de mensagem para o idioma da conversa. */
  translate: (jid: string, text: string) => Promise<{ to: string; text: string }>;
  /** Traduz agora uma recebida para o idioma padrão (botão "Traduzir"); grava no cache e emite "translation". */
  translateMessage: (jid: string, id: string) => Promise<{ from: string; text: string }>;
  /** Só o cache: não chama a Groq. */
  cachedTranscript: (jid: string, id: string) => Promise<{ text: string | null; summary: unknown }>;
  summarizeAudio: (jid: string, id: string, force?: boolean) => Promise<unknown>;
  /** Registro do servidor MCP deste app no Claude Code do PC. */
  mcp: {
    status: () => Promise<McpStatus>;
    register: () => Promise<void>;
    unregister: () => Promise<void>;
  };
  ai: {
    status: () => unknown;
    draft: (jid: string, text?: string) => Promise<string>;
    summarize: (jid: string) => Promise<unknown>;
    /** Perfil da pessoa pela IA. Sem force, devolve só o que já está guardado (ou null). */
    persona: (jid: string, force: boolean) => Promise<unknown>;
    setInstructions: (text: string | null) => void;
    setProvider: (provider: "deepseek" | "claude") => void;
    setDeepseekModel: (model: "deepseek-v4-pro" | "deepseek-flash") => void;
    setClaudeModel: (model: "sonnet" | "opus" | "fable" | "haiku") => void;
    setSummaryModel: (choice: { provider?: "same" | "deepseek" | "claude"; deepseekModel?: "deepseek-v4-pro" | "deepseek-flash"; claudeModel?: "sonnet" | "opus" | "fable" | "haiku" }) => void;
    setClaudeOptions: (options: ClaudeOptions | null) => void;
    setJevContext: (n: number | null) => void;
    /** null volta tudo ao padrão. */
    setDeepseekOptions: (options: DeepSeekOptions | null) => void;
    /** Resumo de gastos; days = null: desde sempre. */
    usage: (days: number | null, provider?: "jev" | "deepseek" | "local" | "claude" | null) => unknown;
    setUsdBrl: (rate: number | null) => void;
  };
  /** Gera o PDF do voucher e o deixa como rascunho pendente da conversa, com a legenda. */
  proposeVoucher: (jid: string, caption: string, voucher: Voucher) => Promise<unknown>;
  /** Caminho de uma cópia consistente do banco, para download. */
  backup: () => Promise<string>;
  /** Exporta a conversa (.txt, ou .zip com mídia) num arquivo temporário; quem chama apaga depois. */
  exportChat: (jid: string, withMedia: boolean) => Promise<{ file: string; fileName: string; mimetype: string }>;
  /** Log de envios: arquivo e últimas linhas (mais recente primeiro). */
  sendLog: () => { file: string; lines: string[] };
  subscribe: (res: ServerResponse) => void;
  onChatChanged: (jid: string) => void;
};

class HttpError extends Error {
  readonly status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".woff2": "font/woff2",
  ".ttf": "font/ttf",
  ".svg": "image/svg+xml",
  ".map": "application/json",
};

const labelsSchema = z
  .array(z.object({ name: z.string().trim().min(1).max(40), description: z.string().trim().max(300), waId: z.string().min(1).max(64).nullable().optional() }))
  .min(2, "Cadastre pelo menos duas etiquetas.")
  .max(30)
  .refine((l) => new Set(l.map((x) => x.name.toLowerCase())).size === l.length, "Há etiquetas com o mesmo nome.");

const chatPatchSchema = z.object({
  status: z.enum(STATUSES).optional(),
  label: z.string().min(1).nullable().optional(),
  note: z.string().max(5000).nullable().optional(),
  extraLabels: z.array(z.string().min(1).max(30)).max(20).optional(),
  pinned: z.boolean().optional(),
  archived: z.boolean().optional(),
  mutedUntil: z.number().int().positive().nullable().optional(),
  snoozedUntil: z.number().int().positive().nullable().optional(),
  autoTranscribe: z.enum(["on", "off"]).nullable().optional(),
  autoTranslate: z.enum(["on", "off"]).nullable().optional(),
  translateLang: z.enum(LANGUAGE_CODES).nullable().optional(),
  markedUnread: z.boolean().optional(),
});

/** Prazos que o WhatsApp aceita: mensagens temporárias e mensagem fixada. */
const EPHEMERAL_SECONDS = [0, 86400, 604800, 7776000] as const;
const PIN_SECONDS = [86400, 604800, 2592000] as const;

const pollSchema = z.object({
  question: z.string().trim().min(1, "Escreva a pergunta.").max(255),
  options: z
    .array(z.string().trim().min(1).max(100))
    .min(2, "A enquete precisa de pelo menos duas opções.")
    .max(12, "A enquete aceita até 12 opções.")
    .refine((l) => new Set(l.map((o) => o.toLowerCase())).size === l.length, "Há opções repetidas."),
  multiple: z.boolean(),
});

const locationSchema = z.object({
  lat: z.number().min(-90).max(90),
  lng: z.number().min(-180).max(180),
  name: z.string().trim().max(200).optional(),
  address: z.string().trim().max(300).optional(),
});


const openChatSchema = z.union([
  z.object({ phone: z.string().trim().min(1).max(40) }),
  z.object({ jid: z.string().regex(/^[\w.:-]+@(s\.whatsapp\.net|lid)$/, "Contato inválido.") }),
]);

const contactSchema = z.object({
  phone: z.string().trim().min(1, "Informe o número.").max(40),
  firstName: z.string().trim().min(1, "Informe o nome.").max(100),
  lastName: z.string().trim().max(100).optional(),
});

const participantJids = z.array(z.string().regex(/^[\w.:-]+@(s\.whatsapp\.net|lid)$/, "Participante inválido.")).min(1).max(256);
const draftSchema = z.object({ text: z.string().max(10000).optional() });

const reminderSchema = z.object({
  dueAt: z.number().int().positive(),
  text: z.string().trim().max(300).default(""),
});

const quickRepliesSchema = z
  .array(
    z.object({
      shortcut: z.string().trim().regex(/^[a-z0-9-]{1,30}$/, "Atalho: só letras minúsculas, números e hífen, sem espaço."),
      text: z.string().trim().min(1, "Toda resposta rápida precisa de texto.").max(4096),
    }),
  )
  .max(100)
  .refine((l) => new Set(l.map((x) => x.shortcut)).size === l.length, "Há respostas rápidas com o mesmo atalho.");

/** Atalho do WhatsApp Business ("/Bom Dia") no formato do app ("bom-dia"). */
export const toShortcut = (raw: string): string =>
  raw.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 30);

/** Junta as importadas às locais: mesmo atalho atualiza o texto; novas vão ao fim (limite de 100). */
export function mergeQuickReplies(current: { shortcut: string; text: string }[], incoming: { shortcut: string; text: string }[]) {
  const list = current.map((q) => ({ ...q }));
  let added = 0;
  let updated = 0;
  for (const q of incoming) {
    const shortcut = toShortcut(q.shortcut);
    const text = q.text.trim().slice(0, 4096);
    if (!shortcut || !text) continue;
    const same = list.find((x) => x.shortcut === shortcut);
    if (same) {
      if (same.text !== text) (same.text = text), updated++;
    } else if (list.length < 100) list.push({ shortcut, text }), added++;
  }
  return { list, added, updated };
}

const settingsSchema = z.object({
  prefs: prefsSchema.partial().optional(),
  jevApiKey: z.string().trim().min(10).max(500).nullable().optional(),
  deepseekApiKey: z.string().trim().min(10).max(500).nullable().optional(),
  groqApiKey: z.string().trim().min(10).max(500).nullable().optional(),
  anthropicApiKey: z.string().trim().min(10).max(500).nullable().optional(),
  autoTranscribe: z.boolean().optional(),
  translateLang: z.enum(LANGUAGE_CODES).optional(),
  autoTranslate: z.boolean().optional(),
  autoSummarize: z.boolean().optional(),
  autoClassify: z.boolean().optional(),
  classifyProvider: z.enum(["jev", "deepseek"]).optional(),
});

function json(res: ServerResponse, status: number, body: unknown) {
  res.writeHead(status, { "content-type": "application/json; charset=utf-8", "cache-control": "no-store" });
  res.end(JSON.stringify(body));
}

/** Limite de anexo enviado pelo app (o JSON leva base64, ~33% maior). */
const MAX_MEDIA = 100 * 1024 * 1024;
const MAX_MEDIA_TEXT = "Arquivo maior que 100 MB.";
/** Tamanho do JSON com `bytes` de arquivo em base64 mais folga para os outros campos. */
const jsonLimit = (bytes: number) => Math.ceil((bytes * 4) / 3) + 64 * 1024;
/** Foto e vídeo: prévia gerada pela tela (pixels, miniatura JPEG em base64, duração do vídeo). */
const previewFields = {
  width: z.number().int().positive().max(100_000).optional(),
  height: z.number().int().positive().max(100_000).optional(),
  thumbnail: z.string().min(1).max(200_000).optional(),
  seconds: z.number().positive().max(24 * 3600).optional(),
};
/** Miniatura em base64 vira Buffer; ilegível ou vazia é ignorada. */
const withThumbnail = <T extends { thumbnail?: string }>({ thumbnail, ...rest }: T) => {
  const thumb = thumbnail ? Buffer.from(thumbnail, "base64") : null;
  return { ...rest, ...(thumb?.length ? { thumbnail: thumb } : {}) };
};
const sendMediaSchema = z.object({
  fileName: z.string().trim().min(1).max(255),
  mimetype: z.string().trim().min(1).max(128),
  data: z.string().min(1),
  caption: z.string().max(4096).optional(),
  ptt: z.boolean().optional(),
  ...previewFields,
  viewOnce: z.boolean().optional(),
  quotedId: z.string().min(1).max(200).optional(),
  waveform: z.array(z.number().int().min(0).max(100)).length(64).optional(),
  sticker: z.boolean().optional(),
});

/** Álbum: só foto e vídeo, de 2 a 32 itens (limite do WhatsApp), cada um até 100 MB e 1 GB no total. */
const MAX_ALBUM = 32;
const MAX_ALBUM_TOTAL = 1024 * 1024 * 1024;
const albumSchema = z.object({
  files: z
    .array(z.object({ fileName: z.string().trim().min(1).max(255), mimetype: z.string().trim().min(1).max(128), data: z.string().min(1), caption: z.string().max(4096).optional(), ...previewFields }))
    .min(2, "Álbum precisa de pelo menos 2 fotos ou vídeos.")
    .max(MAX_ALBUM, `Álbum leva no máximo ${MAX_ALBUM} itens.`),
  quotedId: z.string().min(1).max(200).optional(),
});

/** Resposta proposta por uma IA (MCP); mesmos limites do envio de texto e de anexo. */
const pendingDraftSchema = z.object({
  text: z.string().max(65536).default(""),
  quotedId: z.string().min(1).max(200).optional(),
  source: z.string().trim().min(1).max(40).default("claude"),
  media: z.object({ fileName: z.string().trim().min(1).max(255), mimetype: z.string().trim().min(1).max(128), data: z.string().min(1) }).optional(),
});

const sendSchema = z.object({
  text: z.string().trim().min(1).max(65536),
  quotedId: z.string().min(1).max(200).optional(),
  quotedChat: z.string().min(1).max(200).optional(),
  mentions: z.array(z.string().regex(/^[\w.:-]+@(s\.whatsapp\.net|lid)$/, "Menção inválida.")).max(256).optional(),
  /** "@todos": menciona o grupo inteiro. */
  mentionAll: z.boolean().optional(),
  /** Id da mensagem no WhatsApp, gerado pela tela: "Reenviar" manda o mesmo e não duplica. */
  id: z.string().regex(/^[0-9A-F]{16,32}$/, "Id de mensagem inválido.").optional(),
});

/** JID de conversa, contato ou participante na URL. */
const JID = /^[\w.:-]+@(s\.whatsapp\.net|lid|g\.us)$/;

async function readJson(req: IncomingMessage, limit = 64 * 1024): Promise<unknown> {
  let size = 0;
  const chunks: Buffer[] = [];
  for await (const chunk of req) {
    size += (chunk as Buffer).length;
    if (size > limit) throw new HttpError(413, "Conteúdo grande demais.");
    chunks.push(chunk as Buffer);
  }
  try {
    return JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}");
  } catch {
    throw new HttpError(400, "JSON inválido.");
  }
}

function parse<T>(schema: z.ZodType<T>, value: unknown): T {
  const r = schema.safeParse(value);
  if (!r.success) throw new HttpError(400, r.error.issues[0]?.message ?? "Dados inválidos.");
  return r.data;
}

/**
 * O app só escuta em 127.0.0.1, mas um site aberto no navegador ainda pode tentar falar
 * com ele (CSRF / DNS rebinding). Exige Host local e, em escrita, Origin local + JSON.
 * Outro processo local (o servidor MCP do Claude Code) se identifica pelo header `x-inbox-token`
 * em vez do Origin; token presente e errado é recusado até em GET, para não dar pista por sondagem.
 */
function guard(req: IncomingMessage, port: number, token: string) {
  const allowed = [`127.0.0.1:${port}`, `localhost:${port}`];
  if (!allowed.includes(req.headers.host ?? "")) throw new HttpError(403, "Host não permitido.");
  const given = req.headers["x-inbox-token"];
  const withToken = typeof given === "string";
  if (withToken && !tokenMatches(given, token)) throw new HttpError(403, "Token inválido.");
  if (req.method === "GET") return;
  const origin = req.headers.origin;
  if (!withToken && origin && !allowed.some((h) => origin === `http://${h}`)) throw new HttpError(403, "Origem não permitida.");
  if (!String(req.headers["content-type"] ?? "").startsWith("application/json")) {
    throw new HttpError(415, "Use application/json.");
  }
}

function tokenMatches(given: string, token: string): boolean {
  const a = Buffer.from(given);
  const b = Buffer.from(token);
  return a.length === b.length && b.length > 0 && timingSafeEqual(a, b);
}

/** Arquivo da interface em memória; a chave (tamanho + mtime) detecta rebuild em desenvolvimento. */
type StaticFile = { key: string; etag: string; body: Buffer };
const staticCache = new Map<string, StaticFile>();

async function readStatic(file: string): Promise<StaticFile> {
  const info = await stat(file);
  const key = `${info.size}-${info.mtimeMs}`;
  const cached = staticCache.get(file);
  if (cached?.key === key) return cached;
  const entry: StaticFile = { key, etag: `"${key}"`, body: await readFile(file) };
  staticCache.set(file, entry);
  return entry;
}

export function createHandler(api: Api) {
  const { store } = api;

  async function route(req: IncomingMessage, res: ServerResponse) {
    const url = new URL(req.url ?? "/", "http://local");
    const path = url.pathname;
    const method = req.method ?? "GET";
    const chatMatch = path.match(/^\/api\/chats\/([^/]+)(\/[a-z-]+)?$/);
    const jid = chatMatch ? decodeURIComponent(chatMatch[1]) : null;
    const action = chatMatch?.[2] ?? "";

    if (path === "/api/events" && method === "GET") return api.subscribe(res);
    if (path === "/api/state" && method === "GET") return json(res, 200, api.state());
    if (path === "/api/chats" && method === "GET") return json(res, 200, store.listChats());
    if (path === "/api/link-preview" && method === "GET") {
      const target = url.searchParams.get("url") ?? "";
      if (!/^https?:\/\//i.test(target) || target.length > 2048) throw new HttpError(400, "Link inválido.");
      return json(res, 200, await linkPreview(target));
    }

    if (path === "/api/search" && method === "GET") {
      const q = (url.searchParams.get("q") ?? "").slice(0, 200);
      return json(res, 200, store.search(q));
    }
    if (path === "/api/starred" && method === "GET") return json(res, 200, store.listStarred());
    if (path === "/api/stickers" && method === "GET") return json(res, 200, api.stickers());
    if (path === "/api/open-chat" && method === "POST") return json(res, 200, await api.openChat(parse(openChatSchema, await readJson(req))));
    if (path === "/api/contacts" && method === "GET") return json(res, 200, store.listContacts());
    if (path === "/api/contacts" && method === "POST") return json(res, 200, await api.saveContact(parse(contactSchema, await readJson(req))));
    if (path === "/api/contacts/check" && method === "GET") {
      const phone = url.searchParams.get("phone")?.trim();
      if (!phone) throw new HttpError(400, "Informe o número.");
      return json(res, 200, await api.checkContact(phone));
    }
    const contactMatch = path.match(/^\/api\/contacts\/([^/]+)$/);
    if (contactMatch && method === "DELETE") {
      const jid = decodeURIComponent(contactMatch[1]);
      if (!/^\d+@s\.whatsapp\.net$/.test(jid)) throw new HttpError(400, "Contato inválido.");
      await api.deleteContact(jid);
      res.statusCode = 204;
      return void res.end();
    }
    if (path === "/api/groups" && method === "POST") {
      const { subject, participants } = parse(z.object({ subject: z.string().trim().min(1, "Dê um nome ao grupo.").max(100), participants: participantJids }), await readJson(req));
      return json(res, 201, await api.createGroup(subject, participants));
    }

    // Rascunho pendente: sub-rotas com dois segmentos (chatMatch só casa um).
    const draftMatch = path.match(/^\/api\/chats\/([^/]+)\/pending-draft\/(media|send)$/);
    if (draftMatch) {
      const draftJid = decodeURIComponent(draftMatch[1]);
      if (!store.hasChat(draftJid)) throw new HttpError(404, "Conversa não encontrada.");
      const draft = store.getPendingDraft(draftJid);
      if (!draft) throw new HttpError(404, "Não há rascunho pendente nesta conversa.");
      if (draftMatch[2] === "media" && method === "GET") {
        if (!draft.media) throw new HttpError(404, "O rascunho não tem anexo.");
        res.writeHead(200, {
          ...fileHeaders(draft.media.mimetype, draft.media.fileName, false),
          "content-length": String(draft.media.body.length),
          "cache-control": "no-store",
        });
        return res.end(draft.media.body);
      }
      if (draftMatch[2] === "send" && method === "POST") {
        await readJson(req);
        const quotedId = draft.quotedId ?? undefined;
        if (quotedId && !store.messageKey(draftJid, quotedId)) throw new HttpError(404, "A mensagem respondida não está mais salva.");
        // Só limpa depois do envio dar certo: em falha o rascunho continua para tentar de novo.
        if (draft.media) await api.sendMedia(draftJid, { ...draft.media, caption: draft.text || undefined }, quotedId);
        else await api.send(draftJid, draft.text, { quotedId });
        store.clearPendingDraft(draftJid);
        api.onChatChanged(draftJid);
        return json(res, 200, store.getChat(draftJid));
      }
    }

    if (jid) {
      if (!store.hasChat(jid)) throw new HttpError(404, "Conversa não encontrada.");
      if (action === "/pending-draft") {
        if (method === "PUT") {
          const { text, quotedId, source, media } = parse(pendingDraftSchema, await readJson(req, jsonLimit(MAX_MEDIA)));
          const trimmed = text.trim();
          if (!trimmed && !media) throw new HttpError(400, "Escreva um texto ou anexe um arquivo.");
          if (quotedId && !store.messageKey(jid, quotedId)) throw new HttpError(404, "A mensagem respondida não está mais salva.");
          let file = null;
          if (media) {
            const body = Buffer.from(media.data, "base64");
            if (!body.length) throw new HttpError(400, "Arquivo vazio.");
            if (body.length > MAX_MEDIA) throw new HttpError(413, MAX_MEDIA_TEXT);
            file = { body, mimetype: media.mimetype, fileName: media.fileName };
          }
          const chat = store.setPendingDraft(jid, { text: trimmed, quotedId, media: file, source });
          api.onChatChanged(jid);
          return json(res, 200, chat);
        }
        if (method === "GET") {
          const draft = store.getPendingDraft(jid);
          if (!draft) throw new HttpError(404, "Não há rascunho pendente nesta conversa.");
          return json(res, 200, {
            text: draft.text,
            quotedId: draft.quotedId,
            quoted: draft.quotedId ? store.getMessage(jid, draft.quotedId) : null,
            media: draft.media ? { mimetype: draft.media.mimetype, fileName: draft.media.fileName } : null,
            source: draft.source,
            createdAt: draft.createdAt,
          });
        }
        if (method === "DELETE") {
          store.clearPendingDraft(jid);
          api.onChatChanged(jid);
          return json(res, 200, store.getChat(jid));
        }
      }
      if (action === "" && method === "PATCH") {
        const patch = parse(chatPatchSchema, await readJson(req));
        const known = new Set(store.listLabels().map((l) => l.name));
        if (patch.label && !known.has(patch.label)) throw new HttpError(400, "Etiqueta não cadastrada.");
        if (patch.extraLabels?.some((l) => !known.has(l))) throw new HttpError(400, "Etiqueta não cadastrada.");
        if (patch.snoozedUntil && patch.snoozedUntil <= Date.now()) throw new HttpError(400, "Escolha um horário no futuro para adiar.");
        // "Marcar como lida" zera as não lidas e manda os recibos, como abrir a conversa.
        if (patch.markedUnread === false) await api.markRead(jid);
        const before = store.getChat(jid);
        const after = store.updateChat(jid, { ...patch, markedUnread: patch.markedUnread || undefined });
        if (before && after && (patch.label !== undefined || patch.extraLabels)) {
          const diff = store.waLabelDiff(before, after);
          if (diff.add.length || diff.remove.length) api.syncLabels(jid, diff.add, diff.remove);
        }
        if (patch.note !== undefined) store.setNote(jid, patch.note);
        if (patch.archived !== undefined) api.syncArchive(jid, patch.archived);
        if (patch.mutedUntil !== undefined) api.syncMute(jid, patch.mutedUntil);
        if (patch.pinned !== undefined) api.syncPin(jid, patch.pinned);
        if (patch.markedUnread) api.syncUnread(jid, true);
        api.onChatChanged(jid);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/search" && method === "GET") {
        const q = (url.searchParams.get("q") ?? "").slice(0, 200);
        return json(res, 200, store.searchInChat(jid, q));
      }
      if (action === "/messages" && method === "GET") {
        const around = url.searchParams.get("around");
        if (around) {
          const list = store.listMessagesAround(jid, around);
          if (!list) throw new HttpError(404, "Mensagem não encontrada.");
          return json(res, 200, list);
        }
        const before = Number(url.searchParams.get("before")) || null;
        const limit = Math.min(500, Math.max(1, Number(url.searchParams.get("limit")) || 80));
        return json(res, 200, store.listMessages(jid, before, limit));
      }
      // Histórico no celular: o pedido sai agora, as mensagens chegam depois pelo "reload".
      if (action === "/history" && method === "POST") {
        await readJson(req);
        const requested = await api.fetchOlder(jid).catch((error: Error) => {
          throw new HttpError(409, error.message);
        });
        if (!requested) throw new HttpError(409, "Ainda não há mensagem nesta conversa para buscar as anteriores.");
        return json(res, 202, { requested: true });
      }
      if (action === "/read" && method === "POST") {
        await api.markRead(jid);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/send-media" && method === "POST") {
        const { data, quotedId, ...file } = parse(sendMediaSchema, await readJson(req, jsonLimit(MAX_MEDIA)));
        const body = Buffer.from(data, "base64");
        if (!body.length) throw new HttpError(400, "Arquivo vazio.");
        if (body.length > MAX_MEDIA) throw new HttpError(413, MAX_MEDIA_TEXT);
        await api.sendMedia(jid, { ...withThumbnail(file), body }, quotedId);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/album" && method === "POST") {
        const { files, quotedId } = parse(albumSchema, await readJson(req, MAX_ALBUM * (jsonLimit(MAX_MEDIA))));
        const decoded = files.map(({ data, ...file }) => {
          const body = Buffer.from(data, "base64");
          if (!body.length) throw new HttpError(400, "Arquivo vazio.");
          if (body.length > MAX_MEDIA) throw new HttpError(413, MAX_MEDIA_TEXT);
          if (!albumKind(file.mimetype)) throw new HttpError(400, "Álbum só leva fotos e vídeos.");
          return { ...withThumbnail(file), body };
        });
        await api.sendAlbum(jid, decoded, quotedId);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/send-contacts" && method === "POST") {
        const { contacts } = parse(
          z.object({ contacts: z.array(z.object({ name: z.string().trim().min(1).max(200), phone: z.string().regex(/^\d{8,15}$/, "Número inválido.") })).min(1).max(20) }),
          await readJson(req),
        );
        await api.sendContacts(jid, contacts);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/send" && method === "POST") {
        const { text, quotedId, quotedChat, mentions, mentionAll, id } = parse(sendSchema, await readJson(req));
        if (quotedId && !store.messageKey(quotedChat ?? jid, quotedId)) throw new HttpError(404, "A mensagem respondida não está mais salva.");
        await api.send(jid, text, { quotedId, quotedChat, mentions, mentionAll, id });
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/poll" && method === "POST") {
        const { question, options, multiple } = parse(pollSchema, await readJson(req));
        await api.sendPoll(jid, question, options, multiple);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/vote" && method === "POST") {
        const { id, options } = parse(z.object({ id: z.string().min(1).max(200), options: z.array(z.string().max(100)).max(12) }), await readJson(req));
        return json(res, 200, await api.vote(jid, id, options));
      }
      if (action === "/location" && method === "POST") {
        await api.sendLocation(jid, parse(locationSchema, await readJson(req)));
        return json(res, 200, store.getChat(jid));
      }

      if (action === "/sticker" && method === "POST") {
        const from = parse(z.object({ chatJid: z.string().regex(JID, "Conversa inválida."), id: z.string().min(1).max(200) }), await readJson(req));
        await api.sendSticker(jid, from);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/star" && method === "POST") {
        const { id, starred } = parse(z.object({ id: z.string().min(1).max(200), starred: z.boolean() }), await readJson(req));
        if (!store.messageKey(jid, id)) throw new HttpError(404, "Mensagem não encontrada.");
        const { synced } = await api.star(jid, id, starred);
        return json(res, 200, { message: store.getMessage(jid, id), synced });
      }
      if (action === "/pin" && method === "POST") {
        const { id, seconds } = parse(
          z.object({ id: z.string().min(1).max(200), seconds: z.union([z.literal(PIN_SECONDS[0]), z.literal(PIN_SECONDS[1]), z.literal(PIN_SECONDS[2])]).nullable() }),
          await readJson(req),
        );
        if (!store.messageKey(jid, id)) throw new HttpError(404, "Mensagem não encontrada.");
        await api.pin(jid, id, seconds);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/ephemeral" && method === "POST") {
        const { seconds } = parse(
          z.object({ seconds: z.union([z.literal(EPHEMERAL_SECONDS[0]), z.literal(EPHEMERAL_SECONDS[1]), z.literal(EPHEMERAL_SECONDS[2]), z.literal(EPHEMERAL_SECONDS[3])]) }),
          await readJson(req),
        );
        await api.setEphemeral(jid, seconds);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/block" && method === "POST") {
        const { blocked } = parse(z.object({ blocked: z.boolean() }), await readJson(req));
        await api.setBlocked(jid, blocked);
        return json(res, 200, { blocked });
      }
      if (action === "/leave" && method === "POST") {
        await readJson(req);
        if (!jid.endsWith("@g.us")) throw new HttpError(400, "Só dá para sair de grupos.");
        await api.leaveGroup(jid);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "" && method === "DELETE") return json(res, 200, await api.deleteChat(jid));
      if (action === "/participants" && method === "POST") {
        const body = parse(z.object({ action: z.enum(["add", "remove", "promote", "demote"]), participants: participantJids }), await readJson(req));
        if (!jid.endsWith("@g.us")) throw new HttpError(400, "Só grupos têm participantes.");
        return json(res, 200, await api.updateParticipants(jid, body.participants, body.action));
      }
      if (action === "/group-info" && method === "POST") {
        const info = parse(z.object({ subject: z.string().trim().min(1, "O grupo precisa de um nome.").max(100).optional(), description: z.string().trim().max(2048).optional() }), await readJson(req));
        if (!jid.endsWith("@g.us")) throw new HttpError(400, "Só grupos têm nome e descrição.");
        await api.updateGroupInfo(jid, info);
        return json(res, 200, store.getChat(jid));
      }
      if (action === "/info" && method === "GET") {
        const id = url.searchParams.get("id") ?? "";
        const message = store.getMessage(jid, id);
        if (!message) throw new HttpError(404, "Mensagem não encontrada.");
        return json(res, 200, { message, receipts: store.messageReceipts(jid, id) });
      }
      if (action === "/export" && method === "GET") {
        const withMedia = url.searchParams.get("media") === "1";
        const out = await api.exportChat(jid, withMedia);
        try {
          const size = (await stat(out.file)).size;
          res.writeHead(200, {
            "content-type": out.mimetype,
            "content-length": size,
            "content-disposition": `attachment; filename="${out.fileName.replace(/[^ -~]/g, "_").replace(/"/g, "'")}"; filename*=UTF-8''${encodeURIComponent(out.fileName)}`,
            "cache-control": "no-store",
          });
          await new Promise<void>((resolve, reject) => createReadStream(out.file).on("error", reject).on("end", resolve).pipe(res));
          return;
        } finally {
          await rm(out.file, { force: true });
        }
      }
      if (action === "/photo" && (method === "POST" || method === "DELETE")) {
        if (!jid.endsWith("@g.us")) throw new HttpError(400, "Só grupos têm foto editável aqui.");
        if (method === "DELETE") {
          await api.setGroupPhoto(jid, null);
          return json(res, 200, { ok: true });
        }
        const { data } = parse(z.object({ data: z.string().min(1) }), await readJson(req, 2 * 1024 * 1024));
        const jpeg = Buffer.from(data, "base64");
        if (jpeg.length < 4 || jpeg[0] !== 0xff || jpeg[1] !== 0xd8) throw new HttpError(400, "A foto precisa ser um JPEG.");
        if (jpeg.length > 1024 * 1024) throw new HttpError(400, "A foto precisa ter até 1 MB.");
        await api.setGroupPhoto(jid, jpeg);
        return json(res, 200, { ok: true });
      }
      if (action === "/accept-invite" && method === "POST") {
        const { id } = parse(z.object({ id: z.string().min(1).max(200) }), await readJson(req));
        return json(res, 200, await api.acceptInvite(jid, id));
      }
      if (action === "/delete" && method === "POST") {
        const { id, mode } = parse(z.object({ id: z.string().min(1).max(200), mode: z.enum(["everyone", "me"]) }), await readJson(req));
        if (!store.messageKey(jid, id)) throw new HttpError(404, "Mensagem não encontrada.");
        const { synced } = await api.deleteMessage(jid, id, mode);
        return json(res, 200, { chat: store.getChat(jid), synced });
      }
      if (action === "/participants" && method === "GET") return json(res, 200, await api.participants(jid));
      if (action === "/edit" && method === "POST") {
        const { id, text } = parse(z.object({ id: z.string().min(1).max(200), text: z.string().trim().min(1).max(65536) }), await readJson(req));
        await api.editMessage(jid, id, text);
        return json(res, 200, store.getMessage(jid, id));
      }
      if (action === "/forward" && method === "POST") {
        const { id, to } = parse(z.object({ id: z.string().min(1).max(200), to: z.string().min(1).max(200) }), await readJson(req));
        if (!store.hasChat(to)) throw new HttpError(404, "Conversa de destino não encontrada.");
        if (!store.getMessage(jid, id)) throw new HttpError(404, "Mensagem não encontrada.");
        await api.forward(jid, id, to);
        return json(res, 200, store.getChat(to));
      }
      if (action === "/watch" && method === "POST") {
        await api.watch(jid);
        return json(res, 200, { ok: true });
      }
      if (action === "/typing" && method === "POST") {
        const { state } = parse(z.object({ state: z.enum(["composing", "paused"]) }), await readJson(req));
        await api.typing(jid, state);
        return json(res, 200, { ok: true });
      }
      if (action === "/react" && method === "POST") {
        const { id, emoji } = parse(z.object({ id: z.string().min(1).max(200), emoji: z.string().max(32) }), await readJson(req));
        await api.react(jid, id, emoji);
        return json(res, 200, store.getMessage(jid, id));
      }
      if (action === "/reminders" && method === "GET") return json(res, 200, store.listReminders(jid));
      if (action === "/reminders" && method === "POST") {
        const body = parse(reminderSchema, await readJson(req));
        const reminder = store.addReminder(jid, body.dueAt, body.text);
        api.onChatChanged(jid);
        return json(res, 201, reminder);
      }
      if (action === "/draft" && method === "POST") {
        const body = parse(draftSchema, await readJson(req));
        return json(res, 200, { text: await api.ai.draft(jid, body.text) });
      }
      if (action === "/voucher" && method === "POST") {
        const { legenda, voucher } = parse(z.object({ legenda: z.string().max(4096).default(""), voucher: voucherSchema }), await readJson(req));
        return json(res, 200, await api.proposeVoucher(jid, legenda.trim(), voucher));
      }
      if (action === "/summary" && method === "POST") {
        await readJson(req);
        return json(res, 200, await api.ai.summarize(jid));
      }
      if (action === "/media" && method === "GET") {
        const type = url.searchParams.get("type");
        const group = type === "docs" || type === "links" ? type : "visual";
        const before = Number(url.searchParams.get("before")) || null;
        const from = url.searchParams.get("from");
        const q = url.searchParams.get("q")?.slice(0, 100);
        return json(res, 200, store.listMedia(jid, group, before, { q, from: from === "me" || from === "them" ? from : undefined }));
      }
      if (action === "/persona" && method === "GET") return json(res, 200, { persona: await api.ai.persona(jid, false) });
      if (action === "/persona" && method === "POST") {
        await readJson(req);
        return json(res, 200, { persona: await api.ai.persona(jid, true) });
      }
      if (action === "/classify" && method === "POST") {
        await readJson(req);
        return json(res, 200, await api.classify(jid));
      }
    }

    const profileMatch = path.match(/^\/api\/(profile|photo)\/([^/]+)$/);
    if (profileMatch && method === "GET") {
      const target = decodeURIComponent(profileMatch[2]);
      if (!JID.test(target)) throw new HttpError(400, "Contato inválido.");
      if (profileMatch[1] === "profile") return json(res, 200, await api.profile(target));
      const body = await api.photo(target, url.searchParams.has("full"));
      if (!body) {
        // Sem foto: a tela mostra as iniciais. Cache curto para não perguntar a cada rolagem.
        res.writeHead(404, { "cache-control": "private, max-age=3600" });
        return res.end();
      }
      res.writeHead(200, { "content-type": "image/jpeg", "cache-control": "private, max-age=3600", "content-length": body.length });
      return res.end(body);
    }
    if (path === "/api/mcp/status" && method === "GET") return json(res, 200, await api.mcp.status());
    if ((path === "/api/mcp/register" || path === "/api/mcp/unregister") && method === "POST") {
      await readJson(req);
      await (path === "/api/mcp/register" ? api.mcp.register() : api.mcp.unregister()).catch((error: Error) => {
        throw new HttpError(502, error.message);
      });
      return json(res, 200, await api.mcp.status());
    }
    if (path === "/api/ai" && method === "GET") return json(res, 200, api.ai.status());
    if (path === "/api/ai/usage" && method === "GET") {
      const days = url.searchParams.get("days");
      const p = url.searchParams.get("provider");
      const provider = p === "jev" || p === "deepseek" || p === "local" || p === "claude" ? p : null;
      return json(res, 200, api.ai.usage(days === null || days === "all" ? null : Math.max(1, Math.min(3650, Number(days) || 30)), provider));
    }
    if (path === "/api/ai/usage/rate" && method === "PUT") {
      const { rate } = parse(z.object({ rate: z.number().positive().max(100).nullable() }), await readJson(req));
      api.ai.setUsdBrl(rate);
      return json(res, 200, { ok: true });
    }
    if (path === "/api/ai/provider" && method === "PUT") {
      const { provider } = parse(z.object({ provider: z.enum(["deepseek", "claude"]) }), await readJson(req));
      api.ai.setProvider(provider);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/deepseek-model" && method === "PUT") {
      const { model } = parse(z.object({ model: z.enum(["deepseek-v4-pro", "deepseek-flash"]) }), await readJson(req));
      api.ai.setDeepseekModel(model);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/claude-model" && method === "PUT") {
      const { model } = parse(z.object({ model: z.enum(["sonnet", "opus", "fable", "haiku"]) }), await readJson(req));
      api.ai.setClaudeModel(model);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/summary-model" && method === "PUT") {
      const choice = parse(
        z.object({
          provider: z.enum(["same", "deepseek", "claude"]).optional(),
          deepseekModel: z.enum(["deepseek-v4-pro", "deepseek-flash"]).optional(),
          claudeModel: z.enum(["sonnet", "opus", "fable", "haiku"]).optional(),
        }),
        await readJson(req),
      );
      api.ai.setSummaryModel(choice);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/claude-options" && method === "PUT") {
      const { options } = parse(z.object({ options: claudeOptionsSchema.nullable() }), await readJson(req));
      api.ai.setClaudeOptions(options);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/jev-context" && method === "PUT") {
      const { messages } = parse(z.object({ messages: z.number().int().min(10).max(100).nullable() }), await readJson(req));
      api.ai.setJevContext(messages);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/deepseek-options" && method === "PUT") {
      const { options } = parse(z.object({ options: deepseekOptionsSchema.nullable() }), await readJson(req));
      api.ai.setDeepseekOptions(options);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/ai/instructions" && method === "PUT") {
      const { text } = parse(z.object({ text: z.string().max(2000).nullable() }), await readJson(req));
      api.ai.setInstructions(text);
      return json(res, 200, api.ai.status());
    }
    if (path === "/api/transcribe-recording" && method === "POST") {
      const { data, mimetype } = parse(
        z.object({ data: z.string().min(1), mimetype: z.enum(["audio/webm", "audio/ogg"]) }),
        await readJson(req, Math.ceil((25 * 1024 * 1024 * 4) / 3) + 1024),
      );
      const text = await api.transcribeRecording(Buffer.from(data, "base64"), mimetype).catch((error: Error) => {
        throw new HttpError(502, error.message);
      });
      return json(res, 200, { text });
    }
    const translationsMatch = path.match(/^\/api\/translations\/([^/]+)$/);
    if (translationsMatch && method === "GET") {
      return json(res, 200, await api.cachedTranslations(decodeURIComponent(translationsMatch[1])));
    }
    const translateMessageMatch = path.match(/^\/api\/translations\/([^/]+)\/([^/]+)$/);
    if (translateMessageMatch && method === "POST") {
      const [jid, id] = [decodeURIComponent(translateMessageMatch[1]), decodeURIComponent(translateMessageMatch[2])];
      if (!store.getMessage(jid, id)) throw new HttpError(404, "Mensagem não encontrada.");
      return json(res, 200, await api.translateMessage(jid, id).catch((error: Error) => {
        throw new HttpError(502, error.message);
      }));
    }
    const chatLanguageMatch = path.match(/^\/api\/chat-language\/([^/]+)$/);
    if (chatLanguageMatch && method === "GET") {
      return json(res, 200, api.chatLanguage(decodeURIComponent(chatLanguageMatch[1])));
    }
    if (path === "/api/translate" && method === "POST") {
      const { jid, text } = parse(z.object({ jid: z.string().min(1).max(200), text: z.string().trim().min(1).max(4000) }), await readJson(req));
      return json(res, 200, await api.translate(jid, text).catch((error: Error) => {
        throw new HttpError(502, error.message);
      }));
    }
    const audioSummaryMatch = path.match(/^\/api\/transcribe\/([^/]+)\/([^/]+)\/summary$/);
    if (audioSummaryMatch && method === "POST") {
      const { force } = parse(z.object({ force: z.boolean().optional() }), await readJson(req));
      const summary = await api.summarizeAudio(decodeURIComponent(audioSummaryMatch[1]), decodeURIComponent(audioSummaryMatch[2]), force).catch((error: Error) => {
        throw new HttpError(502, error.message);
      });
      return json(res, 200, { summary });
    }
    const transcribeMatch = path.match(/^\/api\/transcribe\/([^/]+)\/([^/]+)$/);
    if (transcribeMatch && method === "GET") {
      return json(res, 200, await api.cachedTranscript(decodeURIComponent(transcribeMatch[1]), decodeURIComponent(transcribeMatch[2])));
    }
    if (transcribeMatch && method === "POST") {
      await readJson(req);
      const text = await api.transcribe(decodeURIComponent(transcribeMatch[1]), decodeURIComponent(transcribeMatch[2])).catch((error: Error) => {
        throw new HttpError(502, error.message);
      });
      return json(res, 200, { text });
    }
    // O último trecho opcional é só o nome do arquivo (título no visualizador de PDF); não muda o conteúdo.
    const mediaMatch = path.match(/^\/api\/media\/([^/]+)\/([^/]+)(?:\/[^/]+)?$/);
    if (mediaMatch && method === "GET") {
      const file = await api.media(decodeURIComponent(mediaMatch[1]), decodeURIComponent(mediaMatch[2])).catch((error: Error) => {
        if (error instanceof HttpError) throw error;
        throw new HttpError(502, `Não foi possível baixar a mídia. Ela pode ter expirado no WhatsApp. (${error.message})`);
      });
      // A mídia de uma mensagem nunca muda: o navegador pode guardar sem revalidar.
      const headers: Record<string, string> = { ...fileHeaders(file.mimetype, file.fileName, url.searchParams.has("download")), "cache-control": "private, max-age=31536000, immutable", "accept-ranges": "bytes" };
      const size = file.body.length;
      const range = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? "");
      if (range && (range[1] || range[2])) {
        const start = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]));
        const end = range[1] && range[2] ? Math.min(Number(range[2]), size - 1) : size - 1;
        if (start >= size || start > end) {
          res.writeHead(416, { "content-range": `bytes */${size}` });
          return res.end();
        }
        res.writeHead(206, { ...headers, "content-range": `bytes ${start}-${end}/${size}`, "content-length": String(end - start + 1) });
        return res.end(file.body.subarray(start, end + 1));
      }
      res.writeHead(200, { ...headers, "content-length": String(size) });
      return res.end(file.body);
    }
    const reminderMatch = path.match(/^\/api\/reminders\/(\d+)(\/done)?$/);
    if (reminderMatch && ((reminderMatch[2] && method === "POST") || (!reminderMatch[2] && method === "DELETE"))) {
      await readJson(req);
      const chatJid = store.finishReminder(Number(reminderMatch[1]), reminderMatch[2] ? "done" : "delete");
      if (!chatJid) throw new HttpError(404, "Lembrete não encontrado.");
      api.onChatChanged(chatJid);
      return json(res, 200, store.getChat(chatJid));
    }
    if (path === "/api/quick-replies" && method === "GET") return json(res, 200, store.listQuickReplies());
    if (path === "/api/quick-replies" && method === "PUT") {
      return json(res, 200, store.saveQuickReplies(parse(quickRepliesSchema, await readJson(req))));
    }
    if (path === "/api/quick-replies/import" && method === "POST") {
      await readJson(req);
      const imported = await api.businessQuickReplies();
      const merged = mergeQuickReplies(store.listQuickReplies(), imported);
      return json(res, 200, { list: store.saveQuickReplies(merged.list), added: merged.added, updated: merged.updated, found: imported.length });
    }
    if (path === "/api/labels/import" && method === "POST") {
      await readJson(req);
      const { found } = await api.businessLabels();
      const result = store.importWaLabels();
      api.onChatChanged("*");
      return json(res, 200, { labels: store.listLabels(), found, ...result });
    }
    if (path === "/api/labels" && method === "GET") return json(res, 200, store.listLabels());
    if (path === "/api/labels" && method === "PUT") {
      const labels = store.saveLabels(parse(labelsSchema, await readJson(req)));
      api.onChatChanged("*");
      return json(res, 200, labels);
    }
    if (path === "/api/settings" && method === "PUT") {
      api.saveSettings(parse(settingsSchema, await readJson(req)));
      return json(res, 200, api.state());
    }
    if (path === "/api/reconnect" && method === "POST") {
      api.reconnect();
      return json(res, 200, api.state());
    }
    if (path === "/api/logout" && method === "POST") {
      await api.logout();
      return json(res, 200, api.state());
    }
    if (path === "/api/reset" && method === "POST") {
      const { reconnect } = parse(z.object({ reconnect: z.boolean() }), await readJson(req));
      await api.reset(reconnect);
      return json(res, 200, api.state());
    }
    if (path === "/api/send-log" && method === "GET") return json(res, 200, api.sendLog());
    if (path === "/api/backup" && method === "GET") {
      const file = await api.backup();
      try {
        const body = await readFile(file);
        const stamp = new Date().toISOString().slice(0, 10);
        res.writeHead(200, {
          "content-type": "application/vnd.sqlite3",
          "content-disposition": `attachment; filename="whatsapp-inbox-backup-${stamp}.db"`,
          "cache-control": "no-store",
        });
        return res.end(body);
      } finally {
        await rm(file, { force: true });
      }
    }
    if (path.startsWith("/api/")) throw new HttpError(404, "Rota não encontrada.");

    // Arquivos da interface
    if (method !== "GET") throw new HttpError(405, "Método não permitido.");
    const file = normalize(join(api.distDir, path === "/" ? "index.html" : path));
    if (!file.startsWith(normalize(api.distDir))) throw new HttpError(403, "Caminho inválido.");
    let entry: StaticFile;
    try {
      entry = await readStatic(file);
    } catch {
      if (path === "/") throw new HttpError(503, "Interface não compilada. Rode pnpm build.");
      throw new HttpError(404, "Arquivo não encontrado.");
    }
    // Fontes e pedaços do bundle têm hash no nome: podem ficar em cache para sempre.
    // Os demais revalidam por ETag: o app.js só é baixado (e recompilado) de novo quando muda.
    const hashed = /^\/(assets|chunks)\//.test(path);
    const headers = {
      "content-type": TYPES[extname(file)] ?? "application/octet-stream",
      "cache-control": hashed ? "public, max-age=31536000, immutable" : "no-cache",
      etag: entry.etag,
    };
    if (req.headers["if-none-match"] === entry.etag) {
      res.writeHead(304, headers);
      return res.end();
    }
    res.writeHead(200, { ...headers, "content-length": entry.body.length });
    res.end(entry.body);
  }

  return async (req: IncomingMessage, res: ServerResponse) => {
    try {
      guard(req, api.port, api.token);
      await route(req, res);
    } catch (error) {
      const status = error instanceof HttpError ? error.status : 500;
      const message = error instanceof Error ? error.message : "Erro inesperado.";
      if (status === 500) process.stderr.write(`[http] ${req.method} ${req.url}: ${message}\n`);
      if (!res.headersSent) json(res, status, { error: message });
      else res.end();
    }
  };
}
