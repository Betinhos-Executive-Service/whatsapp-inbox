//! Banco local (`inbox.db`), porte de `server/db.ts`.
//!
//! Uma conexão de escrita e um pool de leitura: o WAL deixa várias leituras correrem
//! em paralelo com a escrita (no Node tudo passava por um único thread).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde_json::{Map, Value};

use crate::js::{fts_match, js_string, locale_cmp, locale_cmp_base, now_ms};
use crate::schema::{CHAT_BASE_SELECT, CHAT_SELECT, COLUMNS, MESSAGE_COLUMNS, NOT_LOCKED, SCHEMA, SEARCH_SCHEMA};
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
    /// Versão por conversa (e global): invalida só as respostas daquela conversa.
    versions: Mutex<Versions>,
    chat_json_cache: Mutex<HashMap<String, ((u64, u64), Arc<[u8]>)>>,
    /// Espelha "Manter conversas arquivadas" do celular: mensagem nova não tira do arquivo.
    keep_archived: AtomicBool,
}

/// Conversas alteradas por escritas. `all` = algo que vale para todas (nomes de contato, etiquetas, apagar tudo).
#[derive(Default, Debug, Clone)]
pub struct Touched {
    pub all: bool,
    pub jids: HashSet<String>,
}

#[derive(Default)]
struct Versions {
    all: u64,
    per: HashMap<String, u64>,
}

/// Uma conversa da lista já serializada, com a chave de ordem do SQLite (`last_at desc`, empate pelo rowid).
struct ChatRow {
    jid: String,
    last_at: i64,
    rowid: i64,
    pin_until: i64,
    json: Vec<u8>,
}

struct ChatsCache {
    generation: u64,
    limit: i64,
    /// Primeiro `until` de mensagem fixada: depois dele a lista muda sem escrita.
    expires_at: i64,
    rows: Vec<ChatRow>,
    json: Arc<[u8]>,
}

impl ChatsCache {
    fn rebuild(&mut self) {
        self.rows.sort_by(|a, b| b.last_at.cmp(&a.last_at).then(a.rowid.cmp(&b.rowid)));
        self.assemble();
    }

    /// Junta o JSON das linhas na ordem em que estão e recalcula quando a lista expira.
    fn assemble(&mut self) {
        self.expires_at = self.rows.iter().map(|r| r.pin_until).min().unwrap_or(i64::MAX);
        let mut out = Vec::with_capacity(self.rows.iter().map(|r| r.json.len() + 1).sum::<usize>() + 2);
        out.push(b'[');
        for (i, r) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(&r.json);
        }
        out.push(b']');
        self.json = out.into();
    }
}

fn chat_row(conn: &Connection, c: &Chat) -> Result<ChatRow> {
    let rowid: i64 = conn.prepare_cached("select rowid from chats where jid = ?")?.query_row([&c.jid], |r| r.get(0))?;
    Ok(ChatRow { jid: c.jid.clone(), last_at: c.last_at, rowid, pin_until: c.pins.iter().map(|p| p.until).min().unwrap_or(i64::MAX), json: serde_json::to_vec(c)? })
}

/// Conexão de escrita; ao soltar, publica o que a escrita mexeu e invalida os caches de leitura.
/// Escrita que mudou linhas sem chamar `touch`/`touch_all`/`no_chat_effect` vale como `touch_all` (conservador).
pub struct WriteGuard<'a> {
    conn: MutexGuard<'a, Connection>,
    generation: &'a AtomicU64,
    touched: &'a Mutex<Touched>,
    versions: &'a Mutex<Versions>,
    pending: RefCell<Touched>,
    marked: Cell<bool>,
    changes_before: i64,
}

