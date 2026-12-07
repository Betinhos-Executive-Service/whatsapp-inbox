import type { ExportRow } from "./export.ts";
import type { ContactCard } from "./contacts.ts";
import { DatabaseSync, type StatementSync } from "node:sqlite";
import { CLAUDE_API_RATES, claudePlanEquivalentUsd, type Provider, type TokenUsage, type UsageKind } from "./pricing.ts";
import type { Extra } from "./text.ts";
import type { Coord, Nivel } from "./vigilancia/tipos.ts";

export const STATUSES = ["aberta", "aguardando", "resolvida"] as const;
export type Status = (typeof STATUSES)[number];

/** Conversa como estava antes de uma mensagem chegar (ver `Store.chatHead`). */
export type ChatHead = { lastAt: number; status: Status; archived: boolean };

/** Contato da agenda (nome salvo). A chave é o JID do telefone. */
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
  ai: {
    label: string;
    confidence: number;
    needsReply: number;
    urgent: number;
    /** Prioridade dada pela IA; motivo só quando a DeepSeek classificou. */
    priority: "alta" | "media" | "baixa" | null;
    reason: string | null;
    at: number;
  } | null;
  aiError: string | null;
  /** Nota interna, só neste computador. */
  note: string | null;
  /** Próximo lembrete pendente (ms) e se ele já venceu. */
  reminderAt: number | null;
  /** Tokens e custo estimado (US$) de toda a IA usada nesta conversa. */
  aiUsage: { calls: number; tokens: number; costUsd: number };
  /** Etiquetas extras escolhidas por você (a principal é `label`). */
  extraLabels: string[];
  /** Fixada no topo da lista (ms de quando fixou). */
  pinnedAt: number | null;
  /** Arquivada: sai das abas até chegar mensagem nova. */
  archived: boolean;
  /** Sem notificação até essa hora (ms). */
  mutedUntil: number | null;
  /** Adiada: some das abertas até essa hora (ms) e volta como aberta. */
  snoozedUntil: number | null;
  /** Transcrição automática dos áudios recebidos: null segue a opção global. */
  autoTranscribe: AutoTranscribe | null;
  /** Tradução automática das recebidas: null segue a opção global. */
  autoTranslate: AutoTranslate | null;
  /** Idioma da conversa (ISO 639-1) fixado pela pessoa; null = detectado nas últimas mensagens. */
  translateLang: string | null;
  /** Marcada como não lida (aqui ou no celular), mesmo sem mensagem nova. */
  markedUnread: boolean;
  /** Mensagens temporárias: prazo em segundos; null = desligadas. */
  ephemeral: number | null;
  /** Mensagens fixadas na conversa que ainda valem, a mais recente primeiro. */
  pins: PinnedRef[];
  /** Resposta proposta por uma IA (ex.: Claude Code via MCP) à espera de você enviar, editar ou descartar. */
  pendingDraft: PendingDraftSummary | null;
};

export type PinnedRef = { id: string; until: number; text: string | null; fromMe: boolean };

/** Resumo do rascunho pendente, sem o corpo da mídia (vai em todas as listagens). */
export type PendingDraftSummary = { text: string; hasMedia: boolean; source: string; createdAt: number };

export type PendingDraftMedia = { body: Buffer; mimetype: string; fileName: string };

export type PendingDraft = {
  text: string;
  quotedId: string | null;
  media: PendingDraftMedia | null;
  source: string;
  createdAt: number;
};

export type AutoTranscribe = "on" | "off";
export type AutoTranslate = "on" | "off";

/** Resultado da busca no histórico; `snippet` marca o trecho achado entre \u0002 e \u0003. */
export type SearchHit = { chatJid: string; id: string; at: number; fromMe: boolean; snippet: string };

/** Ajustes de organização que a tela pode mudar numa conversa. */
export type ChatPatch = {
  status?: Status;
  label?: string | null;
  extraLabels?: string[];
  pinned?: boolean;
  archived?: boolean;
  mutedUntil?: number | null;
  snoozedUntil?: number | null;
  autoTranscribe?: AutoTranscribe | null;
  autoTranslate?: AutoTranslate | null;
  translateLang?: string | null;
  markedUnread?: boolean;
};

/** Uma chamada de IA (Jev, DeepSeek ou local) registrada para o painel de gastos. */
export type AiUsageRow = {
  at: number;
  provider: Provider;
  kind: UsageKind;
  chatJid: string | null;
  model: string;
  usage: TokenUsage;
  costUsd: number;
  /** Etiqueta devolvida (só em classificação bem-sucedida). */
  label: string | null;
  confidence: number | null;
  needsReply: number | null;
  urgent: number | null;
  ok: boolean;
};

export type AiUsageSummary = {
  sinceAt: number | null;
  usdBrl: number;
  totals: { calls: number; failures: number; inputTokens: number; outputTokens: number; cachedTokens: number; costUsd: number };
  byKind: { kind: UsageKind; calls: number; tokens: number; costUsd: number }[];
  byProvider: { provider: Provider; calls: number; tokens: number; costUsd: number }[];
  /** Um ponto por dia (chave aaaa-mm-dd em America/Sao_Paulo), do mais antigo ao mais novo. */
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
  /** Provedor filtrado (null = todas as IAs). */
  provider: Provider | null;
  /** Claude: custo real pela API e quanto as chamadas pelo plano custariam pela API. */
  claude: { apiCalls: number; apiUsd: number; planCalls: number; planTokens: number; planEquivUsd: number };
};

export type Reminder = { id: number; chatJid: string; dueAt: number; text: string; firedAt: number | null };
export type QuickReply = { shortcut: string; text: string };

export type Message = {
  chatJid: string;
  id: string;
  fromMe: boolean;
  at: number;
  text: string;
  kind: string;
  /** Cartões de contato recebidos ou enviados. */
  contacts: ContactCard[] | null;
  /** Mídia baixável (sem as chaves, que ficam só no banco). */
  media: { type: string; mimetype: string; fileName: string | null; size: number | null; seconds: number | null; ptt: boolean; waveform: number[] | null; album: string | null } | null;
  /** Mensagem respondida (citação). */
  quoted: QuotedRef | null;
  /** Apagada para todos (o texto vira "Mensagem apagada"). */
  deleted: boolean;
  /** Só na apagada para todos: o que ela dizia, para "Ver mensagem" na tela (a IA, o MCP e a exportação usam `text`). */
  original?: Pick<Message, "text" | "kind" | "media">;
  /** Autor em grupo (JID bruto do participante), para abrir o perfil. */
  sender: string | null;
  /** Só nas enviadas: 1 pendente, 2 no servidor, 3 entregue, 4 lida, 5 ouvida (proto.WebMessageInfo.Status). */
  ack: number | null;
  editedAt: number | null;
  /** `name`: quem reagiu ("Você" nas minhas). */
  reactions: { emoji: string; fromMe: boolean; name: string }[];
  /** Enquete, localização, contato, evento, convite, ligação ou prévia de link (sem segredos). */
  extra: Extra | null;
  /** Só em enquete: votos somados por opção. */
  poll: PollResult | null;
  /** Favoritada (estrela). */
  starred: boolean;
  /** 0 = normal, 1 = "Encaminhada", 2 = "Encaminhada muitas vezes". */
  forwarded: 0 | 1 | 2;
};

export type PollResult = { options: { name: string; count: number; mine: boolean; voters: string[] }[]; voters: number };

export type QuotedRef = { id: string; text: string; fromMe: boolean; author: string | null };

/** O que o servidor precisa para citar ou apagar uma mensagem no WhatsApp. */
export type MessageKeyRef = { chatJid: string; id: string; rawJid: string; fromMe: boolean; participant: string | null; text: string; at: number };

/** Correção sua de etiqueta, usada como exemplo nas próximas classificações do Jev. */
export type LabelExample = { label: string; snippet: string };

/** `waId`: etiqueta ligada a uma etiqueta do WhatsApp Business (sincroniza com o celular). */
export type Label = { name: string; description: string; waId?: string | null };

/** Etiqueta como existe no WhatsApp Business do celular (espelho do app state). */
export type WaLabel = { id: string; name: string; color: number | null; deleted: boolean; predefinedId: string | null };

/** Recibo de um participante do grupo para uma mensagem minha (Info da mensagem). */
export type Receipt = { participant: string; name: string; deliveredAt: number | null; readAt: number | null; playedAt: number | null };

export type IncomingMessage = Omit<Message, "media" | "quoted" | "deleted" | "sender" | "ack" | "editedAt" | "reactions" | "contacts" | "extra" | "poll" | "starred" | "forwarded"> & {
  rawJid: string;
  forwarded?: 0 | 1 | 2;
  participant?: string | null;
  media?: string | null;
  /** QuotedRef em JSON. */
  quoted?: string | null;
  /** Extra em JSON (a enquete guarda o segredo dos votos aqui). */
  extra?: string | null;
  ack?: number | null;
  /** ContactCard[] em JSON (mensagem de contato). */
  contacts?: string | null;
  /** Mensagem enviada já serializada (proto), para reenviar quando o WhatsApp pedir retry. */
  raw?: Uint8Array | null;
  /** Aviso (entrou no grupo, temporárias…): aparece, mas não conta como não lida nem reabre a conversa. */
  silent?: boolean;
};

const DEFAULT_LABELS: Label[] = [
  { name: "Cotação", description: "Pedido de preço, orçamento ou proposta de serviço." },
  { name: "Reserva", description: "Agendamento, confirmação ou alteração de um serviço." },
  { name: "Operação", description: "Serviço em andamento: motorista, horário, local, atraso." },
  { name: "Financeiro", description: "Pagamento, cobrança, nota fiscal ou comprovante." },
  { name: "Pessoal", description: "Assunto pessoal, sem relação com trabalho." },
  { name: "Outros", description: "Assunto claramente fora das demais etiquetas." },
];

/** "Cotacao" e "Cotação" são a mesma etiqueta ao ligar com o celular. */
export function sameLabelName(a: string, b: string): boolean {
  const norm = (s: string) => s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().trim();
  return norm(a) === norm(b);
}

