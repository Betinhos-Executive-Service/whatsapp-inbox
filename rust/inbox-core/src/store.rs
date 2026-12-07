//! Banco local (`inbox.db`), porte de `server/db.ts`.
//!
//! Uma conexão de escrita e um pool de leitura: o WAL deixa várias leituras correrem
//! em paralelo com a escrita (no Node tudo passava por um único thread).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde_json::{Map, Value};

use crate::js::{fts_match, js_string, locale_cmp, locale_cmp_base, now_ms};
use crate::schema::{CHAT_BASE_SELECT, CHAT_SELECT, COLUMNS, MESSAGE_COLUMNS, SCHEMA, SEARCH_SCHEMA};
use crate::types::*;

pub const DELETED_TEXT: &str = "Mensagem apagada";
pub const WAITING_TEXT: &str = "Aguardando esta mensagem. Se demorar, veja no celular.";

pub const DEFAULT_LABELS: &[(&str, &str)] = &[
    ("Cotação", "Pedido de preço, orçamento ou proposta de serviço."),
    ("Reserva", "Agendamento, confirmação ou alteração de um serviço."),
    ("Operação", "Serviço em andamento: motorista, horário, local, atraso."),
    ("Financeiro", "Pagamento, cobrança, nota fiscal ou comprovante."),
    ("Pessoal", "Assunto pessoal, sem relação com trabalho."),
    ("Outros", "Assunto claramente fora das demais etiquetas."),
];

/// INBOX_NO_CACHE=1 desliga o cache de respostas (benchmark do caminho frio).
fn no_cache() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("INBOX_NO_CACHE").as_deref() == Ok("1"))
}

pub struct Store {
    path: String,
    writer: Mutex<Connection>,
    readers: Vec<Mutex<Connection>>,
    next: AtomicUsize,
    /// Sobe a cada escrita (ao pegar e ao soltar a conexão): invalida o cache da lista de conversas.
    generation: AtomicU64,
    chats_cache: Mutex<Option<ChatsCache>>,
    json_cache: Mutex<HashMap<String, (u64, Arc<[u8]>)>>,
    /// Totais de IA por conversa, refeitos só quando `ai_usage` muda (assinatura: contagem, maior e soma dos rowid).
    ai_totals: Mutex<Option<((i64, i64, i64), Arc<HashMap<String, AiUsageTotals>>)>>,
    /// Conversas mexidas por escritas desde a última `take_touched`: base para invalidar o cache só do necessário.
    touched: Mutex<Touched>,
    /// Espelha "Manter conversas arquivadas" do celular: mensagem nova não tira do arquivo.
    keep_archived: AtomicBool,
}

/// Conversas alteradas por escritas. `all` = algo que vale para todas (nomes de contato, etiquetas, apagar tudo).
#[derive(Default, Debug, Clone)]
pub struct Touched {
    pub all: bool,
    pub jids: HashSet<String>,
}

struct ChatsCache {
    generation: u64,
    limit: i64,
    /// Primeiro `until` de mensagem fixada: depois dele a lista muda sem escrita.
    expires_at: i64,
    json: Arc<[u8]>,
}

/// Conexão de escrita; ao soltar, invalida os caches de leitura.
pub struct WriteGuard<'a> {
    conn: MutexGuard<'a, Connection>,
    generation: &'a AtomicU64,
    touched: &'a Mutex<Touched>,
}

impl WriteGuard<'_> {
    /// Marca a conversa como alterada por esta escrita.
    pub fn touch(&self, jid: &str) {
        let mut t = self.touched.lock().unwrap_or_else(|e| e.into_inner());
        if !t.all {
            t.jids.insert(jid.to_string());
        }
    }

    /// Marca todas as conversas (a escrita pode ter mexido em qualquer uma).
    pub fn touch_all(&self) {
        let mut t = self.touched.lock().unwrap_or_else(|e| e.into_inner());
        t.all = true;
        t.jids.clear();
    }
}

impl Deref for WriteGuard<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.conn
    }
}

impl DerefMut for WriteGuard<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

impl Drop for WriteGuard<'_> {
    fn drop(&mut self) {
        self.generation.fetch_add(1, AtomicOrdering::SeqCst);
    }
}

fn tune(conn: &Connection) -> Result<()> {
    conn.execute_batch("pragma foreign_keys = on; pragma busy_timeout = 5000; pragma cache_size = -4000; pragma temp_store = memory;")?;
    conn.set_prepared_statement_cache_capacity(128);
    Ok(())
}

pub fn phone_of(jid: &str) -> Option<String> {
    jid.strip_suffix("@s.whatsapp.net").map(|_| jid.split('@').next().unwrap_or("").to_string())
}