impl WriteGuard<'_> {
    /// Marca a conversa como alterada por esta escrita.
    pub fn touch(&self, jid: &str) {
        self.marked.set(true);
        let mut t = self.pending.borrow_mut();
        if !t.all {
            t.jids.insert(jid.to_string());
        }
    }

    /// Marca todas as conversas (a escrita pode ter mexido em qualquer uma).
    pub fn touch_all(&self) {
        self.marked.set(true);
        let mut t = self.pending.borrow_mut();
        t.all = true;
        t.jids.clear();
    }

    /// Declara que a escrita não muda nada que apareça na lista de conversas nem nas mensagens (configuração, respostas rápidas…).
    pub fn no_chat_effect(&self) {
        self.marked.set(true);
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
        let mut p = std::mem::take(&mut *self.pending.borrow_mut());
        if !self.marked.get() && self.conn.total_changes() as i64 != self.changes_before {
            p.all = true;
        }
        // Publica antes de subir a geração: quem vê a geração nova já encontra as conversas tocadas.
        if p.all || !p.jids.is_empty() {
            {
                let mut v = self.versions.lock().unwrap_or_else(|e| e.into_inner());
                if p.all {
                    v.all += 1;
                    v.per.clear();
                } else {
                    for j in &p.jids {
                        *v.per.entry(j.clone()).or_insert(0) += 1;
                    }
                }
            }
            let mut t = self.touched.lock().unwrap_or_else(|e| e.into_inner());
            if p.all {
                t.all = true;
                t.jids.clear();
            } else if !t.all {
                t.jids.extend(p.jids);
            }
            // Só escrita com efeito invalida a busca e a lista: configuração e escrita vazia (lembretes a cada 30 s) não.
            self.generation.fetch_add(1, AtomicOrdering::SeqCst);
        }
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
        drop_vigilancia(&writer)?;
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
        Ok(Self { path: path.to_string(), writer: Mutex::new(writer), readers, next: AtomicUsize::new(0), generation: AtomicU64::new(0), chats_cache: Mutex::new(None), json_cache: Mutex::new(HashMap::new()), ai_totals: Mutex::new(None), touched: Mutex::new(Touched::default()), versions: Mutex::new(Versions::default()), chat_json_cache: Mutex::new(HashMap::new()), keep_archived: AtomicBool::new(true) })
    }

    /// Confere o índice de busca linha a linha e refaz se algo saiu do lugar. Lento: rodar fora da abertura.
    /// Devolve se refez.
    pub fn check_search(&self) -> Result<bool> {
        if search_matches(&self.read())? {
            return Ok(false);
        }
        // Pelo `write`: sobe a geração, e as buscas guardadas em `json_cache` com o índice errado saem.
        rebuild_search(&self.write())?;
        Ok(true)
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
        let changes_before = conn.total_changes() as i64;
        WriteGuard { conn, generation: &self.generation, touched: &self.touched, versions: &self.versions, pending: RefCell::new(Touched::default()), marked: Cell::new(false), changes_before }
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

    /// Resposta JSON de leitura de uma conversa, reaproveitada até alguma escrita tocar nela (ou em todas).
    pub fn cached_chat_json<T: serde::Serialize>(&self, jid: &str, key: String, f: impl FnOnce(&Self) -> Result<T>) -> Result<Arc<[u8]>> {
        if no_cache() {
            return Ok(serde_json::to_vec(&f(self)?)?.into());
        }
        let version = {
            let v = self.versions.lock().unwrap_or_else(|e| e.into_inner());
            (v.all, v.per.get(jid).copied().unwrap_or(0))
        };
        if let Some((g, json)) = self.chat_json_cache.lock().unwrap().get(&key) {
            if *g == version {
                return Ok(json.clone());
            }
        }
        let json: Arc<[u8]> = serde_json::to_vec(&f(self)?)?.into();
        let mut cache = self.chat_json_cache.lock().unwrap();
        if cache.len() >= 512 {
            let v = self.versions.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|k, (g, _)| {
                let jid = k.split('\u{1}').next().unwrap_or("");
                *g == (v.all, v.per.get(jid).copied().unwrap_or(0))
            });
            if cache.len() >= 512 {
                cache.clear();
            }
        }
        cache.insert(key, (version, json.clone()));
        Ok(json)
    }

    /// Lista de conversas já em JSON. Muda só o que as escritas tocaram: relê as conversas tocadas,
    /// reordena e reserializa; o resultado é idêntico a refazer tudo (`list_chats`).
    pub fn list_chats_json(&self, limit: i64) -> Result<Arc<[u8]>> {
        if no_cache() {
            return Ok(serde_json::to_vec(&self.list_chats(limit)?)?.into());
        }
        let generation = self.generation.load(AtomicOrdering::SeqCst);
        let now = now_ms();
        let mut cache = self.chats_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref() {
            if c.generation == generation && c.limit == limit && now < c.expires_at {
                return Ok(c.json.clone());
            }
        }
        let touched = self.take_touched();
        let out = self.refresh_chats(&mut cache, limit, generation, now, touched);
        if out.is_err() {
            // As conversas tocadas já saíram do registro: sem cache confiável, refaz tudo na próxima.
            *cache = None;
        }
        out
    }

    fn refresh_chats(&self, cache: &mut Option<ChatsCache>, limit: i64, generation: u64, now: i64, touched: Touched) -> Result<Arc<[u8]>> {
        if let Some(c) = cache.as_mut() {
            // Lista cheia (cortada no limite): uma conversa que sai ou desce pode trazer outra de fora; refaz tudo.
            let fits = c.limit == limit && now < c.expires_at && !touched.all && (c.rows.len() as i64) < limit;
            if fits {
                if !touched.jids.is_empty() {
                    let conn = self.read();
                    for jid in &touched.jids {
                        c.rows.retain(|r| &r.jid != jid);
                        if let Some(chat) = get_chat_on(&conn, jid)?.filter(|c| c.last_at > 0 && !c.locked) {
                            c.rows.push(chat_row(&conn, &chat)?);
                        }
                    }
                    c.rebuild();
                }
                c.generation = generation;
                return Ok(c.json.clone());
            }
        }
        let conn = self.read();
        let mut stmt = conn.prepare_cached(&format!("{CHAT_BASE_SELECT} where c.last_at > 0 and c.jid not in (select jid from locked_jids) order by c.last_at desc limit ?"))?;
        let mut chats: Vec<Chat> = stmt.query_map([limit], to_chat)?.collect::<Result<_, _>>()?;
        let ai = self.ai_totals(&conn)?;
        fill_chat_extras(&conn, &ai, &mut chats)?;
        let rows = chats.iter().map(|c| chat_row(&conn, c)).collect::<Result<Vec<_>>>()?;
        let mut c = ChatsCache { generation, limit, expires_at: i64::MAX, rows, json: Arc::from(Vec::new()) };
        // A ordem vem do SQLite: guarda como veio e só reordena nas atualizações incrementais.
        c.assemble();
        let out = c.json.clone();
        *cache = Some(c);
        Ok(out)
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
        let mut stmt = conn.prepare_cached(&format!("{CHAT_BASE_SELECT} where c.last_at > 0 and c.jid not in (select jid from locked_jids) order by c.last_at desc limit ?"))?;
        let mut chats: Vec<Chat> = stmt.query_map([limit], to_chat)?.collect::<Result<_, _>>()?;
        let ai = self.ai_totals(&conn)?;
        fill_chat_extras(&conn, &ai, &mut chats)?;
        Ok(chats)
    }

    // ---- trancadas: toda consulta que atravessa conversas as deixa de fora; quem lê por jid confere `is_locked` antes.

    pub fn list_locked_chats(&self) -> Result<Vec<Chat>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached(&format!("{CHAT_SELECT} where c.jid in (select jid from locked_jids) order by c.last_at desc"))?;
        Ok(stmt.query_map([], to_chat)?.collect::<Result<_, _>>()?)
    }

    /// JIDs trancados, com os LIDs dos mesmos contatos; ficam mesmo sem a conversa no banco.
    pub fn locked_jids(&self) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached("select jid from locked_jids")?;
        Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    pub fn any_locked(&self) -> Result<bool> {
        let conn = self.read();
        Ok(conn.prepare_cached("select 1 from locked_chats")?.exists([])?)
    }

    /// Vale também para o LID do contato, que aponta para a mesma conversa.
    pub fn is_locked(&self, jid: &str) -> Result<bool> {
        let conn = self.read();
        Ok(conn.prepare_cached("select 1 from locked_jids where jid = ?")?.exists([jid])?)
    }

    pub fn set_locked(&self, jid: &str, locked: bool) -> Result<()> {
        let w = self.write();
        w.touch(jid);
        let sql = if locked { "insert or ignore into locked_chats (jid) values (?)" } else { "delete from locked_chats where jid = ?" };
        w.prepare_cached(sql)?.execute([jid])?;
        Ok(())
    }

    /// Não lidas da conta, como a interface soma para o selo: arquivadas não entram.
    pub fn unread_total(&self) -> Result<u32> {
        let conn = self.read();
        Ok(conn.prepare_cached("select coalesce(sum(unread), 0) from chats where last_at > 0 and unread > 0 and archived = 0 and jid not in (select jid from locked_jids)")?.query_row([], |r| r.get(0))?)
    }

    fn ai_totals(&self, conn: &Connection) -> Result<Arc<HashMap<String, AiUsageTotals>>> {
        // Assinatura e soma leem o mesmo índice, que tem todas as colunas: a tabela nunca sai do disco.
        let sig: (i64, i64, i64) = conn
            .prepare_cached("select count(*), coalesce(max(rowid), 0), coalesce(sum(rowid), 0) from ai_usage indexed by ai_usage_chat_totals")?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        if let Some((s, map)) = self.ai_totals.lock().unwrap().as_ref() {
            if *s == sig {
                return Ok(map.clone());
            }
        }
        // Soma na ordem do índice, a mesma da subconsulta do `CHAT_SELECT`: o total em ponto flutuante não muda.
        let mut stmt = conn.prepare_cached(
            "select chat_jid, count(*), coalesce(sum(input_tokens + output_tokens), 0), coalesce(sum(cost_usd), 0)
               from ai_usage indexed by ai_usage_chat_totals where chat_jid is not null group by chat_jid",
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
        let mut stmt = conn.prepare_cached(&format!(
            // Ordena e corta antes; o trecho (caro) sai só para os que ficam. Mesmo resultado, ~2x mais rápido.
            "select t.chat_jid, t.id, t.at, t.from_me, snippet(messages_fts, 0, char(2), char(3), '…', 12)
             from (select m.rowid r, m.chat_jid, m.id, m.at, m.from_me
                   from messages_fts f join messages m on m.rowid = f.rowid
                   where messages_fts match ?1 and m.deleted_at is null and m.{NOT_LOCKED}
                   order by m.at desc, m.rowid desc limit ?2) t
             join messages_fts on messages_fts.rowid = t.r and messages_fts match ?1
             order by t.at desc, t.r desc",
        ))?;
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
            &format!("select {MESSAGE_COLUMNS} from messages where starred = 1 and deleted_at is null and {NOT_LOCKED} order by at desc, rowid desc limit ?"),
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

    // ---- ligações

    /// Histórico de ligações de todas as conversas, mais recentes primeiro. `before` é o `next` da página anterior,
    /// já lido por `call_cursor`.
    pub fn list_calls(&self, missed: bool, before: Option<(i64, i64)>, limit: i64) -> Result<CallHistoryPage> {
        let (at, rowid) = before.unwrap_or((i64::MAX, i64::MAX));
        let conn = self.read();
        // Ligação de conversa trancada fica só dentro da conversa, mesmo com a pasta aberta.
        let mut stmt = conn.prepare_cached(&format!(
            "select m.chat_jid, m.id, m.at, m.from_me, m.extra, c.saved_name, c.push_name, m.rowid,
                    m.from_me = 0 and coalesce(json_extract(m.info, '$.outgoing'), 0) = 0
                        and coalesce(json_extract(m.info, '$.outcome') = 'missed', m.text like '%perdida') as missed
             from (select rowid, *, case when json_valid(extra) then extra end as info from messages where kind = 'call') m
             join chats c on c.jid = m.chat_jid
             where m.deleted_at is null and m.{NOT_LOCKED} and (m.at < ?1 or (m.at = ?1 and m.rowid < ?2))
               and (?3 = 0 or missed)
             order by m.at desc, m.rowid desc limit ?4"
        ))?;
        let mut rows: Vec<(CallHistoryItem, i64)> = stmt
            .query_map(params![at, rowid, missed as i64, limit + 1], |r| {
                let chat_jid: String = r.get(0)?;
                let at: i64 = r.get(2)?;
                let info: Value = opt_str(r, 4)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
                let out = is_one(r, 3)? || info["outgoing"] == true;
                let is_group = chat_jid.ends_with("@g.us");
                let item = CallHistoryItem {
                    name: display_name(&chat_jid, opt_str(r, 5)?, opt_str(r, 6)?),
                    id: r.get(1)?,
                    at,
                    is_group,
                    direction: if out { "out" } else { "in" },
                    missed: r.get(8)?,
                    outcome: info["outcome"].as_str().map(str::to_string),
                    video: info["video"] == true,
                    seconds: info["seconds"].as_i64(),
                    chat_jid,
                };
                Ok((item, r.get(7)?))
            })?
            .collect::<Result<_, _>>()?;
        let next = if rows.len() as i64 > limit {
            rows.truncate(limit as usize);
            rows.last().map(|(i, rowid)| format!("{}:{rowid}", i.at))
        } else {
            None
        };
        Ok(CallHistoryPage { items: rows.into_iter().map(|(i, _)| i).collect(), next })
    }

    // ---- contatos, etiquetas, configurações

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached(
            "select jid, saved_name from contacts where saved_name is not null and saved_name <> '' and jid like '%@s.whatsapp.net'
             and jid not in (select jid from locked_jids)",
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

    fn pref(&self, key: &str) -> serde_json::Value {
        let prefs = self.get_setting("prefs").ok().flatten().and_then(|p| serde_json::from_str::<serde_json::Value>(&p).ok());
        prefs.map(|p| p[key].clone()).unwrap_or_default()
    }

    /// Preferência "Chamada de vídeo (experimental)": desligada por padrão.
    pub fn video_calls(&self) -> bool {
        self.pref("videoCalls") == true
    }

    /// Câmera escolhida em Configurações; `None` é a primeira do aparelho.
    pub fn call_camera(&self) -> Option<String> {
        self.pref("camera").as_str().map(String::from)
    }

    pub fn set_setting(&self, key: &str, value: Option<&str>) -> Result<()> {
        let conn = self.write();
        conn.no_chat_effect();
        match value {
            None => conn.prepare_cached("delete from settings where key = ?")?.execute([key])?,
            Some(v) => conn
                .prepare_cached("insert into settings (key, value) values (?, ?) on conflict(key) do update set value = excluded.value")?
                .execute([key, v])?,
        };
        Ok(())
    }
}

/// A Vigilância da operação saiu do app: apaga as tabelas e as configurações dela, inclusive os acessos
/// guardados (Dataverse, Infleet, TomTom). O uso antigo de IA com kind 'vigilancia' fica no histórico de gastos.
fn drop_vigilancia(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "drop table if exists vigilancia_alertas;
         drop table if exists vigilancia_geocache;
         delete from settings where key like 'vigilancia\\_%' escape '\\'
           or key in ('dv_environment_url', 'dv_tenant_id', 'dv_client_id', 'dv_client_secret', 'infleet_token', 'tomtom_key');",
    )?;
    Ok(())
}

fn migrate_usage_providers(conn: &Connection) -> Result<()> {
    let sql: Option<String> = conn
        .query_row("select sql from sqlite_master where type = 'table' and name = 'ai_usage'", [], |r| r.get(0))
        .optional()?;
    let Some(sql) = sql else { return Ok(()) };
    if sql.contains("'claude'") && sql.contains("'vigilancia'") && sql.contains("'traduzir'") {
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
      create index if not exists ai_usage_chat_totals on ai_usage(chat_jid, input_tokens, output_tokens, cost_usd);
      commit;",
        &SCHEMA[start..end]
    ))?;
    Ok(())
}