const SCHEMA = `
pragma journal_mode = wal;
pragma synchronous = normal;
pragma foreign_keys = on;
create table if not exists chats (
  jid text primary key,
  saved_name text,
  push_name text,
  last_at integer not null default 0,
  last_text text,
  last_from_me integer not null default 0,
  unread integer not null default 0,
  status text not null default 'aberta' check (status in ('aberta','aguardando','resolvida')),
  label text,
  label_source text check (label_source in ('manual','jev')),
  ai_label text,
  ai_confidence real,
  ai_needs_reply real,
  ai_urgent real,
  ai_at integer,
  ai_error text
);
create index if not exists chats_last_at on chats(last_at desc);
create table if not exists messages (
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  id text not null,
  raw_jid text not null,
  from_me integer not null,
  at integer not null,
  text text not null,
  kind text not null,
  primary key (chat_jid, id)
);
create index if not exists messages_chat_at on messages(chat_jid, at desc);
create index if not exists messages_id on messages(id);
create table if not exists labels (
  name text primary key,
  description text not null default '',
  position integer not null
);
create table if not exists lid_map (lid text primary key, pn text not null);
create table if not exists contacts (jid text primary key, saved_name text, push_name text);
create table if not exists settings (key text primary key, value text not null);
create table if not exists quick_replies (
  shortcut text primary key,
  text text not null,
  position integer not null
);
create table if not exists reminders (
  id integer primary key,
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  due_at integer not null,
  text text not null default '',
  created_at integer not null,
  fired_at integer,
  done_at integer
);
create index if not exists reminders_pending on reminders(due_at) where done_at is null;
create index if not exists reminders_chat on reminders(chat_jid, due_at) where done_at is null;
create table if not exists drafts (
  chat_jid text primary key references chats(jid) on delete cascade on update cascade,
  text text not null default '',
  quoted_id text,
  media_body blob,
  media_mime text,
  media_name text,
  source text not null default 'claude',
  created_at integer not null
);
create table if not exists label_examples (
  id integer primary key,
  chat_jid text not null,
  label text not null,
  snippet text not null,
  created_at integer not null
);
create table if not exists ai_usage (
  id integer primary key,
  at integer not null,
  provider text not null check (provider in ('jev','deepseek','local','claude')),
  kind text not null check (kind in ('classificar','rascunho','resumo','vigilancia','traduzir')),
  chat_jid text,
  model text not null,
  input_tokens integer not null default 0,
  output_tokens integer not null default 0,
  cached_tokens integer not null default 0,
  cost_usd real not null default 0,
  label text,
  confidence real,
  needs_reply real,
  urgent real,
  ok integer not null default 1
);
create index if not exists ai_usage_at on ai_usage(at desc);
create index if not exists ai_usage_chat on ai_usage(chat_jid);
create table if not exists vigilancia_alertas (
  os_id text primary key,
  nivel text not null,
  saida_at integer not null,
  enviado_em integer not null
);
create table if not exists vigilancia_geocache (
  endereco text primary key,
  lat real not null,
  lon real not null,
  criado_em integer not null
);
create table if not exists reactions (
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  message_id text not null,
  sender text not null,
  emoji text not null,
  at integer not null,
  primary key (chat_jid, message_id, sender)
);
create table if not exists photos (jid text primary key, file text, fetched_at integer not null);
create table if not exists chat_labels (
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  label text not null,
  primary key (chat_jid, label)
);
create table if not exists poll_votes (
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  poll_id text not null,
  voter text not null,
  options text not null,
  at integer not null,
  primary key (chat_jid, poll_id, voter)
);
create table if not exists pins (
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  message_id text not null,
  until integer not null,
  at integer not null,
  primary key (chat_jid, message_id)
);
create table if not exists wa_labels (
  id text primary key,
  name text not null,
  color integer,
  deleted integer not null default 0,
  predefined_id text,
  updated_at integer not null
);
create table if not exists receipts (
  chat_jid text not null references chats(jid) on delete cascade on update cascade,
  message_id text not null,
  participant text not null,
  delivered_at integer,
  read_at integer,
  played_at integer,
  primary key (chat_jid, message_id, participant)
);
`;

/** Busca no histórico: índice de texto sem acento, mantido por gatilhos. */
const SEARCH_SCHEMA = `
create virtual table if not exists messages_fts using fts5(text, chat_jid unindexed, id unindexed, tokenize = 'unicode61 remove_diacritics 2');
create trigger if not exists messages_fts_ai after insert on messages begin
  insert into messages_fts (rowid, text, chat_jid, id) values (new.rowid, new.text, new.chat_jid, new.id);
end;
create trigger if not exists messages_fts_au after update of text, chat_jid on messages begin
  update messages_fts set text = new.text, chat_jid = new.chat_jid where rowid = new.rowid;
end;
create trigger if not exists messages_fts_ad after delete on messages begin
  delete from messages_fts where rowid = old.rowid;
end;
`;

/** Colunas acrescentadas depois da primeira versão; SQLite não tem "add column if not exists". */
const COLUMNS: [table: string, column: string, ddl: string][] = [
  ["chats", "note", "text"],
  ["messages", "participant", "text"],
  ["messages", "media", "text"],
  ["chats", "ai_priority", "text"],
  ["chats", "ai_reason", "text"],
  ["messages", "quoted", "text"],
  ["messages", "deleted_at", "integer"],
  ["messages", "ack", "integer"],
  ["messages", "edited_at", "integer"],
  ["messages", "raw", "blob"],
  ["messages", "unread", "integer not null default 0"],
  ["messages", "contacts", "text"],
  ["chats", "pinned_at", "integer"],
  ["chats", "archived", "integer not null default 0"],
  ["chats", "muted_until", "integer"],
  ["chats", "snoozed_until", "integer"],
  ["chats", "auto_transcribe", "text"],
  ["chats", "auto_translate", "text"],
  ["chats", "translate_lang", "text"],
  ["messages", "extra", "text"],
  ["messages", "starred", "integer not null default 0"],
  ["chats", "marked_unread", "integer not null default 0"],
  ["chats", "ephemeral", "integer"],
  ["messages", "forwarded", "integer not null default 0"],
  ["labels", "wa_id", "text"],
];

const CHAT_SELECT = `select c.*,
  (select min(due_at) from reminders r where r.chat_jid = c.jid and r.done_at is null) as reminder_at,
  (select json_group_array(json_object('id', p.message_id, 'until', p.until, 'at', p.at, 'text', m.text, 'fromMe', m.from_me))
     from pins p left join messages m on m.chat_jid = p.chat_jid and m.id = p.message_id
     where p.chat_jid = c.jid and p.until > unixepoch() * 1000) as pins,
  (select count(*) from ai_usage u where u.chat_jid = c.jid) as ai_calls,
  (select coalesce(sum(input_tokens + output_tokens), 0) from ai_usage u where u.chat_jid = c.jid) as ai_tokens,
  (select coalesce(sum(cost_usd), 0) from ai_usage u where u.chat_jid = c.jid) as ai_cost,
  (select group_concat(label, char(31)) from chat_labels l where l.chat_jid = c.jid) as extra_labels,
  (select json_object('text', d.text, 'hasMedia', d.media_body is not null, 'source', d.source, 'createdAt', d.created_at)
     from drafts d where d.chat_jid = c.jid) as pending_draft
  from chats c`;

type Row = Record<string, unknown>;

function phoneOf(jid: string): string | null {
  return jid.endsWith("@s.whatsapp.net") ? jid.split("@")[0] : null;
}

function toChat(r: Row): Chat {
  const jid = String(r.jid);
  const phone = phoneOf(jid);
  const isGroup = jid.endsWith("@g.us");
  return {
    jid,
    name: (r.saved_name as string) || (r.push_name as string) || (phone ? `+${phone}` : isGroup ? "Grupo sem nome" : "Contato sem número"),
    phone,
    isGroup,
    saved: !isGroup && !!r.saved_name,
    lastAt: Number(r.last_at),
    lastText: (r.last_text as string) ?? null,
    lastFromMe: r.last_from_me === 1,
    unread: Number(r.unread),
    status: r.status as Status,
    label: (r.label as string) ?? null,
    labelSource: (r.label_source as Chat["labelSource"]) ?? null,
    ai:
      r.ai_label == null
        ? null
        : {
            label: String(r.ai_label),
            confidence: Number(r.ai_confidence),
            needsReply: Number(r.ai_needs_reply),
            urgent: Number(r.ai_urgent),
            priority: r.ai_priority === "alta" || r.ai_priority === "media" || r.ai_priority === "baixa" ? r.ai_priority : null,
            reason: (r.ai_reason as string) || null,
            at: Number(r.ai_at),
          },
    aiError: (r.ai_error as string) ?? null,
    note: (r.note as string) || null,
    reminderAt: r.reminder_at == null ? null : Number(r.reminder_at),
    aiUsage: { calls: Number(r.ai_calls ?? 0), tokens: Number(r.ai_tokens ?? 0), costUsd: Number(r.ai_cost ?? 0) },
    extraLabels: typeof r.extra_labels === "string" && r.extra_labels ? r.extra_labels.split("\u001f").sort((a, b) => a.localeCompare(b, "pt-BR")) : [],
    pinnedAt: r.pinned_at == null ? null : Number(r.pinned_at),
    archived: r.archived === 1,
    mutedUntil: r.muted_until == null ? null : Number(r.muted_until),
    snoozedUntil: r.snoozed_until == null ? null : Number(r.snoozed_until),
    autoTranscribe: r.auto_transcribe === "on" || r.auto_transcribe === "off" ? r.auto_transcribe : null,
    autoTranslate: r.auto_translate === "on" || r.auto_translate === "off" ? r.auto_translate : null,
    translateLang: typeof r.translate_lang === "string" && r.translate_lang ? r.translate_lang : null,
    markedUnread: r.marked_unread === 1,
    ephemeral: r.ephemeral == null || Number(r.ephemeral) <= 0 ? null : Number(r.ephemeral),
    pins: parsePins(r.pins),
    pendingDraft: parsePendingDraft(r.pending_draft),
  };
}

function parsePendingDraft(raw: unknown): PendingDraftSummary | null {
  if (typeof raw !== "string") return null;
  try {
    const d = JSON.parse(raw) as Record<string, unknown>;
    return { text: String(d.text ?? ""), hasMedia: !!d.hasMedia, source: String(d.source ?? "claude"), createdAt: Number(d.createdAt) };
  } catch {
    return null;
  }
}

function parsePins(raw: unknown): PinnedRef[] {
  if (typeof raw !== "string") return [];
  try {
    return (JSON.parse(raw) as { id: string; until: number; at: number; text: string | null; fromMe: number | null }[])
      .filter((p) => Number(p.until) > Date.now())
      .sort((a, b) => b.at - a.at)
      .map((p) => ({ id: String(p.id), until: Number(p.until), text: p.text ?? null, fromMe: p.fromMe === 1 }));
  } catch {
    return [];
  }
}

/** Extra da mensagem para a tela: a enquete perde o segredo dos votos. */
function parseExtra(raw: unknown): Extra | null {
  if (typeof raw !== "string") return null;
  try {
    const extra = JSON.parse(raw) as Extra;
    return extra.type === "poll" ? { ...extra, secret: null } : extra;
  } catch {
    return null;
  }
}

function toReminder(r: Row): Reminder {
  return {
    id: Number(r.id),
    chatJid: String(r.chat_jid),
    dueAt: Number(r.due_at),
    text: String(r.text),
    firedAt: r.fired_at == null ? null : Number(r.fired_at),
  };
}

function toMessage(r: Row, reactions: Message["reactions"] = [], poll: PollResult | null = null): Message {
  let media: Message["media"] = null;
  if (typeof r.media === "string") {
    try {
      const m = JSON.parse(r.media);
      media = {
        type: m.type,
        mimetype: m.mimetype,
        fileName: m.fileName ?? null,
        size: m.size ?? null,
        seconds: m.seconds ?? null,
        ptt: m.ptt === true,
        waveform: Array.isArray(m.waveform) && m.waveform.length ? m.waveform.map(Number) : null,
        album: typeof m.album === "string" && m.album ? m.album : null,
      };
    } catch {
      media = null;
    }
  }
  let quoted: QuotedRef | null = null;
  if (typeof r.quoted === "string") {
    try {
      const q = JSON.parse(r.quoted);
      quoted = { id: String(q.id), text: String(q.text ?? ""), fromMe: q.fromMe === true, author: q.author ?? null };
    } catch {
      quoted = null;
    }
  }
  let contacts: ContactCard[] | null = null;
  if (typeof r.contacts === "string") {
    try {
      contacts = JSON.parse(r.contacts);
    } catch {
      contacts = null;
    }
  }
  const deleted = r.deleted_at != null;
  // Apagadas antes desta versão perderam o conteúdo (kind 'deleted').
  const original = deleted && r.kind !== "deleted" ? { text: String(r.text), kind: String(r.kind), media } : null;
  return {
    chatJid: String(r.chat_jid),
    id: String(r.id),
    fromMe: r.from_me === 1,
    at: Number(r.at),
    text: deleted ? DELETED_TEXT : String(r.text),
    kind: deleted ? "deleted" : String(r.kind),
    media: deleted ? null : media,
    quoted: deleted ? null : quoted,
    deleted,
    sender: (r.participant as string) || null,
    ack: r.ack == null ? null : Number(r.ack),
    editedAt: r.edited_at == null ? null : Number(r.edited_at),
    reactions: deleted ? [] : reactions,
    contacts: deleted ? null : contacts,
    extra: deleted ? null : parseExtra(r.extra),
    poll: deleted ? null : poll,
    starred: r.starred === 1,
    forwarded: deleted ? 0 : r.forwarded === 2 ? 2 : r.forwarded === 1 ? 1 : 0,
    ...(original && { original }),
  };
}

export const DELETED_TEXT = "Mensagem apagada";
/** Aviso no lugar da mensagem que não decifrou até o reenvio chegar (o WhatsApp mostra o mesmo). */
export const WAITING_TEXT = "Aguardando esta mensagem. Se demorar, veja no celular.";