impl Store {
    pub fn open(path: &str) -> Result<Self> {
        let writer = Connection::open(path)?;
        writer.execute_batch(SCHEMA)?;
        tune(&writer)?;
        for (table, column, ddl) in COLUMNS {
            let exists: bool = {
                let mut stmt = writer.prepare(&format!("pragma table_info({table})"))?;
                let names: Vec<String> = stmt.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?;
                names.iter().any(|n| n == column)
            };
            if !exists {
                writer.execute_batch(&format!("alter table {table} add column {column} {ddl}"))?;
            }
        }
        migrate_usage_providers(&writer)?;
        setup_search(&writer)?;
        let labels: i64 = writer.query_row("select count(*) from labels", [], |r| r.get(0))?;
        if labels == 0 {
            for (i, (name, desc)) in DEFAULT_LABELS.iter().enumerate() {
                writer.execute("insert into labels (name, description, position) values (?, ?, ?)", params![name, desc, i as i64])?;
            }
        }
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 4);
        let mut readers = Vec::with_capacity(n);
        for _ in 0..n {
            let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI)?;
            tune(&c)?;
            readers.push(Mutex::new(c));
        }
        Ok(Self { path: path.to_string(), writer: Mutex::new(writer), readers, next: AtomicUsize::new(0), generation: AtomicU64::new(0), chats_cache: Mutex::new(None), json_cache: Mutex::new(HashMap::new()), ai_totals: Mutex::new(None), touched: Mutex::new(Touched::default()), keep_archived: AtomicBool::new(true) })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// Conexão de leitura livre (ou a próxima da fila, esperando).
    pub fn read(&self) -> MutexGuard<'_, Connection> {
        for c in &self.readers {
            if let Ok(g) = c.try_lock() {
                return g;
            }
        }
        let i = self.next.fetch_add(1, AtomicOrdering::Relaxed) % self.readers.len();
        self.readers[i].lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn write(&self) -> WriteGuard<'_> {
        let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        self.generation.fetch_add(1, AtomicOrdering::SeqCst);
        WriteGuard { conn, generation: &self.generation, touched: &self.touched }
    }

    /// Resposta JSON de leitura reaproveitada até a próxima escrita (mensagens, busca).
    pub fn cached_json<T: serde::Serialize>(&self, key: String, f: impl FnOnce(&Self) -> Result<T>) -> Result<Arc<[u8]>> {
        if no_cache() {
            return Ok(serde_json::to_vec(&f(self)?)?.into());
        }
        let generation = self.generation.load(AtomicOrdering::SeqCst);
        if let Some((g, json)) = self.json_cache.lock().unwrap().get(&key) {
            if *g == generation {
                return Ok(json.clone());
            }
        }
        let json: Arc<[u8]> = serde_json::to_vec(&f(self)?)?.into();
        let mut cache = self.json_cache.lock().unwrap();
        if cache.len() >= 512 {
            cache.retain(|_, (g, _)| *g == generation);
            if cache.len() >= 512 {
                cache.clear();
            }
        }
        cache.insert(key, (generation, json.clone()));
        Ok(json)
    }

    /// Lista de conversas já em JSON, reaproveitada até a próxima escrita.
    pub fn list_chats_json(&self, limit: i64) -> Result<Arc<[u8]>> {
        let generation = self.generation.load(AtomicOrdering::SeqCst);
        let now = now_ms();
        if no_cache() {
            return Ok(serde_json::to_vec(&self.list_chats(limit)?)?.into());
        }
        if let Some(c) = self.chats_cache.lock().unwrap().as_ref() {
            if c.generation == generation && c.limit == limit && now < c.expires_at {
                return Ok(c.json.clone());
            }
        }
        let list = self.list_chats(limit)?;
        let expires_at = list.iter().flat_map(|c| c.pins.iter().map(|p| p.until)).min().unwrap_or(i64::MAX);
        let json: Arc<[u8]> = serde_json::to_vec(&list)?.into();
        *self.chats_cache.lock().unwrap() = Some(ChatsCache { generation, limit, expires_at, json: json.clone() });
        Ok(json)
    }

    /// Conversas tocadas por escritas desde a última chamada (e zera o registro).
    pub fn take_touched(&self) -> Touched {
        std::mem::take(&mut *self.touched.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn keep_archived(&self) -> bool {
        self.keep_archived.load(AtomicOrdering::Relaxed)
    }

    pub fn set_keep_archived(&self, keep: bool) {
        self.keep_archived.store(keep, AtomicOrdering::Relaxed);
    }

    /// Transação na conexão de escrita.
    pub fn tx<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut conn = self.write();
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    // ---- conversas

    pub fn list_chats(&self, limit: i64) -> Result<Vec<Chat>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached(&format!("{CHAT_BASE_SELECT} where c.last_at > 0 order by c.last_at desc limit ?"))?;
        let mut chats: Vec<Chat> = stmt.query_map([limit], to_chat)?.collect::<Result<_, _>>()?;
        let ai = self.ai_totals(&conn)?;
        fill_chat_extras(&conn, &ai, &mut chats)?;
        Ok(chats)
    }

    fn ai_totals(&self, conn: &Connection) -> Result<Arc<HashMap<String, AiUsageTotals>>> {
        let sig: (i64, i64, i64) = conn
            .prepare_cached("select count(*), coalesce(max(rowid), 0), coalesce(sum(rowid), 0) from ai_usage")?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        if let Some((s, map)) = self.ai_totals.lock().unwrap().as_ref() {
            if *s == sig {
                return Ok(map.clone());
            }
        }
        // Soma na ordem do índice (conversa, rowid), a mesma da subconsulta: o total em ponto flutuante não muda.
        let mut stmt = conn.prepare_cached(
            "select chat_jid, count(*), coalesce(sum(input_tokens + output_tokens), 0), coalesce(sum(cost_usd), 0)
               from ai_usage indexed by ai_usage_chat where chat_jid is not null group by chat_jid",
        )?;
        let map: HashMap<String, AiUsageTotals> = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, AiUsageTotals { calls: opt_i64(r, 1)?.unwrap_or(0), tokens: opt_i64(r, 2)?.unwrap_or(0), cost_usd: opt_f64(r, 3)?.unwrap_or(0.0) }))
            })?
            .collect::<Result<_, _>>()?;
        let map = Arc::new(map);
        *self.ai_totals.lock().unwrap() = Some((sig, map.clone()));
        Ok(map)
    }

    pub fn has_chat(&self, jid: &str) -> Result<bool> {
        let conn = self.read();
        Ok(conn.prepare_cached("select 1 from chats where jid = ?")?.exists([jid])?)
    }

    pub fn get_chat(&self, jid: &str) -> Result<Option<Chat>> {
        let conn = self.read();
        get_chat_on(&conn, jid)
    }

    // ---- mensagens

    pub fn list_messages(&self, jid: &str, before: Option<i64>, limit: i64) -> Result<Vec<Message>> {
        let conn = self.read();
        let rows = match before {
            Some(b) => query_rows(
                &conn,
                &format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ? and at <= ? order by at desc, rowid desc limit ?"),
                params![jid, b, limit],
            )?,
            None => query_rows(
                &conn,
                &format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ? order by at desc, rowid desc limit ?"),
                params![jid, limit],
            )?,
        };
        let mut out = decorate(&conn, jid, rows)?;
        out.reverse();
        Ok(out)
    }

    pub fn list_messages_around(&self, jid: &str, id: &str, before: i64, max: i64) -> Result<Option<Vec<Message>>> {
        let conn = self.read();
        let at: Option<i64> = conn.prepare_cached("select at from messages where chat_jid = ? and id = ?")?.query_row([jid, id], |r| r.get(0)).optional()?;
        let Some(at) = at else { return Ok(None) };
        let mut older = query_rows(
            &conn,
            &format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ? and at < ? order by at desc, rowid desc limit ?"),
            params![jid, at, before],
        )?;
        older.reverse();
        let newer = query_rows(
            &conn,
            &format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ? and at >= ? order by at asc, rowid asc limit ?"),
            params![jid, at, max],
        )?;
        older.extend(newer);
        Ok(Some(decorate(&conn, jid, older)?))
    }

    pub fn get_message(&self, chat_jid: &str, id: &str) -> Result<Option<Message>> {
        let conn = self.read();
        get_message_on(&conn, chat_jid, id)
    }

    pub fn search_in_chat(&self, jid: &str, query: &str, limit: i64) -> Result<Vec<Value>> {
        let Some(m) = fts_match(query) else { return Ok(vec![]) };
        let conn = self.read();
        let mut stmt = conn.prepare_cached(
            "select f.id, m.at from messages_fts f join messages m on m.rowid = f.rowid
             where messages_fts match ? and f.chat_jid = ? and m.deleted_at is null
             order by m.at desc, m.rowid desc limit ?",
        )?;
        let rows = stmt.query_map(params![m, jid, limit], |r| {
            let id: String = r.get(0)?;
            let at: i64 = r.get(1)?;
            Ok(serde_json::json!({ "id": id, "at": at }))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn search(&self, query: &str, limit: i64) -> Result<Vec<SearchHit>> {
        let Some(m) = fts_match(query) else { return Ok(vec![]) };
        let conn = self.read();
        let mut stmt = conn.prepare_cached(
            // Ordena e corta antes; o trecho (caro) sai só para os que ficam. Mesmo resultado, ~2x mais rápido.
            "select t.chat_jid, t.id, t.at, t.from_me, snippet(messages_fts, 0, char(2), char(3), '…', 12)
             from (select m.rowid r, m.chat_jid, m.id, m.at, m.from_me
                   from messages_fts f join messages m on m.rowid = f.rowid
                   where messages_fts match ?1 and m.deleted_at is null
                   order by m.at desc, m.rowid desc limit ?2) t
             join messages_fts on messages_fts.rowid = t.r and messages_fts match ?1
             order by t.at desc, t.r desc",
        )?;
        let rows = stmt.query_map(params![m, limit], |r| {
            Ok(SearchHit {
                chat_jid: r.get(0)?,
                id: r.get(1)?,
                at: r.get(2)?,
                from_me: r.get::<_, i64>(3)? == 1,
                snippet: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn list_starred(&self, limit: i64) -> Result<Vec<Message>> {
        let conn = self.read();
        let rows = query_rows(
            &conn,
            &format!("select {MESSAGE_COLUMNS} from messages where starred = 1 and deleted_at is null order by at desc, rowid desc limit ?"),
            params![limit],
        )?;
        // Cada mensagem é decorada com as reações e votos da própria conversa.
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let jid = r.chat_jid.clone();
            out.extend(decorate(&conn, &jid, vec![r])?);
        }
        Ok(out)
    }

    // ---- contatos, etiquetas, configurações

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached(
            "select jid, saved_name from contacts where saved_name is not null and saved_name <> '' and jid like '%@s.whatsapp.net'",
        )?;
        let mut list: Vec<Contact> = stmt
            .query_map([], |r| {
                let jid: String = r.get(0)?;
                let phone = jid.split('@').next().unwrap_or("").to_string();
                Ok(Contact { jid, name: r.get(1)?, phone })
            })?
            .collect::<Result<_, _>>()?;
        list.sort_by(|a, b| locale_cmp_base(&a.name, &b.name));
        Ok(list)
    }

    pub fn contact_name(&self, jid: &str) -> Result<Option<String>> {
        let conn = self.read();
        contact_name_on(&conn, jid)
    }

    pub fn list_labels(&self) -> Result<Vec<Label>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached("select name, description, wa_id from labels order by position")?;
        let rows = stmt.query_map([], |r| {
            let wa: Option<String> = r.get(2)?;
            Ok(Label { name: r.get(0)?, description: r.get(1)?, wa_id: wa.filter(|s| !s.is_empty()) })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn list_quick_replies(&self) -> Result<Vec<QuickReply>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached("select shortcut, text from quick_replies order by position")?;
        let rows = stmt.query_map([], |r| Ok(QuickReply { shortcut: r.get(0)?, text: r.get(1)? }))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.read();
        Ok(conn.prepare_cached("select value from settings where key = ?")?.query_row([key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: Option<&str>) -> Result<()> {
        let conn = self.write();
        match value {
            None => conn.prepare_cached("delete from settings where key = ?")?.execute([key])?,
            Some(v) => conn
                .prepare_cached("insert into settings (key, value) values (?, ?) on conflict(key) do update set value = excluded.value")?
                .execute([key, v])?,
        };
        Ok(())
    }
}

fn migrate_usage_providers(conn: &Connection) -> Result<()> {
    let sql: Option<String> = conn
        .query_row("select sql from sqlite_master where type = 'table' and name = 'ai_usage'", [], |r| r.get(0))
        .optional()?;
    let Some(sql) = sql else { return Ok(()) };
    if sql.contains("'claude'") && sql.contains("'vigilancia'") {
        return Ok(());
    }
    let start = SCHEMA.find("create table if not exists ai_usage").unwrap();
    let end = SCHEMA.find("create index if not exists ai_usage_at").unwrap();
    conn.execute_batch(&format!(
        "begin;
      alter table ai_usage rename to ai_usage_old;
      {}
      insert into ai_usage select * from ai_usage_old;
      drop table ai_usage_old;
      create index if not exists ai_usage_at on ai_usage(at desc);
      create index if not exists ai_usage_chat on ai_usage(chat_jid);
      commit;",
        &SCHEMA[start..end]
    ))?;
    Ok(())
}

/// Índice de busca: monta na primeira vez e refaz se não bater com as mensagens.
fn setup_search(conn: &Connection) -> Result<()> {
    conn.execute_batch(SEARCH_SCHEMA)?;
    let (messages, indexed): (i64, i64) = conn.query_row(
        "select (select count(*) from messages) as messages,
                (select count(*) from messages_fts f join messages m on m.rowid = f.rowid and m.id = f.id and m.chat_jid = f.chat_jid) as indexed",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if messages == indexed {
        return Ok(());
    }
    conn.execute_batch(
        "begin;
      delete from messages_fts;
      insert into messages_fts (rowid, text, chat_jid, id) select rowid, text, chat_jid, id from messages;
      commit;",
    )?;
    Ok(())
}

// ---- linhas → tipos da tela

pub(crate) fn opt_i64<I: rusqlite::RowIndex>(r: &Row, name: I) -> rusqlite::Result<Option<i64>> {
    use rusqlite::types::ValueRef;
    Ok(match r.get_ref(name)? {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i),
        ValueRef::Real(f) => Some(f as i64),
        ValueRef::Text(t) => std::str::from_utf8(t).ok().and_then(|s| s.trim().parse::<f64>().ok()).map(|f| f as i64),
        ValueRef::Blob(_) => None,
    })
}

pub(crate) fn opt_f64<I: rusqlite::RowIndex>(r: &Row, name: I) -> rusqlite::Result<Option<f64>> {
    use rusqlite::types::ValueRef;
    Ok(match r.get_ref(name)? {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i as f64),
        ValueRef::Real(f) => Some(f),
        ValueRef::Text(t) => std::str::from_utf8(t).ok().and_then(|s| s.trim().parse::<f64>().ok()),
        ValueRef::Blob(_) => None,
    })
}

pub(crate) fn opt_str<I: rusqlite::RowIndex>(r: &Row, name: I) -> rusqlite::Result<Option<String>> {
    use rusqlite::types::ValueRef;
    Ok(match r.get_ref(name)? {
        ValueRef::Null => None,
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(crate::js::js_number(f)),
        ValueRef::Blob(b) => Some(String::from_utf8_lossy(b).into_owned()),
    })
}

pub(crate) fn is_one<I: rusqlite::RowIndex>(r: &Row, name: I) -> rusqlite::Result<bool> {
    Ok(matches!(r.get_ref(name)?, rusqlite::types::ValueRef::Integer(1)))
}

pub(crate) fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.is_empty())
}

/// Lê pela posição (ordem de `CHAT_SELECT`): buscar a coluna pelo nome custava ~2 ms na lista.
pub fn to_chat(r: &Row) -> rusqlite::Result<Chat> {
    let jid: String = r.get(0)?;
    let phone = phone_of(&jid);
    let is_group = jid.ends_with("@g.us");
    let saved_name = opt_str(r, 1)?;
    let push_name = opt_str(r, 2)?;
    let name = non_empty(saved_name.clone()).or_else(|| non_empty(push_name)).unwrap_or_else(|| match &phone {
        Some(p) => format!("+{p}"),
        None if is_group => "Grupo sem nome".into(),
        None => "Contato sem número".into(),
    });
    let ai = match opt_str(r, 10)? {
        None => None,
        Some(label) => {
            let priority = opt_str(r, 17)?.filter(|p| p == "alta" || p == "media" || p == "baixa");
            Some(ChatAi {
                label,
                confidence: opt_f64(r, 11)?.unwrap_or(0.0),
                needs_reply: opt_f64(r, 12)?.unwrap_or(0.0),
                urgent: opt_f64(r, 13)?.unwrap_or(0.0),
                priority,
                reason: non_empty(opt_str(r, 18)?),
                at: opt_i64(r, 14)?.unwrap_or(0),
            })
        }
    };
    let mut extra_labels: Vec<String> = match opt_str(r, 31)? {
        Some(s) if !s.is_empty() => s.split('\u{1f}').map(str::to_string).collect(),
        _ => vec![],
    };
    extra_labels.sort_by(|a, b| locale_cmp(a, b));
    let ephemeral = opt_i64(r, 25)?.filter(|e| *e > 0);
    let auto_transcribe = opt_str(r, 23)?.filter(|s| s == "on" || s == "off");
    Ok(Chat {
        saved: !is_group && saved_name.is_some_and(|s| !s.is_empty()),
        jid,
        name,
        phone,
        is_group,
        last_at: opt_i64(r, 3)?.unwrap_or(0),
        last_text: opt_str(r, 4)?,
        last_from_me: is_one(r, 5)?,
        unread: opt_i64(r, 6)?.unwrap_or(0),
        status: opt_str(r, 7)?.unwrap_or_default(),
        label: opt_str(r, 8)?,
        label_source: opt_str(r, 9)?,
        ai,
        ai_error: opt_str(r, 15)?,
        note: non_empty(opt_str(r, 16)?),
        reminder_at: opt_i64(r, 26)?,
        ai_usage: AiUsageTotals {
            calls: opt_i64(r, 28)?.unwrap_or(0),
            tokens: opt_i64(r, 29)?.unwrap_or(0),
            cost_usd: opt_f64(r, 30)?.unwrap_or(0.0),
        },
        extra_labels,
        pinned_at: opt_i64(r, 19)?,
        archived: is_one(r, 20)?,
        muted_until: opt_i64(r, 21)?,
        snoozed_until: opt_i64(r, 22)?,
        auto_transcribe,
        marked_unread: is_one(r, 24)?,
        ephemeral,
        pins: parse_pins(opt_str(r, 27)?.as_deref()),
        pending_draft: parse_pending_draft(opt_str(r, 32)?.as_deref()),
    })
}

/// Os campos que `CHAT_SELECT` tira de subconsultas, com os mesmos valores, numa consulta por tabela.
fn fill_chat_extras(conn: &Connection, ai: &HashMap<String, AiUsageTotals>, chats: &mut [Chat]) -> Result<()> {
    let at: HashMap<String, usize> = chats.iter().enumerate().map(|(i, c)| (c.jid.clone(), i)).collect();
    let mut each = |sql: &str, f: &mut dyn FnMut(&mut Chat, &Row) -> rusqlite::Result<()>| -> Result<()> {
        let mut stmt = conn.prepare_cached(sql)?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(&i) = at.get(r.get_ref(0)?.as_str()?) {
                f(&mut chats[i], r)?;
            }
        }
        Ok(())
    };
    each("select chat_jid, min(due_at) from reminders where done_at is null group by chat_jid", &mut |c, r| {
        c.reminder_at = opt_i64(r, 1)?;
        Ok(())
    })?;
    each(
        "select p.chat_jid, json_group_array(json_object('id', p.message_id, 'until', p.until, 'at', p.at, 'text', m.text, 'fromMe', m.from_me))
           from pins p left join messages m on m.chat_jid = p.chat_jid and m.id = p.message_id
           where p.until > unixepoch() * 1000 group by p.chat_jid",
        &mut |c, r| {
            c.pins = parse_pins(opt_str(r, 1)?.as_deref());
            Ok(())
        },
    )?;
    each("select chat_jid, label from chat_labels", &mut |c, r| {
        c.extra_labels.push(opt_str(r, 1)?.unwrap_or_default());
        Ok(())
    })?;
    each(
        "select chat_jid, json_object('text', text, 'hasMedia', media_body is not null, 'source', source, 'createdAt', created_at) from drafts",
        &mut |c, r| {
            c.pending_draft = parse_pending_draft(opt_str(r, 1)?.as_deref());
            Ok(())
        },
    )?;
    for c in chats.iter_mut() {
        if let Some(t) = ai.get(&c.jid) {
            c.ai_usage = t.clone();
        }
    }
    for c in chats.iter_mut().filter(|c| !c.extra_labels.is_empty()) {
        // group_concat de uma etiqueta vazia dava "" e virava lista vazia.
        if c.extra_labels.len() == 1 && c.extra_labels[0].is_empty() {
            c.extra_labels.clear();
        }
        c.extra_labels.sort_by(|a, b| locale_cmp(a, b));
    }
    Ok(())
}

fn parse_pending_draft(raw: Option<&str>) -> Option<PendingDraftSummary> {
    let d: Map<String, Value> = serde_json::from_str(raw?).ok()?;
    let text = match d.get("text") {
        None | Some(Value::Null) => String::new(),
        v => js_string(v),
    };
    let source = match d.get("source") {
        None | Some(Value::Null) => "claude".into(),
        v => js_string(v),
    };
    Some(PendingDraftSummary {
        text,
        has_media: d.get("hasMedia").is_some_and(truthy),
        source,
        created_at: d.get("createdAt").and_then(Value::as_f64).unwrap_or(0.0) as i64,
    })
}

pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn parse_pins(raw: Option<&str>) -> Vec<PinnedRef> {
    let Some(raw) = raw else { return vec![] };
    let Ok(list) = serde_json::from_str::<Vec<Map<String, Value>>>(raw) else { return vec![] };
    let now = now_ms() as f64;
    let mut pins: Vec<(f64, PinnedRef)> = list
        .into_iter()
        .filter(|p| p.get("until").and_then(Value::as_f64).unwrap_or(0.0) > now)
        .map(|p| {
            let at = p.get("at").and_then(Value::as_f64).unwrap_or(0.0);
            (
                at,
                PinnedRef {
                    id: js_string(p.get("id")),
                    until: p.get("until").and_then(Value::as_f64).unwrap_or(0.0) as i64,
                    text: p.get("text").and_then(Value::as_str).map(str::to_string),
                    from_me: p.get("fromMe").and_then(Value::as_i64) == Some(1),
                },
            )
        })
        .collect();
    pins.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    pins.into_iter().map(|(_, p)| p).collect()
}

/// Linha crua de mensagem (colunas de `MESSAGE_COLUMNS`).
pub struct MsgRow {
    pub chat_jid: String,
    pub id: String,
    pub participant: Option<String>,
    pub from_me: bool,
    pub at: i64,
    pub text: String,
    pub kind: String,
    pub media: Option<String>,
    pub quoted: Option<String>,
    pub deleted: bool,
    pub ack: Option<i64>,
    pub edited_at: Option<i64>,
    pub contacts: Option<String>,
    pub extra: Option<String>,
    pub starred: bool,
    pub forwarded: i64,
}

/// Lê pela posição (ordem de `MESSAGE_COLUMNS`).
fn msg_row(r: &Row) -> rusqlite::Result<MsgRow> {
    Ok(MsgRow {
        chat_jid: opt_str(r, 0)?.unwrap_or_default(),
        id: opt_str(r, 1)?.unwrap_or_default(),
        participant: opt_str(r, 2)?,
        from_me: is_one(r, 3)?,
        at: opt_i64(r, 4)?.unwrap_or(0),
        text: opt_str(r, 5)?.unwrap_or_else(|| "null".into()),
        kind: opt_str(r, 6)?.unwrap_or_else(|| "null".into()),
        media: opt_str(r, 7)?,
        quoted: opt_str(r, 8)?,
        deleted: !matches!(r.get_ref(9)?, rusqlite::types::ValueRef::Null),
        ack: opt_i64(r, 10)?,
        edited_at: opt_i64(r, 11)?,
        contacts: opt_str(r, 12)?,
        extra: opt_str(r, 13)?,
        starred: is_one(r, 14)?,
        forwarded: match r.get_ref(15)? {
            rusqlite::types::ValueRef::Integer(2) => 2,
            rusqlite::types::ValueRef::Integer(1) => 1,
            _ => 0,
        },
    })
}

pub fn query_rows(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<Vec<MsgRow>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(p, msg_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn parse_media(raw: Option<&str>) -> Option<Value> {
    let m: Value = serde_json::from_str(raw?).ok()?;
    let obj = m.as_object()?;
    let mut out = Map::new();
    let pass = |k: &str| obj.get(k).cloned();
    if let Some(v) = pass("type") {
        out.insert("type".into(), v);
    }
    if let Some(v) = pass("mimetype") {
        out.insert("mimetype".into(), v);
    }
    let or_null = |k: &str| match obj.get(k) {
        None | Some(Value::Null) => Value::Null,
        Some(v) => v.clone(),
    };
    out.insert("fileName".into(), or_null("fileName"));
    out.insert("size".into(), or_null("size"));
    out.insert("seconds".into(), or_null("seconds"));
    out.insert("ptt".into(), Value::Bool(obj.get("ptt") == Some(&Value::Bool(true))));
    let waveform = match obj.get("waveform") {
        Some(Value::Array(a)) if !a.is_empty() => Value::Array(
            a.iter()
                .map(|x| match x {
                    Value::Number(n) => Value::Number(n.clone()),
                    Value::Bool(b) => Value::from(*b as i64),
                    Value::Null => Value::from(0),
                    Value::String(s) => s.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null),
                    _ => Value::Null,
                })
                .collect(),
        ),
        _ => Value::Null,
    };
    out.insert("waveform".into(), waveform);
    let album = match obj.get("album") {
        Some(Value::String(s)) if !s.is_empty() => Value::String(s.clone()),
        _ => Value::Null,
    };
    out.insert("album".into(), album);
    Some(Value::Object(out))
}

fn parse_quoted(raw: Option<&str>) -> Option<QuotedRef> {
    let q: Value = serde_json::from_str(raw?).ok()?;
    if q.is_null() {
        return None;
    }
    let get = |k: &str| q.get(k);
    Some(QuotedRef {
        id: js_string(get("id")),
        text: match get("text") {
            None | Some(Value::Null) => String::new(),
            v => js_string(v),
        },
        from_me: get("fromMe") == Some(&Value::Bool(true)),
        author: match get("author") {
            None => Value::Null,
            Some(v) => v.clone(),
        },
    })
}

/// Extra da mensagem para a tela: a enquete perde o segredo dos votos.
pub fn parse_extra(raw: Option<&str>) -> Option<Value> {
    let mut v: Value = serde_json::from_str(raw?).ok()?;
    if v.is_null() {
        return None;
    }
    if let Value::Object(o) = &mut v {
        if o.get("type").and_then(Value::as_str) == Some("poll") {
            o.insert("secret".into(), Value::Null);
        }
    }
    Some(v)
}

fn to_message(r: MsgRow, reactions: Vec<Reaction>, poll: Option<PollResult>) -> Message {
    let media = parse_media(r.media.as_deref());
    let deleted = r.deleted;
    let original = (deleted && r.kind != "deleted").then(|| Original { text: r.text.clone(), kind: r.kind.clone(), media: media.clone() });
    Message {
        chat_jid: r.chat_jid,
        id: r.id,
        from_me: r.from_me,
        at: r.at,
        text: if deleted { DELETED_TEXT.into() } else { r.text },
        kind: if deleted { "deleted".into() } else { r.kind },
        media: if deleted { None } else { media },
        quoted: if deleted { None } else { parse_quoted(r.quoted.as_deref()) },
        deleted,
        sender: non_empty(r.participant),
        ack: r.ack,
        edited_at: r.edited_at,
        reactions: if deleted { vec![] } else { reactions },
        contacts: if deleted { None } else { r.contacts.as_deref().and_then(|c| serde_json::from_str(c).ok()) },
        extra: if deleted { None } else { parse_extra(r.extra.as_deref()) },
        poll: if deleted { None } else { poll },
        starred: r.starred,
        forwarded: if deleted { 0 } else { r.forwarded },
        original,
    }
}

pub fn get_chat_on(conn: &Connection, jid: &str) -> Result<Option<Chat>> {
    Ok(conn.prepare_cached(&format!("{CHAT_SELECT} where c.jid = ?"))?.query_row([jid], to_chat).optional()?)
}

pub fn get_message_on(conn: &Connection, chat_jid: &str, id: &str) -> Result<Option<Message>> {
    let rows = query_rows(conn, &format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ? and id = ?"), params![chat_jid, id])?;
    if rows.is_empty() {
        return Ok(None);
    }
    Ok(decorate(conn, chat_jid, rows)?.pop())
}

pub fn contact_name_on(conn: &Connection, jid: &str) -> Result<Option<String>> {
    let r: Option<(Option<String>, Option<String>)> = conn
        .prepare_cached("select saved_name, push_name from contacts where jid = ?")?
        .query_row([jid], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(r.and_then(|(s, p)| non_empty(s).or_else(|| non_empty(p))))
}

pub fn pn_for_lid_on(conn: &Connection, lid: &str) -> Result<Option<String>> {
    Ok(conn.prepare_cached("select pn from lid_map where lid = ?")?.query_row([lid], |r| r.get(0)).optional()?)
}

/// Nome de quem reagiu ou votou: "Você", o nome do contato (também pelo número de um LID), o número ou "Participante".
pub fn person_name(conn: &Connection, jid: &str) -> Result<String> {
    if jid == "me" {
        return Ok("Você".into());
    }
    let pn = if jid.ends_with("@lid") { pn_for_lid_on(conn, jid)? } else { None };
    let name = match contact_name_on(conn, jid)? {
        Some(n) => Some(n),
        None => match &pn {
            Some(p) => contact_name_on(conn, p)?,
            None => None,
        },
    };
    if let Some(n) = name {
        return Ok(n);
    }
    Ok(match phone_of(pn.as_deref().unwrap_or(jid)) {
        Some(p) => format!("+{p}"),
        None => "Participante".into(),
    })
}

/// Linhas do banco viram mensagens da tela, com reações e votos das enquetes.
pub fn decorate(conn: &Connection, chat_jid: &str, rows: Vec<MsgRow>) -> Result<Vec<Message>> {
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut reactions = reactions_of(conn, chat_jid, &ids)?;
    let mut polls = poll_results(conn, chat_jid, &rows)?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let re = reactions.remove(&r.id).unwrap_or_default();
            let po = polls.remove(&r.id);
            to_message(r, re, po)
        })
        .collect())
}

fn reactions_of(conn: &Connection, chat_jid: &str, ids: &[&str]) -> Result<HashMap<String, Vec<Reaction>>> {
    let mut out: HashMap<String, Vec<Reaction>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut stmt = conn.prepare_cached(
        "select message_id, sender, emoji from reactions where chat_jid = ? and message_id in (select value from json_each(?)) order by at",
    )?;
    let list = serde_json::to_string(ids)?;
    let rows: Vec<(String, String, String)> = stmt.query_map(params![chat_jid, list], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let mut names: HashMap<String, String> = HashMap::new();
    for (id, sender, emoji) in rows {
        let name = match names.get(&sender) {
            Some(n) => n.clone(),
            None => {
                let n = person_name(conn, &sender)?;
                names.insert(sender.clone(), n.clone());
                n
            }
        };
        out.entry(id).or_default().push(Reaction { emoji, from_me: sender == "me", name });
    }
    Ok(out)
}

fn poll_results(conn: &Connection, chat_jid: &str, rows: &[MsgRow]) -> Result<HashMap<String, PollResult>> {
    let mut out = HashMap::new();
    let polls: Vec<&MsgRow> = rows.iter().filter(|r| r.kind == "poll").collect();
    if polls.is_empty() {
        return Ok(out);
    }
    let ids: Vec<&str> = polls.iter().map(|r| r.id.as_str()).collect();
    let mut stmt =
        conn.prepare_cached("select poll_id, voter, options from poll_votes where chat_jid = ? and poll_id in (select value from json_each(?)) order by at")?;
    let votes: Vec<(String, String, String)> =
        stmt.query_map(params![chat_jid, serde_json::to_string(&ids)?], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    for r in polls {
        let Some(extra) = parse_extra(r.extra.as_deref()) else { continue };
        if extra.get("type").and_then(Value::as_str) != Some("poll") {
            continue;
        }
        let names: Vec<String> = extra.get("options").and_then(Value::as_array).map(|a| a.iter().map(|o| js_string(Some(o))).collect()).unwrap_or_default();
        let mut options: Vec<PollOption> = names.into_iter().map(|name| PollOption { name, count: 0, mine: false, voters: vec![] }).collect();
        let mut voters = 0;
        for (poll_id, voter, picked) in &votes {
            if poll_id != &r.id {
                continue;
            }
            let Ok(picked) = serde_json::from_str::<Vec<Value>>(picked) else { continue };
            if picked.is_empty() {
                continue;
            }
            voters += 1;
            let name = person_name(conn, voter)?;
            for o in options.iter_mut() {
                if !picked.iter().any(|p| p.as_str() == Some(o.name.as_str())) {
                    continue;
                }
                o.count += 1;
                o.voters.push(name.clone());
                if voter == "me" {
                    o.mine = true;
                }
            }
        }
        out.insert(r.id.clone(), PollResult { options, voters });
    }
    Ok(out)
}