/// Índice de busca ao abrir: monta na primeira vez e refaz se a última linha não bater com a última mensagem
/// (linha sobrando além dela faria a próxima mensagem falhar ao gravar). Contar as linhas ou conferir uma a uma
/// lê megabytes do disco e segura a abertura: fica para depois, em `Store::check_search`.
fn setup_search(conn: &Connection) -> Result<()> {
    conn.execute_batch(SEARCH_SCHEMA)?;
    // `messages_fts_docsize` é a tabela do FTS5 com uma linha por texto indexado.
    let same: bool = conn.query_row(
        "select (select max(rowid) from messages) is (select max(id) from messages_fts_docsize)",
        [],
        |r| r.get(0),
    )?;
    if same { Ok(()) } else { rebuild_search(conn) }
}

/// Cada mensagem está no índice na linha certa, sem linha sobrando? A que sobra no meio faria falhar a gravação
/// de uma mensagem nova quando o número da linha voltasse a ser usado.
fn search_matches(conn: &Connection) -> Result<bool> {
    let (messages, rows, indexed): (i64, i64, i64) = conn.query_row(
        "select (select count(*) from messages) as messages,
                (select count(*) from messages_fts_docsize) as rows_indexed,
                (select count(*) from messages_fts f join messages m on m.rowid = f.rowid and m.id = f.id and m.chat_jid = f.chat_jid) as indexed",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(messages == indexed && messages == rows)
}

/// Falhou no meio (disco cheio): a transação é desfeita ao soltar `tx`. Com `begin` solto ela ficaria aberta na
/// conexão de escrita do app, e o que viesse depois se perderia ao fechar.
fn rebuild_search(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "delete from messages_fts;
      insert into messages_fts (rowid, text, chat_jid, id) select rowid, text, chat_jid, id from messages;",
    )?;
    tx.commit()?;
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

/// Cursor `at:rowid` do histórico: ligações no mesmo milissegundo não se perdem entre páginas.
pub fn call_cursor(s: &str) -> Option<(i64, i64)> {
    let (at, rowid) = s.split_once(':')?;
    Some((at.parse().ok()?, rowid.parse().ok()?))
}

/// Nome mostrado na tela: o salvo, o do próprio contato ou o número.
fn display_name(jid: &str, saved: Option<String>, push: Option<String>) -> String {
    non_empty(saved).or_else(|| non_empty(push)).unwrap_or_else(|| match phone_of(jid) {
        Some(p) => format!("+{p}"),
        None if jid.ends_with("@g.us") => "Grupo sem nome".into(),
        None => "Contato sem número".into(),
    })
}

/// Lê pela posição (ordem de `CHAT_SELECT`): buscar a coluna pelo nome custava ~2 ms na lista.
pub fn to_chat(r: &Row) -> rusqlite::Result<Chat> {
    let jid: String = r.get(0)?;
    let phone = phone_of(&jid);
    let is_group = jid.ends_with("@g.us");
    let saved_name = opt_str(r, 1)?;
    let push_name = opt_str(r, 2)?;
    let name = display_name(&jid, saved_name.clone(), push_name);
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
    let auto_translate = opt_str(r, 33)?.filter(|s| s == "on" || s == "off");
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
        auto_translate,
        translate_lang: non_empty(opt_str(r, 34)?),
        marked_unread: is_one(r, 24)?,
        ephemeral,
        pins: parse_pins(opt_str(r, 27)?.as_deref()),
        pending_draft: parse_pending_draft(opt_str(r, 32)?.as_deref()),
        locked: is_one(r, 35)?,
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

#[cfg(test)]
mod cache_tests {
    use super::*;
    use crate::inputs::{ChatPatch, IncomingMessage, LabelInput, NamesIn};

    fn open(tag: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("inbox-cache-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Store::open(dir.join("t.db").to_str().unwrap()).unwrap(), dir)
    }

    fn msg(jid: &str, id: &str, at: i64) -> IncomingMessage {
        IncomingMessage { chat_jid: jid.into(), id: id.into(), at, text: format!("oi {id}"), kind: "text".into(), raw_jid: jid.into(), ..Default::default() }
    }

    fn full(s: &Store, limit: i64) -> Vec<u8> {
        serde_json::to_vec(&s.list_chats(limit).unwrap()).unwrap()
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    /// Diferença na última linha é refeita já ao abrir; linha que falta no meio ou trocada, só na conferência
    /// completa que o servidor roda depois.
    #[test]
    fn indice_de_busca_volta_a_bater_com_as_mensagens() {
        let (s, dir) = open("indice");
        let path = s.path().to_string();
        for i in 0..5 {
            s.add_message(&msg("a@s.whatsapp.net", &i.to_string(), 1000 + i), true).unwrap();
        }
        assert!(!s.check_search().unwrap(), "índice íntegro não é refeito");
        s.write().execute("delete from messages_fts where id = '2'", []).unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        assert!(!search_matches(&s.read()).unwrap(), "a abertura só olha a última linha");
        assert!(s.check_search().unwrap(), "linha que faltava volta na conferência");
        s.write().execute("update messages_fts set id = 'trocada' where id = '3'", []).unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        assert!(!search_matches(&s.read()).unwrap(), "a abertura não vê a linha trocada");
        assert!(s.check_search().unwrap());
        assert!(search_matches(&s.read()).unwrap());
        s.write().execute_batch("delete from messages_fts where id = '4'; insert into messages_fts (rowid, text, chat_jid, id) values (6, 'sobra', 'a@s.whatsapp.net', 'sobra');").unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        assert!(search_matches(&s.read()).unwrap(), "linha sobrando no fim é vista ao abrir, com a contagem certa");
        s.add_message(&msg("a@s.whatsapp.net", "5", 1005), true).unwrap();

        // Linha sobrando no meio: a mensagem saiu e a linha dela no índice ficou.
        s.write().execute_batch("delete from messages where id = '1'; insert into messages_fts (rowid, text, chat_jid, id) values (2, 'sobra', 'a@s.whatsapp.net', '1');").unwrap();
        assert!(s.check_search().unwrap(), "linha sobrando no meio sai na conferência");
        assert!(search_matches(&s.read()).unwrap());
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Empates em `last_at`: o SQLite devolve pelo rowid crescente (índice `chats_last_at`), que é a chave do incremental.
    #[test]
    fn empate_de_last_at_segue_o_rowid() {
        let (s, dir) = open("empate");
        // Inserção fora da ordem alfabética dos jids, todos com o mesmo last_at.
        for j in ["c@s.whatsapp.net", "a@s.whatsapp.net", "d@s.whatsapp.net", "b@s.whatsapp.net"] {
            s.add_message(&msg(j, "1", 1000), true).unwrap();
        }
        // Atualiza a primeira inserida para o mesmo valor depois de outra mudança: o rowid não muda.
        s.add_message(&msg("c@s.whatsapp.net", "2", 1000), true).unwrap();
        let order: Vec<String> = s.list_chats(100).unwrap().into_iter().map(|c| c.jid).collect();
        let conn = s.read();
        let mut by_rowid: Vec<(i64, String)> =
            order.iter().map(|j| (conn.query_row("select rowid from chats where jid = ?", [j], |r| r.get(0)).unwrap(), j.clone())).collect();
        drop(conn);
        let seen: Vec<i64> = by_rowid.iter().map(|x| x.0).collect();
        by_rowid.sort();
        assert_eq!(seen, by_rowid.iter().map(|x| x.0).collect::<Vec<_>>(), "empates fora da ordem do rowid: {order:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn incremental_igual_a_refazer_tudo() {
        for limit in [5000i64, 6] {
            let (s, dir) = open(&format!("inc{limit}"));
            let mut rng = Lcg(42 + limit as u64);
            let jids: Vec<String> = (0..14).map(|i| format!("55119{i:08}@s.whatsapp.net")).collect();
            let mut n = 0;
            for step in 0..400 {
                let jid = &jids[rng.next(jids.len() as u64) as usize];
                match rng.next(12) {
                    0..=2 => {
                        n += 1;
                        // Poucos valores de `at`: muitos empates.
                        s.add_message(&msg(jid, &format!("m{n}"), 1000 + rng.next(5) as i64 * 10), true).unwrap();
                    }
                    3 => {
                        let _ = s.delete_chat(jid).unwrap();
                    }
                    4 => {
                        s.set_note(jid, if rng.next(2) == 0 { Some("nota") } else { None }).unwrap();
                    }
                    5 => {
                        let _ = s.add_reminder(jid, 9_999_999_999_999, "ligar", None);
                    }
                    6 => {
                        s.update_chat(jid, &ChatPatch { status: Some(["aberta", "aguardando", "resolvida"][rng.next(3) as usize].into()), ..Default::default() }, None).unwrap();
                    }
                    7 => {
                        let _ = s.set_pin(jid, &format!("m{}", rng.next(n.max(1) as u64) + 1), Some(now_ms() + 3_600_000), None);
                    }
                    8 => {
                        s.set_names(jid, &NamesIn { saved: Some(format!("Nome {}", rng.next(4))), push: None }).unwrap();
                    }
                    9 => {
                        s.save_labels(&[LabelInput { name: format!("Etiqueta {}", rng.next(3)), description: "x".into(), wa_id: None }]).unwrap();
                    }
                    10 => s.set_locked(jid, rng.next(2) == 0).unwrap(),
                    _ => {
                        s.set_setting("k", Some("v")).unwrap();
                    }
                }
                // Lê às vezes: várias escritas entre duas leituras também têm de bater.
                if rng.next(3) != 0 {
                    assert_eq!(&*s.list_chats_json(limit).unwrap(), &full(&s, limit)[..], "passo {step} (limite {limit})");
                }
            }
            assert_eq!(&*s.list_chats_json(limit).unwrap(), &full(&s, limit)[..]);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn fixada_que_expira_sai_da_lista() {
        let (s, dir) = open("pin");
        s.add_message(&msg("5511900000001@s.whatsapp.net", "m1", 1000), true).unwrap();
        s.set_pin("5511900000001@s.whatsapp.net", "m1", Some(now_ms() + 1500), None).unwrap();
        assert_eq!(&*s.list_chats_json(5000).unwrap(), &full(&s, 5000)[..]);
        std::thread::sleep(std::time::Duration::from_millis(2300));
        let json = s.list_chats_json(5000).unwrap();
        assert_eq!(&*json, &full(&s, 5000)[..]);
        assert!(!String::from_utf8_lossy(&json).contains("\"pins\":[{"), "fixada vencida continua na lista");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cache_por_conversa_so_cai_na_tocada() {
        let (s, dir) = open("porconv");
        let (a, b) = ("5511900000001@s.whatsapp.net", "5511900000002@s.whatsapp.net");
        s.add_message(&msg(a, "1", 1000), true).unwrap();
        s.add_message(&msg(b, "1", 1000), true).unwrap();
        let calls = std::cell::Cell::new(0);
        let read = |jid: &str| {
            s.cached_chat_json(jid, format!("{jid}\u{1}k"), |s| {
                calls.set(calls.get() + 1);
                s.list_messages(jid, None, 80)
            })
            .unwrap()
        };
        read(a);
        read(b);
        read(a);
        read(b);
        assert_eq!(calls.get(), 2);
        s.add_message(&msg(a, "2", 1001), true).unwrap();
        read(b);
        assert_eq!(calls.get(), 2, "escrita em A não pode derrubar o cache de B");
        let novo = read(a);
        assert_eq!(calls.get(), 3);
        assert!(String::from_utf8_lossy(&novo).contains("oi 2"));
        // Escrita sem marcação que mexe em linhas vale para todas.
        s.write().execute("update messages set text = 'x' where chat_jid = ?", [b]).unwrap();
        read(b);
        assert_eq!(calls.get(), 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn historico_de_ligacoes_ordena_filtra_e_pagina() {
        let dir = std::env::temp_dir().join(format!("inbox-ligacoes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = Store::open(dir.join("t.db").to_str().unwrap()).unwrap();
        assert_eq!(s.list_calls(false, None, 10).unwrap(), CallHistoryPage { items: vec![], next: None });

        let (ana, grupo) = ("5521900000001@s.whatsapp.net", "120363000000000001@g.us");
        let call = |jid: &str, id: &str, at: i64, from_me: bool, extra: Option<&str>, text: &str| {
            let mut m = msg(jid, id, at);
            m.kind = "call".into();
            m.from_me = from_me;
            m.text = text.into();
            m.extra = extra.map(String::from);
            s.add_message(&m, true).unwrap();
        };
        let extra = |outcome: &str, seconds: &str| format!(r#"{{"type":"call","video":false,"outcome":"{outcome}","seconds":{seconds},"group":false,"outgoing":false}}"#);
        call(ana, "feita", 1000, true, Some(&extra("connected", "65")), "Chamada de voz · 1 min");
        call(ana, "perdida", 3000, false, Some(&extra("missed", "null")), "Chamada de voz perdida");
        call(grupo, "antiga", 2000, false, None, "Chamada de voz em grupo perdida");
        call(ana, "recebida", 3000, false, Some(&extra("connected", "9")), "Chamada de voz · 9 s");
        call(ana, "nao-atendida", 4000, true, Some(&extra("missed", "null")), "Chamada de voz não atendida");
        s.add_message(&msg(ana, "texto", 5000), true).unwrap();

        let ids = |p: &CallHistoryPage| p.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        let all = s.list_calls(false, None, 10).unwrap();
        assert_eq!(ids(&all), ["nao-atendida", "recebida", "perdida", "antiga", "feita"]);
        assert_eq!(all.next, None);
        assert_eq!((all.items[0].direction, all.items[0].missed), ("out", false), "feita sem resposta não é perdida");
        assert_eq!((all.items[4].direction, all.items[4].seconds), ("out", Some(65)));
        assert_eq!((all.items[3].is_group, all.items[3].seconds, all.items[3].outcome.clone()), (true, None, None));
        assert_eq!(all.items[1].name, "+5521900000001");
        assert_eq!(ids(&s.list_calls(true, None, 10).unwrap()), ["perdida", "antiga"]);

        // Páginas de 2 atravessam o empate em 3000 sem repetir nem pular.
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let p = s.list_calls(false, cursor.as_deref().and_then(call_cursor), 2).unwrap();
            seen.extend(ids(&p));
            cursor = p.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(seen, ids(&all));
        let p = s.list_calls(true, None, 1).unwrap();
        assert_eq!(ids(&s.list_calls(true, p.next.as_deref().and_then(call_cursor), 1).unwrap()), ["antiga"]);

        s.set_locked(ana, true).unwrap();
        assert_eq!(ids(&s.list_calls(false, None, 10).unwrap()), ["antiga"], "ligação de trancada fica fora");
        s.set_locked(ana, false).unwrap();
        assert_eq!(ids(&s.list_calls(false, None, 10).unwrap()), ids(&all));
    }

    /// Todas as consultas que atravessam conversas, com uma trancada e outra não.
    #[test]
    fn trancada_fica_fora_de_todas_as_consultas() {
        let (s, dir) = open("trancada");
        let (hidden, shown) = ("5511900000001@s.whatsapp.net", "5511900000002@s.whatsapp.net");
        s.save_labels(&[LabelInput { name: "Reserva".into(), description: "x".into(), wa_id: None }]).unwrap();
        for (i, jid) in [hidden, shown].into_iter().enumerate() {
            s.add_message(&msg(jid, "m1", 1000), true).unwrap();
            let sticker = IncomingMessage { kind: "sticker".into(), media: Some(serde_json::json!({ "size": 10 + i, "mimetype": "image/webp" }).to_string()), ..msg(jid, "fig", 1001) };
            s.add_message(&sticker, true).unwrap();
            s.set_starred(jid, "m1", true).unwrap();
            s.set_names(jid, &NamesIn { saved: Some(format!("Nome {i}")), push: None }).unwrap();
            s.record_label_example(jid, "Reserva", None).unwrap();
            s.write().execute("insert into ai_usage (at, provider, kind, chat_jid, model) values (?, 'jev', 'classificar', ?, 'x')", params![now_ms(), jid]).unwrap();
        }
        let seen = || {
            let list: Vec<String> = s.list_chats(100).unwrap().into_iter().map(|c| c.jid).collect();
            let json: Vec<Value> = serde_json::from_slice(&s.list_chats_json(100).unwrap()).unwrap();
            assert_eq!(json.iter().map(|c| c["jid"].as_str().unwrap()).collect::<Vec<_>>(), list);
            [
                list.len(),
                s.unread_total().unwrap() as usize,
                s.search("oi", 10).unwrap().len(),
                s.list_starred(10).unwrap().len(),
                s.list_stickers(10).unwrap().len(),
                s.list_contacts().unwrap().len(),
                s.label_examples("outra", 10).unwrap().len(),
                s.ai_usage_summary(None, 5.0, None).unwrap().top_chats.len(),
            ]
        };
        assert_eq!(seen(), [2, 4, 4, 2, 2, 2, 2, 2]);
        s.set_locked(hidden, true).unwrap();
        assert_eq!(seen(), [1, 2, 2, 1, 1, 1, 1, 1]);
        assert!(!String::from_utf8_lossy(&s.list_chats_json(100).unwrap()).contains(hidden));
        assert!(s.is_locked(hidden).unwrap() && !s.is_locked(shown).unwrap());
        assert_eq!(s.list_locked_chats().unwrap().iter().map(|c| c.jid.as_str()).collect::<Vec<_>>(), [hidden]);
        // Mensagem nova, fixar e arquivar não destrancam.
        s.add_message(&msg(hidden, "m2", 2000), true).unwrap();
        s.update_chat(hidden, &ChatPatch { pinned: Some(true), archived: Some(true), ..Default::default() }, None).unwrap();
        assert_eq!(seen(), [1, 2, 2, 1, 1, 1, 1, 1]);
        s.update_chat(hidden, &ChatPatch { archived: Some(false), ..Default::default() }, None).unwrap();
        s.set_locked(hidden, false).unwrap();
        assert_eq!(seen(), [2, 5, 5, 2, 2, 2, 2, 2]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn juntar_o_lid_com_o_numero_nao_destranca() {
        let (lid, pn) = ("77@lid", "5511900000001@s.whatsapp.net");
        for locked in [lid, pn] {
            let (s, dir) = open("lidtrancado");
            s.add_message(&msg(lid, "a", 1000), true).unwrap();
            s.add_message(&msg(pn, "b", 1001), true).unwrap();
            s.set_locked(locked, true).unwrap();
            assert!(s.map_lid(lid, pn).unwrap().unwrap().locked);
            assert!(s.is_locked(pn).unwrap() && s.is_locked(lid).unwrap());
            s.set_locked(pn, false).unwrap();
            assert!(!s.any_locked().unwrap(), "destrancar não pode deixar marca no LID");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn lid_que_passa_a_outro_numero_leva_a_tranca() {
        let (lid, old, new) = ("77@lid", "5511900000001@s.whatsapp.net", "5511900000002@s.whatsapp.net");
        for locked in [true, false] {
            let (s, dir) = open("trocanumero");
            s.map_lid(lid, old).unwrap();
            s.add_message(&msg(old, "a", 1000), true).unwrap();
            // O número novo já tinha conversa: ela some da lista, e quem chama precisa saber.
            s.add_message(&msg(new, "b", 1001), true).unwrap();
            s.set_locked(old, locked).unwrap();
            assert_eq!(s.map_lid(lid, new).unwrap().is_some(), locked);
            for jid in [lid, old, new] {
                assert_eq!(s.is_locked(jid).unwrap(), locked, "{jid}");
            }
            assert_eq!(s.list_chats(100).unwrap().len(), if locked { 0 } else { 2 });
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn apagar_ou_zerar_nao_destranca() {
        let (lid, pn) = ("77@lid", "5511900000001@s.whatsapp.net");
        let (s, dir) = open("apagada");
        s.save_labels(&[LabelInput { name: "Reserva".into(), description: "x".into(), wa_id: None }]).unwrap();
        s.map_lid(lid, pn).unwrap();
        s.add_message(&msg(pn, "a", 1000), true).unwrap();
        s.record_label_example(pn, "Reserva", None).unwrap();
        s.write().execute("insert into ai_usage (at, provider, kind, chat_jid, model, cost_usd) values (?, 'jev', 'classificar', ?, 'x', 9)", params![now_ms(), pn]).unwrap();
        s.set_locked(pn, true).unwrap();
        let hidden = || {
            assert!(s.is_locked(pn).unwrap() && s.is_locked(lid).unwrap() && s.any_locked().unwrap());
            assert!(s.list_chats(100).unwrap().is_empty() && s.search("oi", 10).unwrap().is_empty());
        };
        s.delete_chat(pn).unwrap();
        hidden();
        // O que sobra sem a conversa também fica fora; o gasto continua na soma.
        assert!(s.label_examples("outra", 10).unwrap().is_empty());
        let usage = s.ai_usage_summary(None, 5.0, None).unwrap();
        assert!(usage.top_chats.is_empty() && usage.totals.cost_usd == 9.0);
        s.add_message(&msg(pn, "b", 2000), true).unwrap();
        hidden();
        assert_eq!(s.list_locked_chats().unwrap().len(), 1);
        s.clear_conversations().unwrap();
        s.add_message(&msg(pn, "c", 3000), true).unwrap();
        hidden();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exemplo_e_gasto_do_lid_seguem_a_conversa_trancada() {
        let (lid, pn) = ("77@lid", "5511900000001@s.whatsapp.net");
        // Só no LID, nos dois, e com a conversa do LID já apagada.
        for (both, deleted) in [(false, false), (true, false), (true, true)] {
            let (s, dir) = open("lidexemplo");
            s.save_labels(&[LabelInput { name: "Reserva".into(), description: "x".into(), wa_id: None }]).unwrap();
            s.add_message(&msg(lid, "a", 1000), true).unwrap();
            if both {
                s.add_message(&msg(pn, "b", 1001), true).unwrap();
            }
            s.record_label_example(lid, "Reserva", None).unwrap();
            s.write().execute("insert into ai_usage (at, provider, kind, chat_jid, model) values (?, 'jev', 'classificar', ?, 'x')", params![now_ms(), lid]).unwrap();
            assert_eq!(s.label_examples("outra", 10).unwrap().len(), 1);
            s.set_locked(lid, true).unwrap();
            if deleted {
                s.delete_chat(lid).unwrap();
            }
            assert!(s.map_lid(lid, pn).unwrap().unwrap().locked);
            assert!(s.label_examples("outra", 10).unwrap().is_empty() && s.ai_usage_summary(None, 5.0, None).unwrap().top_chats.is_empty());
            for t in ["label_examples", "ai_usage"] {
                let at: String = s.read().query_row(&format!("select chat_jid from {t}"), [], |r| r.get(0)).unwrap();
                assert_eq!(at, pn, "{t}");
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn copia_sem_trancadas_nao_leva_nome_nem_numero() {
        let (lid, pn) = ("987654321@lid", "5511900000001@s.whatsapp.net");
        let (s, dir) = open("copia");
        s.map_lid(lid, pn).unwrap();
        for jid in [pn, lid] {
            s.set_names(jid, &NamesIn { saved: Some("Fulana Secreta".into()), push: Some("Fulana Secreta".into()) }).unwrap();
            s.set_photo(jid, Some("5511900000001.jpg"), None).unwrap();
            s.set_setting(&format!("poll_lid:{jid}"), Some("1")).unwrap();
        }
        s.add_message(&msg(pn, "a", 1000), true).unwrap();
        s.add_message(&msg("5511900000002@s.whatsapp.net", "b", 1000), true).unwrap();
        s.set_locked(pn, true).unwrap();
        let copy = dir.join("copia.db");
        s.read().execute("vacuum into ?1", [copy.to_str().unwrap()]).unwrap();
        Store::drop_locked_from(&copy).unwrap();
        let bytes = std::fs::read(&copy).unwrap();
        for text in ["Fulana Secreta", "5511900000001", "987654321"] {
            assert!(!bytes.windows(text.len()).any(|w| w == text.as_bytes()), "{text}");
        }
        assert!(bytes.windows(13).any(|w| w == b"5511900000002"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
