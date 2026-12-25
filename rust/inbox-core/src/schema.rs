//! Esquema do banco, o de `server/db.ts` mais as trancadas: o mesmo `inbox.db` serve ao app antigo e ao novo.

pub const SCHEMA: &str = r#"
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
-- Cobre os totais de IA da lista de conversas sem ler a tabela.
-- (chat_jid, at) crescente lido de trás para frente dá "at desc, rowid desc" sem ordenar.
create index if not exists messages_chat_at_asc on messages(chat_jid, at);
drop index if exists messages_chat_at;
-- Histórico de ligações de todas as conversas sem varrer as mensagens.
create index if not exists messages_calls on messages(at) where kind = 'call';
create index if not exists ai_usage_chat_totals on ai_usage(chat_jid, input_tokens, output_tokens, cost_usd);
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
-- Fora de `chats` para a tranca continuar valendo depois de apagar a conversa ou zerar tudo.
create table if not exists locked_chats (jid text primary key);
-- Os LIDs do contato contam: linhas antigas (exemplos, uso de IA) podem ter ficado neles.
create view if not exists locked_jids as
  select jid from locked_chats union all select lid from lid_map where pn in (select jid from locked_chats);
"#;

pub const SEARCH_SCHEMA: &str = r#"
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
"#;

/// Colunas acrescentadas depois da primeira versão (SQLite não tem "add column if not exists").
pub const COLUMNS: &[(&str, &str, &str)] = &[
    ("chats", "note", "text"),
    ("messages", "participant", "text"),
    ("messages", "media", "text"),
    ("chats", "ai_priority", "text"),
    ("chats", "ai_reason", "text"),
    ("messages", "quoted", "text"),
    ("messages", "deleted_at", "integer"),
    ("messages", "ack", "integer"),
    ("messages", "edited_at", "integer"),
    ("messages", "raw", "blob"),
    ("messages", "unread", "integer not null default 0"),
    ("messages", "contacts", "text"),
    ("chats", "pinned_at", "integer"),
    ("chats", "archived", "integer not null default 0"),
    ("chats", "muted_until", "integer"),
    ("chats", "snoozed_until", "integer"),
    ("chats", "auto_transcribe", "text"),
    ("chats", "auto_translate", "text"),
    ("chats", "translate_lang", "text"),
    ("messages", "extra", "text"),
    ("messages", "starred", "integer not null default 0"),
    ("chats", "marked_unread", "integer not null default 0"),
    ("chats", "ephemeral", "integer"),
    ("messages", "forwarded", "integer not null default 0"),
    ("labels", "wa_id", "text"),
];

/// Condição das consultas que atravessam conversas: mensagens de conversa trancada não saem em nenhuma delas.
pub const NOT_LOCKED: &str = "chat_jid not in (select jid from locked_jids)";

pub const CHAT_SELECT: &str = "select c.jid, c.saved_name, c.push_name, c.last_at, c.last_text, c.last_from_me, c.unread, c.status, c.label, c.label_source,
  c.ai_label, c.ai_confidence, c.ai_needs_reply, c.ai_urgent, c.ai_at, c.ai_error, c.note, c.ai_priority, c.ai_reason,
  c.pinned_at, c.archived, c.muted_until, c.snoozed_until, c.auto_transcribe, c.marked_unread, c.ephemeral,
  (select min(due_at) from reminders r where r.chat_jid = c.jid and r.done_at is null) as reminder_at,
  (select json_group_array(json_object('id', p.message_id, 'until', p.until, 'at', p.at, 'text', m.text, 'fromMe', m.from_me))
     from pins p left join messages m on m.chat_jid = p.chat_jid and m.id = p.message_id
     where p.chat_jid = c.jid and p.until > unixepoch() * 1000) as pins,
  (select count(*) from ai_usage u where u.chat_jid = c.jid) as ai_calls,
  (select coalesce(sum(input_tokens + output_tokens), 0) from ai_usage u where u.chat_jid = c.jid) as ai_tokens,
  (select coalesce(sum(cost_usd), 0) from ai_usage u where u.chat_jid = c.jid) as ai_cost,
  (select group_concat(label, char(31)) from chat_labels l where l.chat_jid = c.jid) as extra_labels,
  (select json_object('text', d.text, 'hasMedia', d.media_body is not null, 'source', d.source, 'createdAt', d.created_at)
     from drafts d where d.chat_jid = c.jid) as pending_draft,
  c.auto_translate, c.translate_lang, exists (select 1 from locked_jids k where k.jid = c.jid)
  from chats c";

/// Colunas da mensagem para a tela (sem `raw`, que só serve ao retry).
/// Só as colunas de `chats`, na mesma ordem de `CHAT_SELECT`; os extras (lembrete, fixadas, IA,
/// etiquetas, rascunho) vêm em consultas agrupadas (`Store::list_chats`), uma vez por tabela em
/// vez de 7 subconsultas por conversa.
pub const CHAT_BASE_SELECT: &str = "select c.jid, c.saved_name, c.push_name, c.last_at, c.last_text, c.last_from_me, c.unread, c.status, c.label, c.label_source,
  c.ai_label, c.ai_confidence, c.ai_needs_reply, c.ai_urgent, c.ai_at, c.ai_error, c.note, c.ai_priority, c.ai_reason,
  c.pinned_at, c.archived, c.muted_until, c.snoozed_until, c.auto_transcribe, c.marked_unread, c.ephemeral,
  null, null, 0, 0, 0, null, null, c.auto_translate, c.translate_lang, exists (select 1 from locked_jids k where k.jid = c.jid)
  from chats c";

pub const MESSAGE_COLUMNS: &str = "chat_jid, id, participant, from_me, at, text, kind, media, quoted, deleted_at, ack, edited_at, contacts, extra, starred, forwarded";