/** Colunas da mensagem para a tela (sem `raw`, que só serve ao retry). */
const MESSAGE_COLUMNS = "chat_jid, id, participant, from_me, at, text, kind, media, quoted, deleted_at, ack, edited_at, contacts, extra, starred, forwarded";

export type MediaGroup = "visual" | "docs" | "links";

export class Store {
  readonly db: DatabaseSync;
  /** Espelha "Manter conversas arquivadas" do celular: mensagem nova não tira do arquivo. */
  keepArchived = true;

  constructor(path: string) {
    this.db = new DatabaseSync(path);
    this.db.exec(SCHEMA);
    for (const [table, column, ddl] of COLUMNS) {
      const cols = this.db.prepare(`pragma table_info(${table})`).all() as Row[];
      if (!cols.some((c) => c.name === column)) this.db.exec(`alter table ${table} add column ${column} ${ddl}`);
    }
    this.migrateUsageProviders();
    this.setupSearch();
    const count = this.q("select count(*) n from labels").get() as Row;
    if (Number(count.n) === 0) this.saveLabels(DEFAULT_LABELS);
  }

  /** Bancos antigos têm os checks de provider/kind sem 'claude', 'vigilancia' ou 'traduzir': recria a tabela mantendo os dados. */
  private migrateUsageProviders() {
    const row = this.db.prepare("select sql from sqlite_master where type = 'table' and name = 'ai_usage'").get() as Row | undefined;
    if (!row || (String(row.sql).includes("'claude'") && String(row.sql).includes("'vigilancia'") && String(row.sql).includes("'traduzir'"))) return;
    this.db.exec(`begin;
      alter table ai_usage rename to ai_usage_old;
      ${SCHEMA.slice(SCHEMA.indexOf("create table if not exists ai_usage"), SCHEMA.indexOf("create index if not exists ai_usage_at"))}
      insert into ai_usage select * from ai_usage_old;
      drop table ai_usage_old;
      create index if not exists ai_usage_at on ai_usage(at desc);
      create index if not exists ai_usage_chat on ai_usage(chat_jid);
      commit;`);
  }

  /**
   * Índice de busca: monta na primeira vez e refaz se não bater com as mensagens
   * (ex.: banco restaurado de backup, onde o rowid pode mudar).
   */
  private setupSearch() {
    this.db.exec(SEARCH_SCHEMA);
    const counts = this.db
      .prepare(
        `select (select count(*) from messages) as messages,
                (select count(*) from messages_fts f join messages m on m.rowid = f.rowid and m.id = f.id and m.chat_jid = f.chat_jid) as indexed`,
      )
      .get() as Row;
    if (Number(counts.messages) === Number(counts.indexed)) return;
    this.db.exec(`begin;
      delete from messages_fts;
      insert into messages_fts (rowid, text, chat_jid, id) select rowid, text, chat_jid, id from messages;
      commit;`);
  }

  /** Statements compilados uma vez e reaproveitados: o histórico grava milhares de mensagens. */
  private readonly stmts = new Map<string, StatementSync>();
  private q(sql: string): StatementSync {
    let stmt = this.stmts.get(sql);
    if (!stmt) this.stmts.set(sql, (stmt = this.db.prepare(sql)));
    return stmt;
  }

  /** Transação; chamada aninhada vira savepoint dentro da transação de fora. */
  private depth = 0;
  tx<T>(fn: () => T): T {
    const sp = `sp${this.depth}`;
    this.db.exec(this.depth ? `savepoint ${sp}` : "begin");
    this.depth++;
    try {
      const result = fn();
      this.db.exec(this.depth > 1 ? `release ${sp}` : "commit");
      return result;
    } catch (error) {
      this.db.exec(this.depth > 1 ? `rollback to ${sp}; release ${sp}` : "rollback");
      throw error;
    } finally {
      this.depth--;
    }
  }

  // ---- chats

  /** Conversa sem nenhuma mensagem salva não entra na lista: não há o que gerir nela. */
  listChats(limit = 5000): Chat[] {
    return (this.q(`${CHAT_SELECT} where c.last_at > 0 order by c.last_at desc limit ?`).all(limit) as Row[]).map(toChat);
  }

  hasChat(jid: string): boolean {
    return this.q("select 1 from chats where jid = ?").get(jid) !== undefined;
  }

  getChat(jid: string): Chat | null {
    const r = this.q(`${CHAT_SELECT} where c.jid = ?`).get(jid) as Row | undefined;
    return r ? toChat(r) : null;
  }

  /**
   * Só o que a chegada de uma mensagem precisa saber da conversa (última mensagem, status e arquivo),
   * sem as subconsultas do `getChat`: na fila offline isso roda uma vez por mensagem.
   */
  chatHead(jid: string): ChatHead | null {
    const r = this.q("select last_at, status, archived from chats where jid = ?").get(jid) as Row | undefined;
    return r ? { lastAt: Number(r.last_at), status: r.status as Status, archived: r.archived === 1 } : null;
  }

  /** Garante a conversa. Conversa criada pelo histórico nasce resolvida, salvo se tiver não lidas. */
  ensureChat(jid: string, initial: { status?: Status; unread?: number } = {}): void {
    this
      .q(
        `insert or ignore into chats (jid, status, unread, saved_name, push_name) values (?, ?, ?,
           (select saved_name from contacts where jid = ?), (select push_name from contacts where jid = ?))`,
      )
      .run(jid, initial.status ?? "aberta", initial.unread ?? 0, jid, jid);
  }

  /**
   * Guarda o nome do contato mesmo sem conversa: o WhatsApp manda a agenda antes das
   * conversas, e a conversa criada depois herda o nome. Devolve true se a conversa mudou.
   */
  setNames(jid: string, names: { saved?: string | null; push?: string | null }): boolean {
    if (!names.saved && !names.push) return false;
    // Só grava quando algo muda: no histórico o mesmo nome chega repetido a cada mensagem.
    const contact = this
      .q(
        `insert into contacts (jid, saved_name, push_name) values (?, ?, ?)
         on conflict(jid) do update set saved_name = coalesce(excluded.saved_name, saved_name),
                                        push_name = coalesce(excluded.push_name, push_name)
         where coalesce(excluded.saved_name, saved_name) is not saved_name
            or coalesce(excluded.push_name, push_name) is not push_name`,
      )
      .run(jid, names.saved || null, names.push || null);
    if (contact.changes === 0) return false;
    let changed = false;
    if (names.saved) {
      changed = this.q("update chats set saved_name = ? where jid = ? and saved_name is not ?").run(names.saved, jid, names.saved).changes > 0 || changed;
    }
    if (names.push) {
      changed = this.q("update chats set push_name = ? where jid = ? and push_name is not ?").run(names.push, jid, names.push).changes > 0 || changed;
    }
    return changed;
  }

  updateChat(jid: string, patch: ChatPatch): Chat | null {
    if (patch.status) this.q("update chats set status = ? where jid = ?").run(patch.status, jid);
    if (patch.pinned !== undefined) this.q("update chats set pinned_at = ? where jid = ?").run(patch.pinned ? Date.now() : null, jid);
    if (patch.archived !== undefined) this.q("update chats set archived = ? where jid = ?").run(patch.archived ? 1 : 0, jid);
    if (patch.mutedUntil !== undefined) this.q("update chats set muted_until = ? where jid = ?").run(patch.mutedUntil, jid);
    if (patch.snoozedUntil !== undefined) this.q("update chats set snoozed_until = ? where jid = ?").run(patch.snoozedUntil, jid);
    if (patch.autoTranscribe !== undefined) this.q("update chats set auto_transcribe = ? where jid = ?").run(patch.autoTranscribe, jid);
    if (patch.autoTranslate !== undefined) this.q("update chats set auto_translate = ? where jid = ?").run(patch.autoTranslate, jid);
    if (patch.translateLang !== undefined) this.q("update chats set translate_lang = ? where jid = ?").run(patch.translateLang, jid);
    if (patch.markedUnread !== undefined) this.q("update chats set marked_unread = ? where jid = ?").run(patch.markedUnread ? 1 : 0, jid);
    if (patch.extraLabels) {
      const list = [...new Set(patch.extraLabels)];
      this.tx(() => {
        this.q("delete from chat_labels where chat_jid = ?").run(jid);
        const insert = this.q("insert into chat_labels (chat_jid, label) select ?, name from labels where name = ?");
        for (const label of list) insert.run(jid, label);
      });
    }
    if (patch.label) this.recordLabelExample(jid, patch.label);
    if (patch.label !== undefined) {
      this
        .q("update chats set label = ?, label_source = ? where jid = ?")
        .run(patch.label, patch.label === null ? null : "manual", jid);
    }
    return this.getChat(jid);
  }

  /** Tira a marca de "não lida"; devolve true se ela existia (para avisar o celular). */
  clearMarkedUnread(jid: string): boolean {
    return this.q("update chats set marked_unread = 0 where jid = ? and marked_unread = 1").run(jid).changes > 0;
  }

  /** Abre (ou cria) a conversa para começar a falar: entra na lista mesmo sem mensagem. */
  openChat(jid: string): Chat {
    this.ensureChat(jid, { status: "aberta" });
    this.q("update chats set last_at = ? where jid = ? and last_at = 0").run(Date.now(), jid);
    return this.getChat(jid)!;
  }

  setEphemeral(jid: string, seconds: number | null): Chat | null {
    this.q("update chats set ephemeral = ? where jid = ? and ephemeral is not ?").run(seconds || null, jid, seconds || null);
    return this.getChat(jid);
  }

  markRead(jid: string): { id: string; rawJid: string; participant: string | null }[] {
    const chat = this.q("select unread from chats where jid = ?").get(jid) as Row | undefined;
    const unread = Number(chat?.unread ?? 0);
    if (!unread) return [];
    // Aviso de mensagem que não decifrou não leva recibo: o remetente veria "lida" sem você ter visto o conteúdo.
    let keys = this
      .q("select id, raw_jid, participant from messages where chat_jid = ? and unread = 1 and not (kind = 'system' and text = ?)")
      .all(jid, WAITING_TEXT) as Row[];
    // Bancos antigos não marcavam a mensagem: vale a aproximação das N mais recentes.
    if (!keys.length) {
      keys = this
        .q("select id, raw_jid, participant from messages where chat_jid = ? and from_me = 0 order by at desc, rowid desc limit ?")
        .all(jid, unread) as Row[];
    }
    this.q("update messages set unread = 0 where chat_jid = ? and unread = 1").run(jid);
    this.q("update chats set unread = 0 where jid = ?").run(jid);
    return keys.map((k) => ({ id: String(k.id), rawJid: String(k.raw_jid), participant: (k.participant as string) ?? null }));
  }

  /**
   * Lida em outro aparelho da conta (recibo "read-self" do celular): zera as não lidas até a mais nova das lidas e
   * tira a marca de não lida. Sem ids conhecidos vale `untilAt` (o "marcar como lida" diz até que horário; 0 só tira a
   * marca) e, sem ele, a conversa inteira. Devolve se mudou algo.
   */
  markReadElsewhere(jid: string, ids: string[], untilAt?: number): boolean {
    const chat = this.q("select unread, marked_unread from chats where jid = ?").get(jid) as Row | undefined;
    if (!chat || (!Number(chat.unread) && chat.marked_unread !== 1)) return false;
    const found = ids.length
      ? (this.q(`select max(at) as at from messages where chat_jid = ? and id in (${ids.map(() => "?").join(",")})`).get(jid, ...ids) as Row)
      : null;
    const upTo = found?.at != null ? Number(found.at) : (untilAt ?? null);
    return this.tx(() => {
      // Releitura de ação antiga sem nada até `upTo`: não muda nada e não pode avisar "lida" (apagaria notificações).
      const unmarked = this.clearMarkedUnread(jid);
      if (upTo === null) {
        this.markRead(jid);
        return true;
      }
      const read = this.q("update messages set unread = 0 where chat_jid = ? and unread = 1 and at <= ?").run(jid, upTo).changes > 0;
      if (read) this.q("update chats set unread = (select count(*) from messages where chat_jid = ? and unread = 1) where jid = ?").run(jid, jid);
      return read || unmarked;
    });
  }

  saveClassification(
    jid: string,
    result: { label: string; confidence: number; needsReply: number; urgent: number; priority?: "alta" | "media" | "baixa" | null; reason?: string | null },
  ): Chat | null {
    this
      .q(
        `update chats set ai_label = ?, ai_confidence = ?, ai_needs_reply = ?, ai_urgent = ?, ai_priority = ?, ai_reason = ?, ai_at = ?, ai_error = null,
           label = case when label_source = 'manual' then label else ? end,
           label_source = case when label_source = 'manual' then 'manual' else 'jev' end
         where jid = ?`,
      )
      .run(result.label, result.confidence, result.needsReply, result.urgent, result.priority ?? null, result.reason ?? null, Date.now(), result.label, jid);
    return this.getChat(jid);
  }

  saveClassificationError(jid: string, message: string): Chat | null {
    this.q("update chats set ai_error = ? where jid = ?").run(message, jid);
    return this.getChat(jid);
  }

  // ---- messages

  /**
   * Grava a mensagem e atualiza a conversa, sem ler nada de volta: é o caminho do lote do
   * histórico (milhares de mensagens). Devolve false se ela já existia.
   * `live` = mensagem nova (não histórico): mexe em não lidas e no status.
   */
  insertMessage(m: IncomingMessage, live: boolean): boolean {
    return this.tx(() => {
      this.ensureChat(m.chatJid, { status: live ? "aberta" : "resolvida" });
      const inserted = this
        .q(
          `insert or ignore into messages (chat_jid, id, raw_jid, participant, from_me, at, text, kind, media, quoted, ack, raw, unread, contacts, extra, forwarded)
           values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        )
        .run(
          m.chatJid, m.id, m.rawJid, m.participant ?? null, m.fromMe ? 1 : 0, m.at, m.text, m.kind, m.media ?? null, m.quoted ?? null,
          m.fromMe ? (m.ack ?? null) : null, m.raw ?? null, live && !m.fromMe && !m.silent ? 1 : 0, m.contacts ?? null, m.extra ?? null, m.forwarded ?? 0,
        );
      if (inserted.changes === 0) return false;
      this
        .q("update chats set last_at = ?, last_text = ?, last_from_me = ? where jid = ? and last_at <= ?")
        .run(m.at, m.text, m.fromMe ? 1 : 0, m.chatJid, m.at);
      if (m.silent) return true;
      if (live && !m.fromMe) {
        this
          .q("update chats set unread = unread + 1, status = 'aberta', archived = archived * ?, snoozed_until = null where jid = ?")
          .run(this.keepArchived ? 1 : 0, m.chatJid);
      } else if (live && m.fromMe) {
        this
          .q("update chats set unread = 0, marked_unread = 0, status = case when status = 'aberta' then 'aguardando' else status end where jid = ?")
          .run(m.chatJid);
      }
      return true;
    });
  }

  /**
   * Troca o aviso de mensagem que não decifrou (WAITING_TEXT) pelo conteúdo que chegou no reenvio, com o mesmo id.
   * Mantém não lida e status como ficaram quando o aviso entrou. Devolve false se não havia aviso.
   */
  fillWaiting(m: IncomingMessage): boolean {
    const waiting = this.q("select at from messages where chat_jid = ? and id = ? and kind = 'system' and text = ?").get(m.chatJid, m.id, WAITING_TEXT) as Row | undefined;
    if (!waiting) return false;
    return this.tx(() => {
      this
        .q(
          `update messages set raw_jid = ?, participant = ?, at = ?, text = ?, kind = ?, media = ?, quoted = ?, ack = ?, raw = ?, contacts = ?, extra = ?, forwarded = ?
           where chat_jid = ? and id = ? and kind = 'system' and text = ?`,
        )
        .run(
          m.rawJid, m.participant ?? null, m.at, m.text, m.kind, m.media ?? null, m.quoted ?? null, m.fromMe ? (m.ack ?? null) : null, m.raw ?? null,
          m.contacts ?? null, m.extra ?? null, m.forwarded ?? 0, m.chatJid, m.id, WAITING_TEXT,
        );
      // Só troca a prévia se este aviso era a última mensagem (outro aviso mais novo continua na prévia).
      this.q("update chats set last_text = ? where jid = ? and last_at = ? and last_text = ?").run(m.text, m.chatJid, Number(waiting.at), WAITING_TEXT);
      return true;
    });
  }

  /**
   * Tira o aviso de mensagem que não decifrou quando o reenvio não vira mensagem própria (reação, edição,
   * apagada, voto…): sem isso o aviso ficaria para sempre e contando como não lida. Devolve false se não havia aviso.
   */
  dropWaiting(chatJid: string, id: string): boolean {
    const waiting = this.q("select unread from messages where chat_jid = ? and id = ? and kind = 'system' and text = ?").get(chatJid, id, WAITING_TEXT) as Row | undefined;
    if (!waiting) return false;
    return this.tx(() => {
      this.q("delete from messages where chat_jid = ? and id = ? and kind = 'system' and text = ?").run(chatJid, id, WAITING_TEXT);
      if (Number(waiting.unread) === 1) this.q("update chats set unread = max(unread - 1, 0) where jid = ?").run(chatJid);
      this.refreshLast(chatJid);
      return true;
    });
  }

  /** Grava a mensagem (ver insertMessage) e devolve mensagem e conversa já atualizadas, ou null se já existia. */
  addMessage(m: IncomingMessage, live: boolean): { message: Message; chat: Chat } | null {
    if (!this.insertMessage(m, live)) return null;
    return { message: this.getMessage(m.chatJid, m.id)!, chat: this.getChat(m.chatJid)! };
  }

  /** Busca no histórico inteiro, mais recentes primeiro. Cada palavra vale como começo de palavra. */
  /** Termos da busca como prefixos do FTS (sem acento vem do índice). null sem termo. */
  private ftsMatch(query: string): string | null {
    const terms = query.normalize("NFC").match(/[\p{L}\p{N}]+/gu) ?? [];
    if (!terms.length) return null;
    return terms.slice(0, 8).map((t) => `"${t}"*`).join(" ");
  }

  /** Ids das mensagens da conversa que casam com a busca, da mais recente para a mais antiga (Ctrl+F). */
  searchInChat(jid: string, query: string, limit = 500): { id: string; at: number }[] {
    const match = this.ftsMatch(query);
    if (!match) return [];
    const rows = this
      .q(
        `select f.id, m.at from messages_fts f join messages m on m.rowid = f.rowid
         where messages_fts match ? and f.chat_jid = ? and m.deleted_at is null
         order by m.at desc, m.rowid desc limit ?`,
      )
      .all(match, jid, limit) as Row[];
    return rows.map((r) => ({ id: String(r.id), at: Number(r.at) }));
  }

  search(query: string, limit = 50): SearchHit[] {
    const match = this.ftsMatch(query);
    if (!match) return [];
    const rows = this
      .q(
        `select f.chat_jid, f.id, m.at, m.from_me, snippet(messages_fts, 0, char(2), char(3), '…', 12) as snippet
         from messages_fts f join messages m on m.rowid = f.rowid
         where messages_fts match ? and m.deleted_at is null
         order by m.at desc, m.rowid desc limit ?`,
      )
      .all(match, limit) as Row[];
    return rows.map((r) => ({ chatJid: String(r.chat_jid), id: String(r.id), at: Number(r.at), fromMe: r.from_me === 1, snippet: String(r.snippet) }));
  }

  /** Da mensagem achada até a mais nova (com algumas antes), para abrir a conversa nela. */
  listMessagesAround(jid: string, id: string, before = 20, max = 1000): Message[] | null {
    const target = this.q("select at from messages where chat_jid = ? and id = ?").get(jid, id) as Row | undefined;
    if (!target) return null;
    const at = Number(target.at);
    const older = this.q(`select ${MESSAGE_COLUMNS} from messages where chat_jid = ? and at < ? order by at desc, rowid desc limit ?`).all(jid, at, before) as Row[];
    const newer = this.q(`select ${MESSAGE_COLUMNS} from messages where chat_jid = ? and at >= ? order by at asc, rowid asc limit ?`).all(jid, at, max) as Row[];
    return this.decorate(jid, [...older.reverse(), ...newer]);
  }

  getMessage(chatJid: string, id: string): Message | null {
    const r = this.q(`select ${MESSAGE_COLUMNS} from messages where chat_jid = ? and id = ?`).get(chatJid, id) as Row | undefined;
    return r ? this.decorate(chatJid, [r])[0] : null;
  }

  /** Linhas do banco viram mensagens da tela, com reações e votos das enquetes. */
  private decorate(chatJid: string, rows: Row[]): Message[] {
    const reactions = this.reactionsOf(chatJid, rows.map((r) => String(r.id)));
    const polls = this.pollResults(chatJid, rows.filter((r) => r.kind === "poll"));
    return rows.map((r) => toMessage(r, reactions.get(String(r.id)), polls.get(String(r.id)) ?? null));
  }

  /** Votos somados por opção. Voto "me" é o meu; os outros mostram o nome do contato. */
  private pollResults(chatJid: string, rows: Row[]): Map<string, PollResult> {
    const out = new Map<string, PollResult>();
    if (!rows.length) return out;
    const votes = this
      .q("select poll_id, voter, options from poll_votes where chat_jid = ? and poll_id in (select value from json_each(?)) order by at")
      .all(chatJid, JSON.stringify(rows.map((r) => String(r.id)))) as Row[];
    for (const r of rows) {
      const extra = parseExtra(r.extra);
      if (extra?.type !== "poll") continue;
      const options = extra.options.map((name) => ({ name, count: 0, mine: false, voters: [] as string[] }));
      let voters = 0;
      for (const v of votes) {
        if (v.poll_id !== r.id) continue;
        let picked: string[] = [];
        try {
          picked = JSON.parse(String(v.options)) as string[];
        } catch {
          continue;
        }
        if (!picked.length) continue;
        voters++;
        const voter = String(v.voter);
        const name = this.personName(voter);
        for (const o of options) {
          if (!picked.includes(o.name)) continue;
          o.count++;
          o.voters.push(name);
          if (voter === "me") o.mine = true;
        }
      }
      out.set(String(r.id), { options, voters });
    }
    return out;
  }

  /** Voto numa enquete; lista vazia tira o voto. `voter` = "me" ou o JID do contato. Devolve a enquete atualizada. */
  recordVote(chatJid: string, pollId: string, voter: string, options: string[], at = Date.now()): Message | null {
    if (!options.length) this.q("delete from poll_votes where chat_jid = ? and poll_id = ? and voter = ?").run(chatJid, pollId, voter);
    else {
      this
        .q(
          `insert into poll_votes (chat_jid, poll_id, voter, options, at) values (?, ?, ?, ?, ?)
           on conflict(chat_jid, poll_id, voter) do update set options = excluded.options, at = excluded.at where excluded.at >= poll_votes.at`,
        )
        .run(chatJid, pollId, voter, JSON.stringify(options), at);
    }
    return this.getMessage(chatJid, pollId);
  }

  /** Enquete com o segredo dos votos e a chave, para decifrar e mandar votos. */
  pollRef(chatJid: string, id: string): (MessageKeyRef & { poll: Extract<Extra, { type: "poll" }> }) | null {
    const key = this.messageKey(chatJid, id);
    const r = this.q("select extra from messages where chat_jid = ? and id = ?").get(chatJid, id) as Row | undefined;
    if (!key || typeof r?.extra !== "string") return null;
    try {
      const poll = JSON.parse(r.extra) as Extra;
      return poll.type === "poll" ? { ...key, poll } : null;
    } catch {
      return null;
    }
  }

  /** A última mensagem recebida na conversa veio pelo LID? (a conversa já está no endereço novo do WhatsApp) */
  lastIncomingIsLid(chatJid: string): boolean {
    const r = this.q("select raw_jid, participant from messages where chat_jid = ? and from_me = 0 order by at desc, rowid desc limit 1").get(chatJid) as Row | undefined;
    return !!r && String(r.participant ?? r.raw_jid).endsWith("@lid");
  }

  /** Conversa da enquete pelo id: o voto pode chegar endereçado pelo LID, fora da conversa do número. */
  pollChat(id: string): string | null {
    const r = this.q("select chat_jid from messages where id = ? and kind = 'poll' limit 1").get(id) as Row | undefined;
    return r ? String(r.chat_jid) : null;
  }

  /** Dado rico guardado (com segredos), para quem precisa dele no servidor. */
  messageExtra(chatJid: string, id: string): Extra | null {
    const r = this.q("select extra from messages where chat_jid = ? and id = ?").get(chatJid, id) as Row | undefined;
    if (typeof r?.extra !== "string") return null;
    try {
      return JSON.parse(r.extra) as Extra;
    } catch {
      return null;
    }
  }

  /** Favoritar (estrela). Devolve a mensagem atualizada, ou null se não mudou. */
  setStarred(chatJid: string, id: string, starred: boolean): Message | null {
    const changed = this.q("update messages set starred = ? where chat_jid = ? and id = ? and starred <> ?").run(starred ? 1 : 0, chatJid, id, starred ? 1 : 0).changes;
    return changed ? this.getMessage(chatJid, id) : null;
  }

  /** Favoritas de todas as conversas, mais recentes primeiro. */
  listStarred(limit = 300): Message[] {
    const rows = this.q(`select ${MESSAGE_COLUMNS} from messages where starred = 1 and deleted_at is null order by at desc, rowid desc limit ?`).all(limit) as Row[];
    return rows.map((r) => this.decorate(String(r.chat_jid), [r])[0]);
  }

  /** Fixar (até `until`) ou desafixar uma mensagem. Devolve a conversa atualizada. */
  setPin(chatJid: string, messageId: string, until: number | null, at = Date.now()): Chat | null {
    if (!this.hasChat(chatJid)) return null;
    if (until === null) this.q("delete from pins where chat_jid = ? and message_id = ?").run(chatJid, messageId);
    else {
      this
        .q("insert into pins (chat_jid, message_id, until, at) values (?, ?, ?, ?) on conflict(chat_jid, message_id) do update set until = excluded.until, at = excluded.at")
        .run(chatJid, messageId, until, at);
    }
    return this.getChat(chatJid);
  }

  /** Ligação: troca o texto e o estado. `missed` conta como não lida e reabre a conversa, como mensagem nova. */
  updateCall(chatJid: string, id: string, text: string, extra: string, missed: boolean): { message: Message; chat: Chat } | null {
    return this.tx(() => {
      const changed = this.q("update messages set text = ?, extra = ?, unread = ? where chat_jid = ? and id = ?").run(text, extra, missed ? 1 : 0, chatJid, id).changes;
      if (!changed) return null;
      this.refreshPreview(chatJid, id, text);
      if (missed) {
        this
          .q("update chats set unread = unread + 1, status = 'aberta', archived = archived * ?, snoozed_until = null where jid = ?")
          .run(this.keepArchived ? 1 : 0, chatJid);
      }
      return { message: this.getMessage(chatJid, id)!, chat: this.getChat(chatJid)! };
    });
  }

  /** Já há registro desta ligação perto desse horário? (o celular manda o registro depois do aviso ao vivo) */
  hasCallNear(chatJid: string, at: number, windowMs = 3 * 60_000): boolean {
    return !!this.q("select 1 from messages where chat_jid = ? and kind = 'call' and abs(at - ?) < ? limit 1").get(chatJid, at, windowMs);
  }

  /** Figurinhas mais recentes, sem repetir a mesma (mesmo tamanho de arquivo), para reenviar. */
  listStickers(limit = 40): { chatJid: string; id: string }[] {
    const rows = this
      .q("select chat_jid, id, media from messages where kind = 'sticker' and media is not null and deleted_at is null order by at desc limit 500")
      .all() as Row[];
    const seen = new Set<string>();
    const out: { chatJid: string; id: string }[] = [];
    for (const r of rows) {
      let key = String(r.id);
      try {
        const media = JSON.parse(String(r.media)) as { size?: number | null; mediaKey?: string };
        key = media.size ? `size:${media.size}` : key;
      } catch {
        continue;
      }
      if (seen.has(key)) continue;
      seen.add(key);
      out.push({ chatJid: String(r.chat_jid), id: String(r.id) });
      if (out.length >= limit) break;
    }
    return out;
  }

  lidForPn(pn: string): string | null {
    const r = this.q("select lid from lid_map where pn = ? limit 1").get(pn) as Row | undefined;
    return r ? String(r.lid) : null;
  }

  /** Chave da mensagem no WhatsApp: para citar (responder) ou apagar. */
  messageKey(jid: string, id: string): MessageKeyRef | null {
    // Apagada para todos: a citação leva o aviso, nunca o conteúdo guardado para "Ver mensagem".
    const r = this
      .q("select id, raw_jid, from_me, participant, case when deleted_at is null then text else ? end as text, at from messages where chat_jid = ? and id = ?")
      .get(DELETED_TEXT, jid, id) as Row | undefined;
    if (!r) return null;
    return { chatJid: jid, id: String(r.id), rawJid: String(r.raw_jid), fromMe: r.from_me === 1, participant: (r.participant as string) ?? null, text: String(r.text), at: Number(r.at) };
  }

  /** Última mensagem da conversa: o WhatsApp exige ao arquivar, para sincronizar com o celular. */
  lastMessageKey(jid: string): MessageKeyRef | null {
    const r = this.q("select id from messages where chat_jid = ? order by at desc, rowid desc limit 1").get(jid) as Row | undefined;
    return r ? this.messageKey(jid, String(r.id)) : null;
  }

  /** Mensagem mais antiga guardada (sem avisos do app, que não existem no WhatsApp): ponto de partida para pedir histórico ao celular. */
  oldestMessageKey(jid: string): MessageKeyRef | null {
    const r = this.q("select id from messages where chat_jid = ? and kind <> 'system' order by at asc, rowid asc limit 1").get(jid) as Row | undefined;
    return r ? this.messageKey(jid, String(r.id)) : null;
  }

  /** Apagada para todos: o conteúdo fica guardado (para "Ver mensagem"), a tela mostra o aviso. Devolve a mensagem atualizada. */
  markRevoked(jid: string, id: string): Message | null {
    return this.tx(() => {
      const changed = this
        .q("update messages set deleted_at = ? where chat_jid = ? and id = ? and deleted_at is null")
        .run(Date.now(), jid, id).changes;
      if (!changed) return null;
      this.refreshLast(jid);
      return this.getMessage(jid, id);
    });
  }

  /** Apaga a conversa inteira deste computador (mensagens, lembretes, rascunhos etc. vão junto pelo cascade). */
  deleteChat(jid: string): boolean {
    return this.q("delete from chats where jid = ?").run(jid).changes > 0;
  }

  /** Apagada para mim: sai deste computador. */
  deleteMessage(jid: string, id: string): boolean {
    return this.tx(() => {
      const gone = this.q("delete from messages where chat_jid = ? and id = ?").run(jid, id).changes > 0;
      if (gone) {
        this.q("delete from reactions where chat_jid = ? and message_id = ?").run(jid, id);
        this.q("delete from poll_votes where chat_jid = ? and poll_id = ?").run(jid, id);
        this.q("delete from pins where chat_jid = ? and message_id = ?").run(jid, id);
        this.q("delete from receipts where chat_jid = ? and message_id = ?").run(jid, id);
        this.refreshLast(jid);
      }
      return gone;
    });
  }

  /** Recalcula a prévia da conversa a partir da mensagem mais recente que sobrou. */
  private refreshLast(jid: string) {
    const r = this.q("select at, case when deleted_at is null then text else ? end as text, from_me from messages where chat_jid = ? order by at desc, rowid desc limit 1").get(DELETED_TEXT, jid) as Row | undefined;
    if (r) this.q("update chats set last_at = ?, last_text = ?, last_from_me = ? where jid = ?").run(Number(r.at), String(r.text), Number(r.from_me), jid);
    else this.q("update chats set last_text = null, last_from_me = 0 where jid = ?").run(jid);
  }

  /**
   * Mensagens do mesmo segundo empatam em `at`: o rowid (ordem de chegada) desempata. Com `before`,
   * o corte inclui o próprio segundo para não perder as que empatam com a mais antiga já na tela.
   */
  listMessages(jid: string, before: number | null, limit = 80): Message[] {
    const rows = (before
      ? this.q(`select ${MESSAGE_COLUMNS} from messages where chat_jid = ? and at <= ? order by at desc, rowid desc limit ?`).all(jid, before, limit)
      : this.q(`select ${MESSAGE_COLUMNS} from messages where chat_jid = ? order by at desc, rowid desc limit ?`).all(jid, limit)) as Row[];
    return this.decorate(jid, rows).reverse();
  }

  /**
   * Mídias da conversa, mais recentes primeiro: "visual" (fotos e vídeos), "docs" ou "links" (texto com endereço).
   * `q` procura no nome do arquivo (docs) ou no texto/legenda; `from` separa enviadas ("me") e recebidas ("them").
   */
  listMedia(jid: string, group: MediaGroup, before: number | null, filter: { q?: string; from?: "me" | "them" } = {}, limit = 60): Message[] {
    const where = ["chat_jid = ?", "deleted_at is null", "at < ?"];
    const args: (string | number)[] = [jid, before ?? Number.MAX_SAFE_INTEGER];
    if (group === "links") where.push("media is null", "(text like '%http://%' or text like '%https://%' or text like '%www.%')");
    else {
      where.push("media is not null", "json_extract(media, '$.type') in (select value from json_each(?))");
      args.push(JSON.stringify(group === "visual" ? ["image", "video"] : ["document"]));
    }
    const q = filter.q?.trim();
    if (q) {
      where.push(`${group === "docs" ? "coalesce(json_extract(media, '$.fileName'), '')" : "text"} like ? escape '\\'`);
      args.push(`%${q.replace(/[\\%_]/g, (c) => `\\${c}`)}%`);
    }
    if (filter.from) where.push(`from_me = ${filter.from === "me" ? 1 : 0}`);
    const rows = this.q(`select ${MESSAGE_COLUMNS} from messages where ${where.join(" and ")} order by at desc, rowid desc limit ?`).all(...args, limit) as Row[];
    return this.decorate(jid, rows);
  }

  private reactionsOf(chatJid: string, ids: string[]): Map<string, Message["reactions"]> {
    const out = new Map<string, Message["reactions"]>();
    if (!ids.length) return out;
    const rows = this
      .q("select message_id, sender, emoji from reactions where chat_jid = ? and message_id in (select value from json_each(?)) order by at")
      .all(chatJid, JSON.stringify(ids)) as Row[];
    for (const r of rows) {
      const id = String(r.message_id);
      if (!out.has(id)) out.set(id, []);
      const sender = String(r.sender);
      out.get(id)!.push({ emoji: String(r.emoji), fromMe: sender === "me", name: this.personName(sender) });
    }
    return out;
  }

  /** Nome de quem reagiu ou votou: "Você", o nome do contato (também pelo número de um LID), o número ou "Participante". */
  private personName(jid: string): string {
    if (jid === "me") return "Você";
    const pn = jid.endsWith("@lid") ? this.pnForLid(jid) : null;
    const name = this.contactName(jid) ?? (pn ? this.contactName(pn) : null);
    if (name) return name;
    const phone = phoneOf(pn ?? jid);
    return phone ? `+${phone}` : "Participante";
  }

  /** Texto sem o "Autor: " que os grupos levam na frente. */
  private stripAuthor(r: Row): string {
    const text = String(r.text);
    const i = text.indexOf(": ");
    return r.participant && r.from_me !== 1 && i > 0 && i <= 60 ? text.slice(i + 2) : text;
  }

  /** Conversa inteira em ordem cronológica, já com o autor do grupo separado, para exportar. */
  exportRows(jid: string): ExportRow[] {
    const rows = this.q("select id, at, from_me, participant, text, kind, media, deleted_at from messages where chat_jid = ? order by at asc, rowid asc").all(jid) as Row[];
    return rows.map((r) => {
      const text = String(r.text);
      const i = text.indexOf(": ");
      const hasAuthor = !!r.participant && r.from_me !== 1 && i > 0 && i <= 60;
      let media: ExportRow["media"] = null;
      if (typeof r.media === "string") {
        try {
          const m = JSON.parse(r.media);
          media = { type: String(m.type), mimetype: String(m.mimetype ?? ""), fileName: m.fileName ?? null };
        } catch {
          media = null;
        }
      }
      return {
        id: String(r.id),
        at: Number(r.at),
        fromMe: r.from_me === 1,
        author: hasAuthor ? text.slice(0, i) : null,
        text: hasAuthor ? text.slice(i + 2) : text,
        kind: String(r.kind),
        media,
        deleted: r.deleted_at != null,
      };
    });
  }

  /** Texto da mensagem como o WhatsApp mostra (sem o autor do grupo), para encaminhar. */
  messageText(chatJid: string, id: string): string | null {
    const r = this.q("select text, participant, from_me from messages where chat_jid = ? and id = ?").get(chatJid, id) as Row | undefined;
    return r ? this.stripAuthor(r) : null;
  }

  /** Mensagem enviada serializada, para o WhatsApp reenviar num pedido de retry. */
  rawMessage(id: string): Uint8Array | null {
    const r = this.q("select raw from messages where id = ? and raw is not null limit 1").get(id) as Row | undefined;
    return r?.raw instanceof Uint8Array ? r.raw : null;
  }

  /** Status de entrega só avança (o recibo de "lida" pode chegar antes do de "entregue"). */
  /**
   * Horário que o WhatsApp deu a uma mensagem minha. Ela nasce com o relógio deste computador, que pode
   * estar adiantado ou atrasado, e aí ficaria fora de ordem em relação às recebidas (que já vêm com o do WhatsApp).
   */
  setSentAt(chatJid: string, id: string, at: number): boolean {
    return this.tx(() => {
      const changed = this.q("update messages set at = ? where chat_jid = ? and id = ? and from_me = 1 and at <> ?").run(at, chatJid, id, at).changes > 0;
      if (changed) this.refreshLast(chatJid);
      return changed;
    });
  }

  setAck(chatJid: string, id: string, ack: number): Message | null {
    const changed = this
      .q("update messages set ack = ? where chat_jid = ? and id = ? and from_me = 1 and coalesce(ack, 0) < ?")
      .run(ack, chatJid, id, ack).changes;
    return changed ? this.getMessage(chatJid, id) : null;
  }

  /**
   * Recibo de um participante (grupo) para uma mensagem minha; cada marco só avança. Devolve a mensagem e quantos
   * já leram (qualquer recibo põe pelo menos "entregue"; "lida por todos" é decidida por quem conhece o grupo).
   */
  recordReceipt(chatJid: string, id: string, participant: string, r: { deliveredAt?: number | null; readAt?: number | null; playedAt?: number | null }): { message: Message; readCount: number } | null {
    return this.tx(() => {
      const exists = this.q("select from_me from messages where chat_jid = ? and id = ?").get(chatJid, id) as Row | undefined;
      if (!exists || exists.from_me !== 1) return null;
      this
        .q(
          `insert into receipts (chat_jid, message_id, participant, delivered_at, read_at, played_at) values (?, ?, ?, ?, ?, ?)
           on conflict (chat_jid, message_id, participant) do update set
             delivered_at = coalesce(delivered_at, excluded.delivered_at),
             read_at = coalesce(read_at, excluded.read_at),
             played_at = coalesce(played_at, excluded.played_at)`,
        )
        .run(chatJid, id, participant, r.deliveredAt ?? r.readAt ?? r.playedAt ?? null, r.readAt ?? r.playedAt ?? null, r.playedAt ?? null);
      const readCount = Number((this.q("select count(*) as n from receipts where chat_jid = ? and message_id = ? and read_at is not null").get(chatJid, id) as Row).n);
      const message = this.setAck(chatJid, id, r.playedAt ? 5 : 3) ?? this.getMessage(chatJid, id);
      return message ? { message, readCount } : null;
    });
  }

  /** Quem recebeu, leu e ouviu uma mensagem minha, com nome resolvido (número quando não há contato). */
  messageReceipts(chatJid: string, id: string): Receipt[] {
    const rows = this
      .q("select participant, delivered_at, read_at, played_at from receipts where chat_jid = ? and message_id = ? order by coalesce(read_at, 9e15), coalesce(delivered_at, 9e15)")
      .all(chatJid, id) as Row[];
    return rows.map((r) => {
      const participant = String(r.participant);
      return {
        participant,
        name: this.contactName(participant) ?? `+${participant.split("@")[0]}`,
        deliveredAt: r.delivered_at == null ? null : Number(r.delivered_at),
        readAt: r.read_at == null ? null : Number(r.read_at),
        playedAt: r.played_at == null ? null : Number(r.played_at),
      };
    });
  }

  editMessage(chatJid: string, id: string, text: string, at = Date.now()): { message: Message; chat: Chat } | null {
    return this.tx(() => {
      const r = this.q("select text, participant, from_me from messages where chat_jid = ? and id = ?").get(chatJid, id) as Row | undefined;
      if (!r) return null;
      // Em grupo, mantém o "Autor: " na frente, como na mensagem original.
      const old = String(r.text);
      const body = this.stripAuthor(r);
      const next = body === old ? text : `${old.slice(0, old.length - body.length)}${text}`;
      if (next === old) return null;
      this.q("update messages set text = ?, edited_at = ? where chat_jid = ? and id = ?").run(next, at, chatJid, id);
      this.refreshPreview(chatJid, id, next);
      return { message: this.getMessage(chatJid, id)!, chat: this.getChat(chatJid)! };
    });
  }

  /** Resumo do áudio como prévia, se ele ainda for a última mensagem da conversa. */
  setAudioPreview(chatJid: string, id: string, text: string) {
    this.refreshPreview(chatJid, id, text);
  }

  /** Sobe a prioridade da IA para "alta"; false quando a conversa ainda não foi classificada. */
  raisePriority(jid: string, reason: string): boolean {
    const r = this.q("update chats set ai_priority = 'alta', ai_reason = ? where jid = ? and ai_label is not null and coalesce(ai_priority, '') <> 'alta'").run(reason, jid);
    if (r.changes > 0) return true;
    return !!this.q("select 1 from chats where jid = ? and ai_label is not null").get(jid);
  }

  /** A prévia da conversa acompanha a mudança quando ela é a última mensagem. */
  private refreshPreview(chatJid: string, id: string, text: string) {
    this
      .q("update chats set last_text = ? where jid = ? and last_at = (select at from messages where chat_jid = ? and id = ? and deleted_at is null)")
      .run(text, chatJid, chatJid, id);
  }

  /** Emoji vazio remove a reação. `sender` = "me" para as minhas. */
  setReaction(chatJid: string, messageId: string, sender: string, emoji: string, at = Date.now()): Message | null {
    if (!this.hasChat(chatJid)) return null;
    if (emoji) {
      this
        .q(
          `insert into reactions (chat_jid, message_id, sender, emoji, at) values (?, ?, ?, ?, ?)
           on conflict(chat_jid, message_id, sender) do update set emoji = excluded.emoji, at = excluded.at`,
        )
        .run(chatJid, messageId, sender, emoji, at);
    } else {
      this.q("delete from reactions where chat_jid = ? and message_id = ? and sender = ?").run(chatJid, messageId, sender);
    }
    return this.getMessage(chatJid, messageId);
  }

  // ---- LID ↔ número

  /** Nome conhecido de um contato (agenda ou perfil), mesmo sem conversa aberta. */
  contactName(jid: string): string | null {
    const r = this.q("select saved_name, push_name from contacts where jid = ?").get(jid) as Row | undefined;
    return (r?.saved_name as string) || (r?.push_name as string) || null;
  }

  /** Agenda: quem tem nome salvo, mesmo sem conversa. Grupos também usam saved_name e ficam de fora. */
  listContacts(): Contact[] {
    const rows = this.q("select jid, saved_name from contacts where saved_name is not null and saved_name <> '' and jid like '%@s.whatsapp.net'").all() as Row[];
    return rows
      .map((r) => ({ jid: String(r.jid), name: String(r.saved_name), phone: String(r.jid).split("@")[0] }))
      .sort((a, b) => a.name.localeCompare(b.name, "pt-BR", { sensitivity: "base" }));
  }

  savedName(jid: string): string | null {
    const r = this.q("select saved_name from contacts where jid = ?").get(jid) as Row | undefined;
    return (r?.saved_name as string) || null;
  }

  /** Tira da agenda; a conversa fica e o nome volta ao do perfil ou ao número. setNames não limpa nomes. */
  clearSavedName(jid: string): Chat | null {
    this.q("update contacts set saved_name = null where jid = ?").run(jid);
    this.q("update chats set saved_name = null where jid = ?").run(jid);
    return this.getChat(jid);
  }

  pnForLid(lid: string): string | null {
    const r = this.q("select pn from lid_map where lid = ?").get(lid) as Row | undefined;
    return r ? String(r.pn) : null;
  }

  /** Registra o par e funde a conversa que existia só pelo LID na conversa do número. */
  mapLid(lid: string, pn: string): Chat | null {
    return this.tx(() => {
      this.q("insert into lid_map (lid, pn) values (?, ?) on conflict(lid) do update set pn = excluded.pn").run(lid, pn);
      // Nome que chegou pelo LID passa a valer para o número.
      this
        .q(
          `insert into contacts (jid, saved_name, push_name) select ?, saved_name, push_name from contacts where jid = ? and true
           on conflict(jid) do update set saved_name = coalesce(contacts.saved_name, excluded.saved_name),
                                          push_name = coalesce(contacts.push_name, excluded.push_name)`,
        )
        .run(pn, lid);
      this
        .q(
          `update chats set saved_name = coalesce(saved_name, (select saved_name from contacts where jid = ?)),
                            push_name = coalesce(push_name, (select push_name from contacts where jid = ?))
           where jid = ?`,
        )
        .run(pn, pn, pn);
      const lidChat = this.q("select * from chats where jid = ?").get(lid) as Row | undefined;
      if (!lidChat) return null;
      const pnChat = this.q("select * from chats where jid = ?").get(pn) as Row | undefined;
      if (!pnChat) {
        this.q("update chats set jid = ? where jid = ?").run(pn, lid);
        this.q("update ai_usage set chat_jid = ? where chat_jid = ?").run(pn, lid);
        return this.getChat(pn);
      }
      this.q("update or ignore messages set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update or ignore reactions set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update or ignore chat_labels set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update or ignore poll_votes set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update or ignore pins set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update reminders set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update ai_usage set chat_jid = ? where chat_jid = ?").run(pn, lid);
      this.q("update chats set note = coalesce(note, (select note from chats where jid = ?)) where jid = ?").run(lid, pn);
      this
        .q(
          `update chats set
             unread = unread + ?,
             saved_name = coalesce(saved_name, ?),
             push_name = coalesce(push_name, ?),
             last_at = max(last_at, ?),
             last_text = case when ? > last_at then ? else last_text end,
             last_from_me = case when ? > last_at then ? else last_from_me end
           where jid = ?`,
        )
        .run(
          Number(lidChat.unread), lidChat.saved_name as string | null, lidChat.push_name as string | null,
          Number(lidChat.last_at), Number(lidChat.last_at), lidChat.last_text as string | null,
          Number(lidChat.last_at), Number(lidChat.last_from_me), pn,
        );
      this.q("delete from chats where jid = ?").run(lid);
      return this.getChat(pn);
    });
  }

  // ---- fotos de perfil (cache em disco; file null = sem foto ou foto privada)

  getPhoto(jid: string): { file: string | null; fetchedAt: number } | null {
    const r = this.q("select file, fetched_at from photos where jid = ?").get(jid) as Row | undefined;
    return r ? { file: (r.file as string) ?? null, fetchedAt: Number(r.fetched_at) } : null;
  }

  setPhoto(jid: string, file: string | null): void {
    this.q("insert into photos (jid, file, fetched_at) values (?, ?, ?) on conflict(jid) do update set file = excluded.file, fetched_at = excluded.fetched_at")
      .run(jid, file, Date.now());
  }

  /** Foto trocada no WhatsApp: a próxima consulta busca de novo. */
  forgetPhoto(jid: string): void {
    this.q("delete from photos where jid = ?").run(jid);
  }

  // ---- mídia

  /** Referência completa (com a chave) só para o download no servidor. */
  getMediaRef(jid: string, id: string): string | null {
    const r = this.q("select media from messages where chat_jid = ? and id = ?").get(jid, id) as Row | undefined;
    return typeof r?.media === "string" ? r.media : null;
  }

  /** Caminho novo depois que o celular subiu a mídia expirada de novo; a chave não muda. */
  updateMediaPath(jid: string, id: string, directPath: string, url: string): void {
    const ref = this.getMediaRef(jid, id);
    if (!ref) return;
    const media = { ...(JSON.parse(ref) as Record<string, unknown>), directPath, url };
    this.q("update messages set media = ? where chat_jid = ? and id = ?").run(JSON.stringify(media), jid, id);
  }

  // ---- aprendizado do Jev

  /**
   * Etiqueta escolhida à mão vira exemplo para o Jev: trecho das últimas mensagens de texto
   * do contato + a etiqueta certa. Guarda os 60 mais recentes, um por conversa.
   */
  recordLabelExample(jid: string, label: string): void {
    const texts = (this
      .q("select text from messages where chat_jid = ? and kind = 'text' and deleted_at is null order by at desc, rowid desc limit 8")
      .all(jid) as Row[]).map((r) => String(r.text)).reverse();
    const snippet = texts.join(" / ").slice(-600);
    if (!snippet) return;
    this.tx(() => {
      this.q("delete from label_examples where chat_jid = ?").run(jid);
      this.q("insert into label_examples (chat_jid, label, snippet, created_at) values (?, ?, ?, ?)").run(jid, label, snippet, Date.now());
      this.db.exec("delete from label_examples where id not in (select id from label_examples order by created_at desc limit 60)");
    });
  }

  /** Exemplos recentes de etiquetas que ainda existem, no máximo 2 por etiqueta. */
  labelExamples(excludeJid: string, limit = 10): LabelExample[] {
    const rows = this
      .q(
        `select label, snippet from label_examples
         where chat_jid <> ? and label in (select name from labels)
         order by created_at desc`,
      )
      .all(excludeJid) as Row[];
    const perLabel = new Map<string, number>();
    const out: LabelExample[] = [];
    for (const r of rows) {
      const label = String(r.label);
      if ((perLabel.get(label) ?? 0) >= 2) continue;
      perLabel.set(label, (perLabel.get(label) ?? 0) + 1);
      out.push({ label, snippet: String(r.snippet) });
      if (out.length >= limit) break;
    }
    return out;
  }

  // ---- nota e lembretes

  setNote(jid: string, note: string | null): Chat | null {
    this.q("update chats set note = ? where jid = ?").run(note?.trim() ? note : null, jid);
    return this.getChat(jid);
  }

  // ---- rascunho pendente (um por conversa; o mais novo substitui)
  // Se a conversa LID for fundida ao número (mapLid), o chat LID some e o rascunho cai pela cascata.

  setPendingDraft(jid: string, draft: { text: string; quotedId?: string | null; media?: PendingDraftMedia | null; source: string }): Chat | null {
    if (!this.hasChat(jid)) return null;
    this.q(
      `insert into drafts (chat_jid, text, quoted_id, media_body, media_mime, media_name, source, created_at) values (?, ?, ?, ?, ?, ?, ?, ?)
       on conflict(chat_jid) do update set text = excluded.text, quoted_id = excluded.quoted_id, media_body = excluded.media_body,
         media_mime = excluded.media_mime, media_name = excluded.media_name, source = excluded.source, created_at = excluded.created_at`,
    ).run(jid, draft.text, draft.quotedId ?? null, draft.media?.body ?? null, draft.media?.mimetype ?? null, draft.media?.fileName ?? null, draft.source, Date.now());
    return this.getChat(jid);
  }

  getPendingDraft(jid: string): PendingDraft | null {
    const r = this.q("select * from drafts where chat_jid = ?").get(jid) as Row | undefined;
    if (!r) return null;
    const body = r.media_body instanceof Uint8Array ? Buffer.from(r.media_body.buffer, r.media_body.byteOffset, r.media_body.byteLength) : null;
    return {
      text: String(r.text ?? ""),
      quotedId: (r.quoted_id as string) ?? null,
      media: body ? { body, mimetype: String(r.media_mime ?? "application/octet-stream"), fileName: String(r.media_name ?? "arquivo") } : null,
      source: String(r.source),
      createdAt: Number(r.created_at),
    };
  }

  clearPendingDraft(jid: string): boolean {
    return Number(this.q("delete from drafts where chat_jid = ?").run(jid).changes) > 0;
  }

  listReminders(jid: string): Reminder[] {
    return (this.q("select * from reminders where chat_jid = ? and done_at is null order by due_at").all(jid) as Row[]).map(toReminder);
  }

  addReminder(jid: string, dueAt: number, text: string): Reminder {
    const r = this
      .q("insert into reminders (chat_jid, due_at, text, created_at) values (?, ?, ?, ?) returning *")
      .get(jid, dueAt, text.trim(), Date.now()) as Row;
    return toReminder(r);
  }

  /** Conclui ou apaga; devolve a conversa do lembrete para atualizar a tela. */
  finishReminder(id: number, mode: "done" | "delete"): string | null {
    const r = this.q("select chat_jid from reminders where id = ?").get(id) as Row | undefined;
    if (!r) return null;
    if (mode === "done") this.q("update reminders set done_at = ? where id = ?").run(Date.now(), id);
    else this.q("delete from reminders where id = ?").run(id);
    return String(r.chat_jid);
  }

  /**
   * Lembretes que venceram e ainda não avisaram: marca como avisados e reabre a conversa,
   * para ela voltar para "Abertas". Devolve cada um com a conversa atualizada.
   */
  fireDueReminders(now = Date.now()): { reminder: Reminder; chat: Chat }[] {
    return this.tx(() => {
      const due = (this
        .q("select * from reminders where done_at is null and fired_at is null and due_at <= ? order by due_at")
        .all(now) as Row[]).map(toReminder);
      for (const r of due) {
        this.q("update reminders set fired_at = ? where id = ?").run(now, r.id);
        this.q("update chats set status = 'aberta' where jid = ?").run(r.chatJid);
      }
      return due.map((r) => ({ reminder: { ...r, firedAt: now }, chat: this.getChat(r.chatJid)! }));
    });
  }

  /** Conversas adiadas cuja hora chegou: voltam para "Abertas". */
  wakeSnoozed(now = Date.now()): Chat[] {
    return this.tx(() => {
      const due = (this.q("select jid from chats where snoozed_until is not null and snoozed_until <= ?").all(now) as Row[]).map((r) => String(r.jid));
      for (const jid of due) this.q("update chats set snoozed_until = null, status = 'aberta', archived = 0 where jid = ?").run(jid);
      return due.map((jid) => this.getChat(jid)!);
    });
  }

  // ---- respostas rápidas

  listQuickReplies(): QuickReply[] {
    return (this.q("select shortcut, text from quick_replies order by position").all() as Row[]).map((r) => ({
      shortcut: String(r.shortcut),
      text: String(r.text),
    }));
  }

  saveQuickReplies(list: QuickReply[]): QuickReply[] {
    this.tx(() => {
      this.db.exec("delete from quick_replies");
      const insert = this.q("insert into quick_replies (shortcut, text, position) values (?, ?, ?)");
      list.forEach((q, i) => insert.run(q.shortcut, q.text, i));
    });
    return this.listQuickReplies();
  }

  // ---- conta conectada

  /** Apaga conversas, mensagens e contatos deste computador. Etiquetas e configurações ficam. */
  clearConversations(): void {
    this.tx(() => {
      this.db.exec("delete from label_examples; delete from reminders; delete from poll_votes; delete from pins; delete from messages; delete from chats; delete from contacts; delete from lid_map;");
      // A agenda precisa ser pedida de novo na próxima conexão.
      this.setSetting("contacts_backfill", null);
    });
  }

  /**
   * Chamado quando o WhatsApp conecta. Se o número for outro, as conversas do número
   * anterior saem antes de chegar o histórico do novo. Devolve true se apagou.
   */
  switchAccount(number: string): boolean {
    const previous = this.getSetting("account");
    if (previous === number) return false;
    if (previous) this.clearConversations();
    this.setSetting("account", number);
    return previous !== null;
  }

  // ---- etiquetas e configurações

  listLabels(): Label[] {
    return (this.q("select name, description, wa_id from labels order by position").all() as Row[]).map((r) => ({
      name: String(r.name),
      description: String(r.description),
      waId: typeof r.wa_id === "string" && r.wa_id ? r.wa_id : null,
    }));
  }

  saveLabels(labels: Label[]): Label[] {
    this.tx(() => {
      // Quem salva sem `waId` (editor antigo) não perde o elo com o celular: ele é reaproveitado pelo nome.
      const previous = new Map((this.q("select name, wa_id from labels").all() as Row[]).map((r) => [String(r.name), r.wa_id as string | null]));
      this.db.exec("delete from labels");
      const insert = this.q("insert into labels (name, description, position, wa_id) values (?, ?, ?, ?)");
      labels.forEach((l, i) => insert.run(l.name, l.description, i, l.waId === undefined ? (previous.get(l.name) ?? null) : l.waId));
      // Etiqueta removida deixa de valer nas conversas.
      this
        .q(`update chats set label = null, label_source = null where label is not null and label not in (select name from labels)`)
        .run();
      this.q("delete from chat_labels where label not in (select name from labels)").run();
    });
    return this.listLabels();
  }

  // ---- etiquetas do WhatsApp Business (sincronizadas com o celular)

  listWaLabels(): WaLabel[] {
    return (this.q("select id, name, color, deleted, predefined_id from wa_labels order by name").all() as Row[]).map((r) => ({
      id: String(r.id),
      name: String(r.name),
      color: r.color == null ? null : Number(r.color),
      deleted: r.deleted === 1,
      predefinedId: (r.predefined_id as string) ?? null,
    }));
  }

  /**
   * Definição vinda do celular (criada, renomeada ou apagada). Renomear no celular renomeia a etiqueta local ligada,
   * em cascata nas conversas; apagar só desliga (a local continua, sem sincronizar). Sem local ligada, liga pela
   * igualdade do nome sem acento. Devolve true quando algo mudou na tela.
   */
  applyWaLabel(l: { id: string; name: string; color?: number | null; deleted?: boolean; predefinedId?: string | number | null }): boolean {
    return this.tx(() => {
      const name = l.name.trim();
      this
        .q(
          `insert into wa_labels (id, name, color, deleted, predefined_id, updated_at) values (?, ?, ?, ?, ?, ?)
           on conflict (id) do update set name = excluded.name, color = excluded.color, deleted = excluded.deleted, predefined_id = excluded.predefined_id, updated_at = excluded.updated_at`,
        )
        .run(l.id, name || l.id, l.color ?? null, l.deleted ? 1 : 0, l.predefinedId == null ? null : String(l.predefinedId), Date.now());
      const linked = this.q("select name from labels where wa_id = ?").get(l.id) as Row | undefined;
      if (l.deleted) {
        if (!linked) return false;
        this.q("update labels set wa_id = null where wa_id = ?").run(l.id);
        return true;
      }
      if (!name) return false;
      if (linked) {
        const current = String(linked.name);
        if (current === name) return false;
        if (this.q("select 1 from labels where name = ?").get(name)) return false; // já existe outra com esse nome: não mistura
        this.q("update labels set name = ? where name = ?").run(name, current);
        this.q("update chats set label = ? where label = ?").run(name, current);
        this.q("update chat_labels set label = ? where label = ?").run(name, current);
        this.q("update label_examples set label = ? where label = ?").run(name, current);
        return true;
      }
      const match = (this.q("select name from labels where wa_id is null").all() as Row[]).find((r) => sameLabelName(String(r.name), name));
      if (!match) return false;
      this.q("update labels set wa_id = ? where name = ?").run(l.id, String(match.name));
      return true;
    });
  }

  /** Conversa ganhou/perdeu uma etiqueta no celular. Idempotente; etiqueta não ligada a uma local é ignorada. */
  applyWaAssociation(jid: string, labelId: string, add: boolean): Chat | null {
    const linked = this.q("select name from labels where wa_id = ?").get(labelId) as Row | undefined;
    if (!linked || !this.getChat(jid)) return null;
    const name = String(linked.name);
    const changed = this.tx(() => {
      const chat = this.q("select label from chats where jid = ?").get(jid) as Row;
      if (add) {
        const has = chat.label === name || !!this.q("select 1 from chat_labels where chat_jid = ? and label = ?").get(jid, name);
        if (has) return false;
        if (chat.label == null) this.q("update chats set label = ?, label_source = 'manual' where jid = ?").run(name, jid);
        else this.q("insert or ignore into chat_labels (chat_jid, label) values (?, ?)").run(jid, name);
        return true;
      }
      const inExtras = this.q("delete from chat_labels where chat_jid = ? and label = ?").run(jid, name).changes > 0;
      if (chat.label === name) {
        // Principal saiu: promove a primeira extra (ou fica sem).
        const next = this.q("select label from chat_labels where chat_jid = ? order by label limit 1").get(jid) as Row | undefined;
        if (next) this.q("delete from chat_labels where chat_jid = ? and label = ?").run(jid, String(next.label));
        this.q("update chats set label = ?, label_source = ? where jid = ?").run(next ? String(next.label) : null, next ? "manual" : null, jid);
        return true;
      }
      return inExtras;
    });
    return changed ? this.getChat(jid) : null;
  }

  /** Ids do WhatsApp a associar/desassociar para o celular refletir a mudança de etiquetas de uma conversa. */
  waLabelDiff(before: Chat, after: Chat): { add: string[]; remove: string[] } {
    const ids = new Map((this.q("select name, wa_id from labels where wa_id is not null").all() as Row[]).map((r) => [String(r.name), String(r.wa_id)]));
    const all = (c: Chat) => new Set([...(c.label ? [c.label] : []), ...c.extraLabels].flatMap((n) => (ids.has(n) ? [ids.get(n)!] : [])));
    const a = all(before);
    const b = all(after);
    return { add: [...b].filter((id) => !a.has(id)), remove: [...a].filter((id) => !b.has(id)) };
  }

  /** Cria etiquetas locais para as do celular ainda sem elo (até o limite de 30). Devolve quantas criou e quantas ficaram de fora. */
  importWaLabels(): { created: number; skipped: number } {
    return this.tx(() => {
      const labels = this.listLabels();
      const linked = new Set(labels.map((l) => l.waId).filter(Boolean));
      const names = new Set(labels.map((l) => l.name));
      let created = 0;
      let skipped = 0;
      let position = labels.length;
      const insert = this.q("insert into labels (name, description, position, wa_id) values (?, ?, ?, ?)");
      for (const w of this.listWaLabels()) {
        if (w.deleted || linked.has(w.id)) continue;
        const same = labels.find((l) => !l.waId && sameLabelName(l.name, w.name));
        if (same) {
          this.q("update labels set wa_id = ? where name = ?").run(w.id, same.name);
          linked.add(w.id);
          continue;
        }
        if (names.has(w.name) || position >= 30) {
          skipped++;
          continue;
        }
        insert.run(w.name, "Etiqueta do WhatsApp Business.", position++, w.id);
        names.add(w.name);
        created++;
      }
      return { created, skipped };
    });
  }

  // ---- gastos com IA

  recordAiUsage(row: AiUsageRow): void {
    this.q(
      `insert into ai_usage (at, provider, kind, chat_jid, model, input_tokens, output_tokens, cached_tokens, cost_usd, label, confidence, needs_reply, urgent, ok)
       values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    ).run(
      row.at, row.provider, row.kind, row.chatJid, row.model,
      row.usage.inputTokens, row.usage.outputTokens, row.usage.cachedTokens, row.costUsd,
      row.label, row.confidence, row.needsReply, row.urgent, row.ok ? 1 : 0,
    );
  }

  /** Resumo para o painel de gastos. sinceAt = null: tudo. */
  aiUsageSummary(sinceAt: number | null, usdBrl: number, provider: Provider | null = null): AiUsageSummary {
    const since = sinceAt ?? 0;
    // Filtro opcional por provedor, aplicado a todas as consultas do painel.
    const pf = provider ? " and provider = ?" : "";
    const args: (number | string)[] = provider ? [since, provider] : [since];
    const totals = this.q(
      `select count(*) calls, coalesce(sum(ok = 0), 0) failures, coalesce(sum(input_tokens), 0) input_tokens,
              coalesce(sum(output_tokens), 0) output_tokens, coalesce(sum(cached_tokens), 0) cached_tokens, coalesce(sum(cost_usd), 0) cost_usd
       from ai_usage where at >= ?${pf}`,
    ).get(...args) as Row;
    const group = (col: "kind" | "provider") =>
      this.q(
        `select ${col} k, count(*) calls, coalesce(sum(input_tokens + output_tokens), 0) tokens, coalesce(sum(cost_usd), 0) cost_usd
         from ai_usage where at >= ?${pf} group by ${col} order by cost_usd desc, calls desc`,
      ).all(...args) as Row[];
    // Dia em America/Sao_Paulo: o SQLite só conhece UTC, então o agrupamento por dia é feito aqui.
    const dayKey = new Intl.DateTimeFormat("en-CA", { timeZone: "America/Sao_Paulo", year: "numeric", month: "2-digit", day: "2-digit" });
    const days = new Map<string, { calls: number; costUsd: number }>();
    for (const r of this.q(`select at, cost_usd from ai_usage where at >= ?${pf} order by at`).all(...args) as Row[]) {
      const key = dayKey.format(Number(r.at));
      const d = days.get(key) ?? { calls: 0, costUsd: 0 };
      d.calls++;
      d.costUsd += Number(r.cost_usd);
      days.set(key, d);
    }
    const cls = this.q(
      `select count(*) total, coalesce(sum(ok = 0), 0) failures, avg(case when ok = 1 then confidence end) avg_confidence,
              avg(case when ok = 1 then needs_reply end) needs_reply, avg(case when ok = 1 then urgent end) urgent
       from ai_usage where kind = 'classificar' and at >= ?${pf}`,
    ).get(...args) as Row;
    const byLabel = this.q(
      `select label, count(*) count, avg(confidence) avg_confidence from ai_usage
       where kind = 'classificar' and ok = 1 and label is not null and at >= ?${pf} group by label order by count desc, label`,
    ).all(...args) as Row[];
    const topChats = this.q(
      `select u.chat_jid jid, c.saved_name, c.push_name, count(*) calls, coalesce(sum(u.cost_usd), 0) cost_usd
       from ai_usage u left join chats c on c.jid = u.chat_jid
       where u.chat_jid is not null and u.at >= ?${pf.replace("provider", "u.provider")} group by u.chat_jid order by cost_usd desc, calls desc limit 5`,
    ).all(...args) as Row[];
    const claude = { apiCalls: 0, apiUsd: 0, planCalls: 0, planTokens: 0, planEquivUsd: 0 };
    if (!provider || provider === "claude") {
      for (const r of this.q("select model, input_tokens, output_tokens, cached_tokens, cost_usd from ai_usage where provider = 'claude' and at >= ?").all(since) as Row[]) {
        const model = r.model == null ? null : String(r.model);
        if (model && model in CLAUDE_API_RATES) {
          claude.apiCalls++;
          claude.apiUsd += Number(r.cost_usd);
        } else {
          const usage = { inputTokens: Number(r.input_tokens), outputTokens: Number(r.output_tokens), cachedTokens: Number(r.cached_tokens) };
          claude.planCalls++;
          claude.planTokens += usage.inputTokens + usage.outputTokens;
          claude.planEquivUsd += claudePlanEquivalentUsd(model, usage);
        }
      }
    }
    const n = (v: unknown) => (v == null ? null : Number(v));
    return {
      sinceAt,
      usdBrl,
      provider,
      claude,
      totals: {
        calls: Number(totals.calls), failures: Number(totals.failures), inputTokens: Number(totals.input_tokens),
        outputTokens: Number(totals.output_tokens), cachedTokens: Number(totals.cached_tokens), costUsd: Number(totals.cost_usd),
      },
      byKind: group("kind").map((r) => ({ kind: r.k as UsageKind, calls: Number(r.calls), tokens: Number(r.tokens), costUsd: Number(r.cost_usd) })),
      byProvider: group("provider").map((r) => ({ provider: r.k as Provider, calls: Number(r.calls), tokens: Number(r.tokens), costUsd: Number(r.cost_usd) })),
      byDay: [...days].map(([day, d]) => ({ day, ...d })),
      classification: {
        total: Number(cls.total),
        failures: Number(cls.failures),
        avgConfidence: n(cls.avg_confidence),
        needsReplyShare: n(cls.needs_reply),
        urgentShare: n(cls.urgent),
        byLabel: byLabel.map((r) => ({ label: String(r.label), count: Number(r.count), avgConfidence: Number(r.avg_confidence) })),
      },
      topChats: topChats.map((r) => {
        const jid = String(r.jid);
        const phone = phoneOf(jid);
        return {
          jid,
          name: (r.saved_name as string) || (r.push_name as string) || (phone ? `+${phone}` : "Conversa apagada"),
          calls: Number(r.calls),
          costUsd: Number(r.cost_usd),
        };
      }),
    };
  }

  listSettings(): [key: string, value: string][] {
    return (this.q("select key, value from settings order by key").all() as Row[]).map((r) => [String(r.key), String(r.value)]);
  }

  getSetting(key: string): string | null {
    const r = this.q("select value from settings where key = ?").get(key) as Row | undefined;
    return r ? String(r.value) : null;
  }

  setSetting(key: string, value: string | null): void {
    if (value === null) this.q("delete from settings where key = ?").run(key);
    else this.q("insert into settings (key, value) values (?, ?) on conflict(key) do update set value = excluded.value").run(key, value);
  }

  // ---- vigilância da operação

  vigilanciaNivel(osId: string): Nivel | null {
    const row = this.q("select nivel from vigilancia_alertas where os_id = ?").get(osId) as Row | undefined;
    return row ? (String(row.nivel) as Nivel) : null;
  }

  vigilanciaRegistrar(osId: string, nivel: Nivel, saidaAt: number, at: number): void {
    this.q(
      `insert into vigilancia_alertas (os_id, nivel, saida_at, enviado_em) values (?, ?, ?, ?)
       on conflict(os_id) do update set nivel = excluded.nivel, saida_at = excluded.saida_at, enviado_em = excluded.enviado_em`,
    ).run(osId, nivel, saidaAt, at);
  }

  /** Apaga o estado das OS cuja saída já passou; devolve quantas saíram. */
  vigilanciaLimpar(saidaAntesDe: number): number {
    return Number(this.q("delete from vigilancia_alertas where saida_at < ?").run(saidaAntesDe).changes);
  }

  geocacheGet(endereco: string): Coord | null {
    const row = this.q("select lat, lon from vigilancia_geocache where endereco = ?").get(endereco) as Row | undefined;
    return row ? { lat: Number(row.lat), lon: Number(row.lon) } : null;
  }

  geocacheSet(endereco: string, coord: Coord, at: number): void {
    this.q("insert or replace into vigilancia_geocache (endereco, lat, lon, criado_em) values (?, ?, ?, ?)").run(endereco, coord.lat, coord.lon, at);
  }
}
