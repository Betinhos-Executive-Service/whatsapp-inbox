//! Escritas de conversas e mensagens do `Store` (porte de `server/db.ts`): mesmo SQL, mesmas linhas e mesmos retornos.
//!
//! Toda escrita roda na conexão de escrita e marca as conversas que tocou (`WriteGuard::touch`).
//! A lógica fica em funções `*_on(&Connection)` para as transações se comporem sem pegar a trava duas vezes.

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value as Sql, types::ValueRef};
use serde_json::Value;

use crate::inputs::*;
use crate::js::{js_string, js_trim};
use crate::schema::{MESSAGE_COLUMNS, NOT_LOCKED};
use crate::store::*;
use crate::types::*;

/// Transação que compõe: o que roda dentro grava junto ou não grava (como `Store.tx` do Node).
pub(crate) fn in_tx<T>(conn: &Connection, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let tx = conn.unchecked_transaction()?;
    let out = f(&tx)?;
    tx.commit()?;
    Ok(out)
}

/// Texto da coluna só quando ela é TEXT (o `typeof x === "string"` do TS).
pub(crate) fn text_only(r: &Row, i: usize) -> rusqlite::Result<Option<String>> {
    Ok(match r.get_ref(i)? {
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        _ => None,
    })
}

fn req_chat(conn: &Connection, jid: &str) -> Result<Chat> {
    get_chat_on(conn, jid)?.ok_or_else(|| anyhow!("conversa {jid} não existe"))
}

fn req_message(conn: &Connection, chat_jid: &str, id: &str) -> Result<Message> {
    get_message_on(conn, chat_jid, id)?.ok_or_else(|| anyhow!("mensagem {id} não existe"))
}

pub(crate) fn ensure_chat_on(conn: &Connection, jid: &str, status: &str, unread: i64) -> Result<()> {
    conn.prepare_cached(
        "insert or ignore into chats (jid, status, unread, saved_name, push_name) values (?, ?, ?,
           (select saved_name from contacts where jid = ?), (select push_name from contacts where jid = ?))",
    )?
    .execute(params![jid, status, unread, jid, jid])?;
    Ok(())
}

pub(crate) fn clear_marked_unread_on(conn: &Connection, jid: &str) -> Result<bool> {
    Ok(conn.prepare_cached("update chats set marked_unread = 0 where jid = ? and marked_unread = 1")?.execute([jid])? > 0)
}

pub(crate) fn mark_read_on(conn: &Connection, jid: &str) -> Result<Vec<ReadKey>> {
    let unread: i64 = conn
        .prepare_cached("select unread from chats where jid = ?")?
        .query_row([jid], |r| opt_i64(r, 0))
        .optional()?
        .flatten()
        .unwrap_or(0);
    if unread == 0 {
        return Ok(vec![]);
    }
    let key = |r: &Row| -> rusqlite::Result<ReadKey> {
        Ok(ReadKey { id: opt_str(r, 0)?.unwrap_or_default(), raw_jid: opt_str(r, 1)?.unwrap_or_default(), participant: opt_str(r, 2)? })
    };
    // Aviso de mensagem que não decifrou não leva recibo: o remetente veria "lida" sem você ter visto o conteúdo.
    let mut keys: Vec<ReadKey> = conn
        .prepare_cached("select id, raw_jid, participant from messages where chat_jid = ? and unread = 1 and not (kind = 'system' and text = ?)")?
        .query_map(params![jid, WAITING_TEXT], key)?
        .collect::<Result<_, _>>()?;
    // Bancos antigos não marcavam a mensagem: vale a aproximação das N mais recentes.
    if keys.is_empty() {
        keys = conn
            .prepare_cached("select id, raw_jid, participant from messages where chat_jid = ? and from_me = 0 order by at desc, rowid desc limit ?")?
            .query_map(params![jid, unread], key)?
            .collect::<Result<_, _>>()?;
    }
    conn.prepare_cached("update messages set unread = 0 where chat_jid = ? and unread = 1")?.execute([jid])?;
    conn.prepare_cached("update chats set unread = 0 where jid = ?")?.execute([jid])?;
    Ok(keys)
}

/// Prévia da conversa a partir da mensagem mais recente que sobrou.
pub(crate) fn refresh_last_on(conn: &Connection, jid: &str) -> Result<()> {
    let last: Option<(i64, String, i64)> = conn
        .prepare_cached("select at, case when deleted_at is null then text else ? end as text, from_me from messages where chat_jid = ? order by at desc, rowid desc limit 1")?
        .query_row(params![DELETED_TEXT, jid], |r| Ok((opt_i64(r, 0)?.unwrap_or(0), opt_str(r, 1)?.unwrap_or_default(), opt_i64(r, 2)?.unwrap_or(0))))
        .optional()?;
    match last {
        Some((at, text, from_me)) => {
            conn.prepare_cached("update chats set last_at = ?, last_text = ?, last_from_me = ? where jid = ?")?.execute(params![at, text, from_me, jid])?;
        }
        None => {
            conn.prepare_cached("update chats set last_text = null, last_from_me = 0 where jid = ?")?.execute([jid])?;
        }
    }
    Ok(())
}

/// A prévia acompanha a mudança quando a mensagem é a última da conversa.
pub(crate) fn refresh_preview_on(conn: &Connection, chat_jid: &str, id: &str, text: &str) -> Result<()> {
    conn.prepare_cached("update chats set last_text = ? where jid = ? and last_at = (select at from messages where chat_jid = ? and id = ? and deleted_at is null)")?
        .execute(params![text, chat_jid, chat_jid, id])?;
    Ok(())
}

pub(crate) fn message_key_on(conn: &Connection, jid: &str, id: &str) -> Result<Option<MessageKeyRef>> {
    // Apagada para todos: a citação leva o aviso, nunca o conteúdo guardado para "Ver mensagem".
    Ok(conn
        .prepare_cached("select id, raw_jid, from_me, participant, case when deleted_at is null then text else ? end as text, at from messages where chat_jid = ? and id = ?")?
        .query_row(params![DELETED_TEXT, jid, id], |r| {
            Ok(MessageKeyRef {
                chat_jid: jid.to_string(),
                id: opt_str(r, 0)?.unwrap_or_default(),
                raw_jid: opt_str(r, 1)?.unwrap_or_default(),
                from_me: is_one(r, 2)?,
                participant: opt_str(r, 3)?,
                text: opt_str(r, 4)?.unwrap_or_default(),
                at: opt_i64(r, 5)?.unwrap_or(0),
            })
        })
        .optional()?)
}

/// Onde termina o "Autor: " que os grupos levam na frente do texto (em bytes), ou None. O limite de 60 conta unidades UTF-16 como o JS.
fn author_end(text: &str, participant: Option<&str>, from_me: bool) -> Option<usize> {
    if !participant.is_some_and(|p| !p.is_empty()) || from_me {
        return None;
    }
    let i = text.find(": ")?;
    let units = text[..i].encode_utf16().count();
    (i > 0 && units <= 60).then_some(i)
}

pub(crate) fn set_ack_on(conn: &Connection, chat_jid: &str, id: &str, ack: i64) -> Result<Option<Message>> {
    let changed = conn
        .prepare_cached("update messages set ack = ? where chat_jid = ? and id = ? and from_me = 1 and coalesce(ack, 0) < ?")?
        .execute(params![ack, chat_jid, id, ack])?;
    if changed == 0 { Ok(None) } else { get_message_on(conn, chat_jid, id) }
}

pub(crate) fn insert_message_on(conn: &Connection, keep_archived: bool, m: &IncomingMessage, live: bool) -> Result<bool> {
    in_tx(conn, |c| {
        ensure_chat_on(c, &m.chat_jid, if live { "aberta" } else { "resolvida" }, 0)?;
        let silent = m.silent.unwrap_or(false);
        let inserted = c
            .prepare_cached(
                "insert or ignore into messages (chat_jid, id, raw_jid, participant, from_me, at, text, kind, media, quoted, ack, raw, unread, contacts, extra, forwarded)
                 values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                m.chat_jid,
                m.id,
                m.raw_jid,
                m.participant,
                m.from_me as i64,
                m.at,
                m.text,
                m.kind,
                m.media,
                m.quoted,
                if m.from_me { m.ack } else { None },
                m.raw,
                (live && !m.from_me && !silent) as i64,
                m.contacts,
                m.extra,
                m.forwarded.unwrap_or(0),
            ])?;
        if inserted == 0 {
            return Ok(false);
        }
        c.prepare_cached("update chats set last_at = ?, last_text = ?, last_from_me = ? where jid = ? and last_at <= ?")?
            .execute(params![m.at, m.text, m.from_me as i64, m.chat_jid, m.at])?;
        if silent {
            return Ok(true);
        }
        if live && !m.from_me {
            c.prepare_cached("update chats set unread = unread + 1, status = 'aberta', archived = archived * ?, snoozed_until = null where jid = ?")?
                .execute(params![keep_archived as i64, m.chat_jid])?;
        } else if live && m.from_me {
            c.prepare_cached("update chats set unread = 0, marked_unread = 0, status = case when status = 'aberta' then 'aguardando' else status end where jid = ?")?
                .execute([&m.chat_jid])?;
        }
        Ok(true)
    })
}

impl Store {
    // ---- chats

    /// Só o que a chegada de uma mensagem precisa saber da conversa, sem as subconsultas do `get_chat`.
    pub fn chat_head(&self, jid: &str) -> Result<Option<ChatHead>> {
        let conn = self.read();
        Ok(conn
            .prepare_cached("select last_at, status, archived from chats where jid = ?")?
            .query_row([jid], |r| Ok(ChatHead { last_at: opt_i64(r, 0)?.unwrap_or(0), status: opt_str(r, 1)?.unwrap_or_default(), archived: is_one(r, 2)? }))
            .optional()?)
    }

    /// Garante a conversa. Conversa criada pelo histórico nasce resolvida, salvo se tiver não lidas.
    pub fn ensure_chat(&self, jid: &str, init: &ChatInit) -> Result<()> {
        let w = self.write();
        w.touch(jid);
        ensure_chat_on(&w, jid, init.status.as_deref().unwrap_or("aberta"), init.unread.unwrap_or(0))
    }

    /// Guarda o nome do contato mesmo sem conversa. Devolve true se a conversa mudou.
    pub fn set_names(&self, jid: &str, names: &NamesIn) -> Result<bool> {
        let saved = names.saved.as_deref().filter(|s| !s.is_empty());
        let push = names.push.as_deref().filter(|s| !s.is_empty());
        if saved.is_none() && push.is_none() {
            return Ok(false);
        }
        let w = self.write();
        // Só grava quando algo muda: no histórico o mesmo nome chega repetido a cada mensagem.
        let contact = w
            .prepare_cached(
                "insert into contacts (jid, saved_name, push_name) values (?, ?, ?)
                 on conflict(jid) do update set saved_name = coalesce(excluded.saved_name, saved_name),
                                                push_name = coalesce(excluded.push_name, push_name)
                 where coalesce(excluded.saved_name, saved_name) is not saved_name
                    or coalesce(excluded.push_name, push_name) is not push_name",
            )?
            .execute(params![jid, saved, push])?;
        if contact == 0 {
            return Ok(false);
        }
        // O nome também aparece em reações e votos de outras conversas.
        w.touch_all();
        let mut changed = false;
        if let Some(s) = saved {
            changed = w.prepare_cached("update chats set saved_name = ? where jid = ? and saved_name is not ?")?.execute(params![s, jid, s])? > 0 || changed;
        }
        if let Some(p) = push {
            changed = w.prepare_cached("update chats set push_name = ? where jid = ? and push_name is not ?")?.execute(params![p, jid, p])? > 0 || changed;
        }
        Ok(changed)
    }

    pub fn update_chat(&self, jid: &str, patch: &ChatPatch, at: Option<i64>) -> Result<Option<Chat>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        w.touch(jid);
        if let Some(s) = patch.status.as_deref().filter(|s| !s.is_empty()) {
            w.prepare_cached("update chats set status = ? where jid = ?")?.execute(params![s, jid])?;
        }
        if let Some(p) = patch.pinned {
            w.prepare_cached("update chats set pinned_at = ? where jid = ?")?.execute(params![if p { Some(at) } else { None }, jid])?;
        }
        if let Some(a) = patch.archived {
            w.prepare_cached("update chats set archived = ? where jid = ?")?.execute(params![a as i64, jid])?;
        }
        if let Some(v) = patch.muted_until {
            w.prepare_cached("update chats set muted_until = ? where jid = ?")?.execute(params![v, jid])?;
        }
        if let Some(v) = patch.snoozed_until {
            w.prepare_cached("update chats set snoozed_until = ? where jid = ?")?.execute(params![v, jid])?;
        }
        if let Some(v) = &patch.auto_transcribe {
            w.prepare_cached("update chats set auto_transcribe = ? where jid = ?")?.execute(params![v, jid])?;
        }
        if let Some(v) = &patch.auto_translate {
            w.prepare_cached("update chats set auto_translate = ? where jid = ?")?.execute(params![v, jid])?;
        }
        if let Some(v) = &patch.translate_lang {
            w.prepare_cached("update chats set translate_lang = ? where jid = ?")?.execute(params![v, jid])?;
        }
        if let Some(m) = patch.marked_unread {
            w.prepare_cached("update chats set marked_unread = ? where jid = ?")?.execute(params![m as i64, jid])?;
        }
        if let Some(labels) = &patch.extra_labels {
            let mut seen = std::collections::HashSet::new();
            in_tx(&w, |c| {
                c.prepare_cached("delete from chat_labels where chat_jid = ?")?.execute([jid])?;
                let mut insert = c.prepare_cached("insert into chat_labels (chat_jid, label) select ?, name from labels where name = ?")?;
                for l in labels.iter().filter(|l| seen.insert(l.as_str())) {
                    insert.execute(params![jid, l])?;
                }
                Ok(())
            })?;
        }
        if let Some(Some(label)) = &patch.label {
            if !label.is_empty() {
                record_label_example_on(&w, jid, label, at)?;
            }
        }
        if let Some(label) = &patch.label {
            w.prepare_cached("update chats set label = ?, label_source = ? where jid = ?")?.execute(params![label, label.as_ref().map(|_| "manual"), jid])?;
        }
        get_chat_on(&w, jid)
    }

    /// Tira a marca de "não lida"; devolve true se ela existia (para avisar o celular).
    pub fn clear_marked_unread(&self, jid: &str) -> Result<bool> {
        let w = self.write();
        w.touch(jid);
        clear_marked_unread_on(&w, jid)
    }

    /// Abre (ou cria) a conversa para começar a falar: entra na lista mesmo sem mensagem.
    pub fn open_chat(&self, jid: &str, at: Option<i64>) -> Result<Chat> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        w.touch(jid);
        ensure_chat_on(&w, jid, "aberta", 0)?;
        w.prepare_cached("update chats set last_at = ? where jid = ? and last_at = 0")?.execute(params![at, jid])?;
        req_chat(&w, jid)
    }

    pub fn set_ephemeral(&self, jid: &str, seconds: Option<i64>) -> Result<Option<Chat>> {
        let seconds = seconds.filter(|s| *s != 0);
        let w = self.write();
        w.touch(jid);
        w.prepare_cached("update chats set ephemeral = ? where jid = ? and ephemeral is not ?")?.execute(params![seconds, jid, seconds])?;
        get_chat_on(&w, jid)
    }

    pub fn mark_read(&self, jid: &str) -> Result<Vec<ReadKey>> {
        let w = self.write();
        w.touch(jid);
        mark_read_on(&w, jid)
    }

    /// Lida em outro aparelho da conta: zera as não lidas até a mais nova das lidas e tira a marca de não lida.
    /// Sem ids conhecidos vale `until_at` (0 só tira a marca) e, sem ele, a conversa inteira. Devolve se mudou algo.
    pub fn mark_read_elsewhere(&self, jid: &str, ids: &[String], until_at: Option<i64>) -> Result<bool> {
        let w = self.write();
        let chat: Option<(i64, bool)> = w
            .prepare_cached("select unread, marked_unread from chats where jid = ?")?
            .query_row([jid], |r| Ok((opt_i64(r, 0)?.unwrap_or(0), is_one(r, 1)?)))
            .optional()?;
        let Some((unread, marked)) = chat else { return Ok(false) };
        if unread == 0 && !marked {
            return Ok(false);
        }
        let found: Option<i64> = if ids.is_empty() {
            None
        } else {
            let sql = format!("select max(at) as at from messages where chat_jid = ? and id in ({})", vec!["?"; ids.len()].join(","));
            w.prepare_cached(&sql)?.query_row(params_from_iter(std::iter::once(jid).chain(ids.iter().map(String::as_str))), |r| opt_i64(r, 0))?
        };
        let up_to = found.or(until_at);
        w.touch(jid);
        in_tx(&w, |c| {
            // Releitura de ação antiga sem nada até `up_to`: não muda nada e não pode avisar "lida" (apagaria notificações).
            let unmarked = clear_marked_unread_on(c, jid)?;
            let Some(up_to) = up_to else {
                mark_read_on(c, jid)?;
                return Ok(true);
            };
            let read = c.prepare_cached("update messages set unread = 0 where chat_jid = ? and unread = 1 and at <= ?")?.execute(params![jid, up_to])? > 0;
            if read {
                c.prepare_cached("update chats set unread = (select count(*) from messages where chat_jid = ? and unread = 1) where jid = ?")?.execute(params![jid, jid])?;
            }
            Ok(read || unmarked)
        })
    }

    pub fn save_classification(&self, jid: &str, r: &Classification, at: Option<i64>) -> Result<Option<Chat>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        w.touch(jid);
        w.prepare_cached(
            "update chats set ai_label = ?, ai_confidence = ?, ai_needs_reply = ?, ai_urgent = ?, ai_priority = ?, ai_reason = ?, ai_at = ?, ai_error = null,
               label = case when label_source = 'manual' then label else ? end,
               label_source = case when label_source = 'manual' then 'manual' else 'jev' end
             where jid = ?",
        )?
        .execute(params![r.label, r.confidence, r.needs_reply, r.urgent, r.priority, r.reason, at, r.label, jid])?;
        get_chat_on(&w, jid)
    }

    pub fn save_classification_error(&self, jid: &str, message: &str) -> Result<Option<Chat>> {
        let w = self.write();
        w.touch(jid);
        w.prepare_cached("update chats set ai_error = ? where jid = ?")?.execute(params![message, jid])?;
        get_chat_on(&w, jid)
    }

    // ---- mensagens

    /// Grava a mensagem e atualiza a conversa, sem ler nada de volta (caminho do lote do histórico).
    /// Devolve false se ela já existia. `live` = mensagem nova (não histórico): mexe em não lidas e no status.
    pub fn insert_message(&self, m: &IncomingMessage, live: bool) -> Result<bool> {
        let w = self.write();
        w.touch(&m.chat_jid);
        insert_message_on(&w, self.keep_archived(), m, live)
    }

    /// Troca o aviso de mensagem que não decifrou pelo conteúdo do reenvio (mesmo id), mantendo não lida e status.
    pub fn fill_waiting(&self, m: &IncomingMessage) -> Result<bool> {
        let w = self.write();
        let waiting: Option<i64> = w
            .prepare_cached("select at from messages where chat_jid = ? and id = ? and kind = 'system' and text = ?")?
            .query_row(params![m.chat_jid, m.id, WAITING_TEXT], |r| opt_i64(r, 0))
            .optional()?
            .map(|a| a.unwrap_or(0));
        let Some(waiting_at) = waiting else { return Ok(false) };
        w.touch(&m.chat_jid);
        in_tx(&w, |c| {
            c.prepare_cached(
                "update messages set raw_jid = ?, participant = ?, at = ?, text = ?, kind = ?, media = ?, quoted = ?, ack = ?, raw = ?, contacts = ?, extra = ?, forwarded = ?
                 where chat_jid = ? and id = ? and kind = 'system' and text = ?",
            )?
            .execute(params![
                m.raw_jid,
                m.participant,
                m.at,
                m.text,
                m.kind,
                m.media,
                m.quoted,
                if m.from_me { m.ack } else { None },
                m.raw,
                m.contacts,
                m.extra,
                m.forwarded.unwrap_or(0),
                m.chat_jid,
                m.id,
                WAITING_TEXT
            ])?;
            // Só troca a prévia se este aviso era a última mensagem (outro aviso mais novo continua na prévia).
            c.prepare_cached("update chats set last_text = ? where jid = ? and last_at = ? and last_text = ?")?.execute(params![m.text, m.chat_jid, waiting_at, WAITING_TEXT])?;
            Ok(true)
        })
    }

    /// Tira o aviso de mensagem que não decifrou quando o reenvio não vira mensagem própria (reação, edição, voto…).
    pub fn drop_waiting(&self, chat_jid: &str, id: &str) -> Result<bool> {
        let w = self.write();
        let waiting: Option<i64> = w
            .prepare_cached("select unread from messages where chat_jid = ? and id = ? and kind = 'system' and text = ?")?
            .query_row(params![chat_jid, id, WAITING_TEXT], |r| opt_i64(r, 0))
            .optional()?
            .map(|u| u.unwrap_or(0));
        let Some(unread) = waiting else { return Ok(false) };
        w.touch(chat_jid);
        in_tx(&w, |c| {
            c.prepare_cached("delete from messages where chat_jid = ? and id = ? and kind = 'system' and text = ?")?.execute(params![chat_jid, id, WAITING_TEXT])?;
            if unread == 1 {
                c.prepare_cached("update chats set unread = max(unread - 1, 0) where jid = ?")?.execute([chat_jid])?;
            }
            refresh_last_on(c, chat_jid)?;
            Ok(true)
        })
    }

    /// Grava a mensagem e devolve mensagem e conversa já atualizadas, ou None se já existia.
    pub fn add_message(&self, m: &IncomingMessage, live: bool) -> Result<Option<MessageAndChat>> {
        let w = self.write();
        w.touch(&m.chat_jid);
        if !insert_message_on(&w, self.keep_archived(), m, live)? {
            return Ok(None);
        }
        Ok(Some(MessageAndChat { message: req_message(&w, &m.chat_jid, &m.id)?, chat: req_chat(&w, &m.chat_jid)? }))
    }

    /// Voto numa enquete; lista vazia tira o voto. `voter` = "me" ou o JID do contato. Devolve a enquete atualizada.
    pub fn record_vote(&self, chat_jid: &str, poll_id: &str, voter: &str, options: &[String], at: Option<i64>) -> Result<Option<Message>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        w.touch(chat_jid);
        if options.is_empty() {
            w.prepare_cached("delete from poll_votes where chat_jid = ? and poll_id = ? and voter = ?")?.execute(params![chat_jid, poll_id, voter])?;
        } else {
            w.prepare_cached(
                "insert into poll_votes (chat_jid, poll_id, voter, options, at) values (?, ?, ?, ?, ?)
                 on conflict(chat_jid, poll_id, voter) do update set options = excluded.options, at = excluded.at where excluded.at >= poll_votes.at",
            )?
            .execute(params![chat_jid, poll_id, voter, serde_json::to_string(options)?, at])?;
        }
        get_message_on(&w, chat_jid, poll_id)
    }

    /// Enquete com o segredo dos votos e a chave, para decifrar e mandar votos.
    pub fn poll_ref(&self, chat_jid: &str, id: &str) -> Result<Option<PollRef>> {
        let conn = self.read();
        let key = message_key_on(&conn, chat_jid, id)?;
        let extra = conn.prepare_cached("select extra from messages where chat_jid = ? and id = ?")?.query_row(params![chat_jid, id], |r| text_only(r, 0)).optional()?.flatten();
        let (Some(key), Some(extra)) = (key, extra) else { return Ok(None) };
        let Ok(poll) = serde_json::from_str::<Value>(&extra) else { return Ok(None) };
        Ok((poll.get("type").and_then(Value::as_str) == Some("poll")).then_some(PollRef { key, poll }))
    }

    /// A última mensagem recebida na conversa veio pelo LID? (a conversa já está no endereço novo do WhatsApp)
    pub fn last_incoming_is_lid(&self, chat_jid: &str) -> Result<bool> {
        let conn = self.read();
        let r: Option<(Option<String>, Option<String>)> = conn
            .prepare_cached("select raw_jid, participant from messages where chat_jid = ? and from_me = 0 order by at desc, rowid desc limit 1")?
            .query_row([chat_jid], |r| Ok((opt_str(r, 0)?, opt_str(r, 1)?)))
            .optional()?;
        Ok(r.is_some_and(|(raw, participant)| participant.or(raw).unwrap_or_default().ends_with("@lid")))
    }

    /// Conversa da enquete pelo id: o voto pode chegar endereçado pelo LID, fora da conversa do número.
    pub fn poll_chat(&self, id: &str) -> Result<Option<String>> {
        let conn = self.read();
        Ok(conn.prepare_cached("select chat_jid from messages where id = ? and kind = 'poll' limit 1")?.query_row([id], |r| opt_str(r, 0)).optional()?.flatten())
    }

    /// Dado rico guardado (com segredos), para quem precisa dele no servidor.
    pub fn message_extra(&self, chat_jid: &str, id: &str) -> Result<Option<Value>> {
        let conn = self.read();
        let raw = conn.prepare_cached("select extra from messages where chat_jid = ? and id = ?")?.query_row(params![chat_jid, id], |r| text_only(r, 0)).optional()?.flatten();
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Favoritar (estrela). Devolve a mensagem atualizada, ou None se não mudou.
    pub fn set_starred(&self, chat_jid: &str, id: &str, starred: bool) -> Result<Option<Message>> {
        let w = self.write();
        w.touch(chat_jid);
        let changed = w
            .prepare_cached("update messages set starred = ? where chat_jid = ? and id = ? and starred <> ?")?
            .execute(params![starred as i64, chat_jid, id, starred as i64])?;
        if changed == 0 { Ok(None) } else { get_message_on(&w, chat_jid, id) }
    }

    /// Fixar (até `until`) ou desafixar uma mensagem. Devolve a conversa atualizada.
    pub fn set_pin(&self, chat_jid: &str, message_id: &str, until: Option<i64>, at: Option<i64>) -> Result<Option<Chat>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        if !w.prepare_cached("select 1 from chats where jid = ?")?.exists([chat_jid])? {
            return Ok(None);
        }
        w.touch(chat_jid);
        match until {
            None => {
                w.prepare_cached("delete from pins where chat_jid = ? and message_id = ?")?.execute(params![chat_jid, message_id])?;
            }
            Some(u) => {
                w.prepare_cached("insert into pins (chat_jid, message_id, until, at) values (?, ?, ?, ?) on conflict(chat_jid, message_id) do update set until = excluded.until, at = excluded.at")?
                    .execute(params![chat_jid, message_id, u, at])?;
            }
        }
        get_chat_on(&w, chat_jid)
    }

    /// Ligação: troca o texto e o estado. `missed` conta como não lida e reabre a conversa, como mensagem nova.
    pub fn update_call(&self, chat_jid: &str, id: &str, text: &str, extra: &str, missed: bool) -> Result<Option<MessageAndChat>> {
        let w = self.write();
        w.touch(chat_jid);
        let keep = self.keep_archived();
        in_tx(&w, |c| {
            let changed = c.prepare_cached("update messages set text = ?, extra = ?, unread = ? where chat_jid = ? and id = ?")?.execute(params![text, extra, missed as i64, chat_jid, id])?;
            if changed == 0 {
                return Ok(None);
            }
            refresh_preview_on(c, chat_jid, id, text)?;
            if missed {
                c.prepare_cached("update chats set unread = unread + 1, status = 'aberta', archived = archived * ?, snoozed_until = null where jid = ?")?.execute(params![keep as i64, chat_jid])?;
            }
            Ok(Some(MessageAndChat { message: req_message(c, chat_jid, id)?, chat: req_chat(c, chat_jid)? }))
        })
    }

    /// Já há registro desta ligação perto desse horário? (o celular manda o registro depois do aviso ao vivo)
    pub fn has_call_near(&self, chat_jid: &str, at: i64, window_ms: Option<i64>) -> Result<bool> {
        let conn = self.read();
        Ok(conn
            .prepare_cached("select 1 from messages where chat_jid = ? and kind = 'call' and abs(at - ?) < ? limit 1")?
            .exists(params![chat_jid, at, window_ms.unwrap_or(3 * 60_000)])?)
    }

    /// Figurinhas mais recentes, sem repetir a mesma (mesmo tamanho de arquivo), para reenviar.
    pub fn list_stickers(&self, limit: usize) -> Result<Vec<StickerRef>> {
        let conn = self.read();
        let rows: Vec<(String, String, Option<String>)> = conn
            .prepare_cached(&format!("select chat_jid, id, media from messages where kind = 'sticker' and media is not null and deleted_at is null and {NOT_LOCKED} order by at desc limit 500"))?
            .query_map([], |r| Ok((opt_str(r, 0)?.unwrap_or_default(), opt_str(r, 1)?.unwrap_or_default(), opt_str(r, 2)?)))?
            .collect::<Result<_, _>>()?;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for (chat_jid, id, media) in rows {
            let mut key = id.clone();
            match serde_json::from_str::<Value>(media.as_deref().unwrap_or("null")) {
                // `null.size` também lança no JS, mas dentro do try/catch: a figurinha é pulada.
                Err(_) | Ok(Value::Null) => continue,
                Ok(m) => {
                    if let Some(size) = m.get("size").filter(|s| truthy(s)) {
                        key = format!("size:{}", js_string(Some(size)));
                    }
                }
            }
            if !seen.insert(key) {
                continue;
            }
            out.push(StickerRef { chat_jid, id });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    pub fn lid_for_pn(&self, pn: &str) -> Result<Option<String>> {
        let conn = self.read();
        Ok(conn.prepare_cached("select lid from lid_map where pn = ? limit 1")?.query_row([pn], |r| opt_str(r, 0)).optional()?.flatten())
    }

    /// Chave da mensagem no WhatsApp: para citar (responder) ou apagar.
    pub fn message_key(&self, jid: &str, id: &str) -> Result<Option<MessageKeyRef>> {
        message_key_on(&self.read(), jid, id)
    }

    /// Última mensagem da conversa: o WhatsApp exige ao arquivar, para sincronizar com o celular.
    pub fn last_message_key(&self, jid: &str) -> Result<Option<MessageKeyRef>> {
        let conn = self.read();
        let id = conn.prepare_cached("select id from messages where chat_jid = ? order by at desc, rowid desc limit 1")?.query_row([jid], |r| opt_str(r, 0)).optional()?.flatten();
        match id {
            Some(id) => message_key_on(&conn, jid, &id),
            None => Ok(None),
        }
    }

    /// Mensagem mais antiga guardada (sem avisos do app): ponto de partida para pedir histórico ao celular.
    pub fn oldest_message_key(&self, jid: &str) -> Result<Option<MessageKeyRef>> {
        let conn = self.read();
        let id = conn.prepare_cached("select id from messages where chat_jid = ? and kind <> 'system' order by at asc, rowid asc limit 1")?.query_row([jid], |r| opt_str(r, 0)).optional()?.flatten();
        match id {
            Some(id) => message_key_on(&conn, jid, &id),
            None => Ok(None),
        }
    }

    /// Apagada para todos: o conteúdo fica guardado (para "Ver mensagem"), a tela mostra o aviso.
    pub fn mark_revoked(&self, jid: &str, id: &str, at: Option<i64>) -> Result<Option<Message>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        w.touch(jid);
        in_tx(&w, |c| {
            let changed = c.prepare_cached("update messages set deleted_at = ? where chat_jid = ? and id = ? and deleted_at is null")?.execute(params![at, jid, id])?;
            if changed == 0 {
                return Ok(None);
            }
            refresh_last_on(c, jid)?;
            get_message_on(c, jid, id)
        })
    }

    /// Apaga a conversa inteira deste computador (mensagens, lembretes, rascunhos etc. vão junto pelo cascade).
    pub fn delete_chat(&self, jid: &str) -> Result<bool> {
        let w = self.write();
        w.touch(jid);
        Ok(w.prepare_cached("delete from chats where jid = ?")?.execute([jid])? > 0)
    }

    /// Apagada para mim: sai deste computador.
    pub fn delete_message(&self, jid: &str, id: &str) -> Result<bool> {
        let w = self.write();
        w.touch(jid);
        in_tx(&w, |c| {
            let gone = c.prepare_cached("delete from messages where chat_jid = ? and id = ?")?.execute(params![jid, id])? > 0;
            if gone {
                c.prepare_cached("delete from reactions where chat_jid = ? and message_id = ?")?.execute(params![jid, id])?;
                c.prepare_cached("delete from poll_votes where chat_jid = ? and poll_id = ?")?.execute(params![jid, id])?;
                c.prepare_cached("delete from pins where chat_jid = ? and message_id = ?")?.execute(params![jid, id])?;
                c.prepare_cached("delete from receipts where chat_jid = ? and message_id = ?")?.execute(params![jid, id])?;
                refresh_last_on(c, jid)?;
            }
            Ok(gone)
        })
    }

    /// Mídias da conversa, mais recentes primeiro: "visual" (fotos e vídeos), "docs" ou "links" (texto com endereço).
    /// `filter.q` procura no nome do arquivo (docs) ou no texto/legenda; `filter.from` separa enviadas ("me") e recebidas ("them").
    pub fn list_media(&self, jid: &str, group: MediaGroup, before: Option<i64>, filter: &MediaFilter, limit: i64) -> Result<Vec<Message>> {
        let mut wh: Vec<String> = vec!["chat_jid = ?".into(), "deleted_at is null".into(), "at < ?".into()];
        let mut args: Vec<Sql> = vec![Sql::Text(jid.to_string()), Sql::Integer(before.unwrap_or(9_007_199_254_740_991))];
        if group == MediaGroup::Links {
            wh.push("media is null".into());
            wh.push("(text like '%http://%' or text like '%https://%' or text like '%www.%')".into());
        } else {
            wh.push("media is not null".into());
            wh.push("json_extract(media, '$.type') in (select value from json_each(?))".into());
            args.push(Sql::Text(if group == MediaGroup::Visual { r#"["image","video"]"# } else { r#"["document"]"# }.into()));
        }
        if let Some(q) = filter.q.as_deref().map(js_trim).filter(|q| !q.is_empty()) {
            let col = if group == MediaGroup::Docs { "coalesce(json_extract(media, '$.fileName'), '')" } else { "text" };
            wh.push(format!("{col} like ? escape '\\'"));
            let mut esc = String::from("%");
            for c in q.chars() {
                if matches!(c, '\\' | '%' | '_') {
                    esc.push('\\');
                }
                esc.push(c);
            }
            esc.push('%');
            args.push(Sql::Text(esc));
        }
        match filter.from.as_deref() {
            Some("me") => wh.push("from_me = 1".into()),
            Some(_) => wh.push("from_me = 0".into()),
            None => {}
        }
        args.push(Sql::Integer(limit));
        let conn = self.read();
        let rows = query_rows(&conn, &format!("select {MESSAGE_COLUMNS} from messages where {} order by at desc, rowid desc limit ?", wh.join(" and ")), params_from_iter(args))?;
        decorate(&conn, jid, rows)
    }

    /// Conversa inteira em ordem cronológica, já com o autor do grupo separado, para exportar.
    pub fn export_rows(&self, jid: &str) -> Result<Vec<ExportRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached("select id, at, from_me, participant, text, kind, media, deleted_at from messages where chat_jid = ? order by at asc, rowid asc")?;
        let rows = stmt.query_map([jid], |r| {
            let text = opt_str(r, 4)?.unwrap_or_else(|| "null".into());
            let participant = opt_str(r, 3)?;
            let from_me = is_one(r, 2)?;
            let end = author_end(&text, participant.as_deref(), from_me);
            let media = opt_str(r, 6)?.and_then(|raw| export_media(&raw));
            Ok(ExportRow {
                id: opt_str(r, 0)?.unwrap_or_default(),
                at: opt_i64(r, 1)?.unwrap_or(0),
                from_me,
                author: end.map(|i| text[..i].to_string()),
                text: end.map_or(text.clone(), |i| text[i + 2..].to_string()),
                kind: opt_str(r, 5)?.unwrap_or_else(|| "null".into()),
                media,
                deleted: !matches!(r.get_ref(7)?, ValueRef::Null),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Texto da mensagem como o WhatsApp mostra (sem o autor do grupo), para encaminhar.
    pub fn message_text(&self, chat_jid: &str, id: &str) -> Result<Option<String>> {
        let conn = self.read();
        Ok(strip_author_row(&conn, chat_jid, id)?.map(|(_, body)| body))
    }

    /// Mensagem enviada serializada, para o WhatsApp reenviar num pedido de retry.
    pub fn raw_message(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let conn = self.read();
        Ok(conn
            .prepare_cached("select raw from messages where id = ? and raw is not null limit 1")?
            .query_row([id], |r| Ok(match r.get_ref(0)? { ValueRef::Blob(b) => Some(b.to_vec()), _ => None }))
            .optional()?
            .flatten())
    }

    /// Horário que o WhatsApp deu a uma mensagem minha (a nova nasce com o relógio deste computador).
    pub fn set_sent_at(&self, chat_jid: &str, id: &str, at: i64) -> Result<bool> {
        let w = self.write();
        w.touch(chat_jid);
        in_tx(&w, |c| {
            let changed = c.prepare_cached("update messages set at = ? where chat_jid = ? and id = ? and from_me = 1 and at <> ?")?.execute(params![at, chat_jid, id, at])? > 0;
            if changed {
                refresh_last_on(c, chat_jid)?;
            }
            Ok(changed)
        })
    }

    /// Status de entrega só avança (o recibo de "lida" pode chegar antes do de "entregue").
    pub fn set_ack(&self, chat_jid: &str, id: &str, ack: i64) -> Result<Option<Message>> {
        let w = self.write();
        w.touch(chat_jid);
        set_ack_on(&w, chat_jid, id, ack)
    }

    /// Recibo de um participante (grupo) para uma mensagem minha; cada marco só avança.
    pub fn record_receipt(&self, chat_jid: &str, id: &str, participant: &str, r: &ReceiptIn) -> Result<Option<ReceiptResult>> {
        let w = self.write();
        w.touch(chat_jid);
        in_tx(&w, |c| {
            let from_me: Option<bool> = c.prepare_cached("select from_me from messages where chat_jid = ? and id = ?")?.query_row(params![chat_jid, id], |r| is_one(r, 0)).optional()?;
            if from_me != Some(true) {
                return Ok(None);
            }
            c.prepare_cached(
                "insert into receipts (chat_jid, message_id, participant, delivered_at, read_at, played_at) values (?, ?, ?, ?, ?, ?)
                 on conflict (chat_jid, message_id, participant) do update set
                   delivered_at = coalesce(delivered_at, excluded.delivered_at),
                   read_at = coalesce(read_at, excluded.read_at),
                   played_at = coalesce(played_at, excluded.played_at)",
            )?
            .execute(params![chat_jid, id, participant, r.delivered_at.or(r.read_at).or(r.played_at), r.read_at.or(r.played_at), r.played_at])?;
            let read_count: i64 = c
                .prepare_cached("select count(*) as n from receipts where chat_jid = ? and message_id = ? and read_at is not null")?
                .query_row(params![chat_jid, id], |r| r.get(0))?;
            let message = match set_ack_on(c, chat_jid, id, if r.played_at.is_some_and(|p| p != 0) { 5 } else { 3 })? {
                Some(m) => Some(m),
                None => get_message_on(c, chat_jid, id)?,
            };
            Ok(message.map(|message| ReceiptResult { message, read_count }))
        })
    }

    /// Quem recebeu, leu e ouviu uma mensagem minha, com nome resolvido (número quando não há contato).
    pub fn message_receipts(&self, chat_jid: &str, id: &str) -> Result<Vec<Receipt>> {
        let conn = self.read();
        let rows: Vec<(String, Option<i64>, Option<i64>, Option<i64>)> = conn
            .prepare_cached("select participant, delivered_at, read_at, played_at from receipts where chat_jid = ? and message_id = ? order by coalesce(read_at, 9e15), coalesce(delivered_at, 9e15)")?
            .query_map(params![chat_jid, id], |r| Ok((opt_str(r, 0)?.unwrap_or_default(), opt_i64(r, 1)?, opt_i64(r, 2)?, opt_i64(r, 3)?)))?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|(participant, delivered_at, read_at, played_at)| {
                let name = match contact_name_on(&conn, &participant)? {
                    Some(n) => n,
                    None => format!("+{}", participant.split('@').next().unwrap_or("")),
                };
                Ok(Receipt { participant, name, delivered_at, read_at, played_at })
            })
            .collect()
    }

    pub fn edit_message(&self, chat_jid: &str, id: &str, text: &str, at: Option<i64>) -> Result<Option<MessageAndChat>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        w.touch(chat_jid);
        in_tx(&w, |c| {
            let Some((old, body)) = strip_author_row(c, chat_jid, id)? else { return Ok(None) };
            // Em grupo, mantém o "Autor: " na frente, como na mensagem original.
            let next = if body == old { text.to_string() } else { format!("{}{text}", &old[..old.len() - body.len()]) };
            if next == old {
                return Ok(None);
            }
            c.prepare_cached("update messages set text = ?, edited_at = ? where chat_jid = ? and id = ?")?.execute(params![next, at, chat_jid, id])?;
            refresh_preview_on(c, chat_jid, id, &next)?;
            Ok(Some(MessageAndChat { message: req_message(c, chat_jid, id)?, chat: req_chat(c, chat_jid)? }))
        })
    }

    /// Resumo do áudio como prévia, se ele ainda for a última mensagem da conversa.
    pub fn set_audio_preview(&self, chat_jid: &str, id: &str, text: &str) -> Result<()> {
        let w = self.write();
        w.touch(chat_jid);
        refresh_preview_on(&w, chat_jid, id, text)
    }

    /// Sobe a prioridade da IA para "alta"; false quando a conversa ainda não foi classificada.
    pub fn raise_priority(&self, jid: &str, reason: &str) -> Result<bool> {
        let w = self.write();
        w.touch(jid);
        let n = w
            .prepare_cached("update chats set ai_priority = 'alta', ai_reason = ? where jid = ? and ai_label is not null and coalesce(ai_priority, '') <> 'alta'")?
            .execute(params![reason, jid])?;
        if n > 0 {
            return Ok(true);
        }
        Ok(w.prepare_cached("select 1 from chats where jid = ? and ai_label is not null")?.exists([jid])?)
    }

    /// Emoji vazio remove a reação. `sender` = "me" para as minhas.
    pub fn set_reaction(&self, chat_jid: &str, message_id: &str, sender: &str, emoji: &str, at: Option<i64>) -> Result<Option<Message>> {
        let at = at.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        if !w.prepare_cached("select 1 from chats where jid = ?")?.exists([chat_jid])? {
            return Ok(None);
        }
        w.touch(chat_jid);
        if !emoji.is_empty() {
            w.prepare_cached(
                "insert into reactions (chat_jid, message_id, sender, emoji, at) values (?, ?, ?, ?, ?)
                 on conflict(chat_jid, message_id, sender) do update set emoji = excluded.emoji, at = excluded.at",
            )?
            .execute(params![chat_jid, message_id, sender, emoji, at])?;
        } else {
            w.prepare_cached("delete from reactions where chat_jid = ? and message_id = ? and sender = ?")?.execute(params![chat_jid, message_id, sender])?;
        }
        get_message_on(&w, chat_jid, message_id)
    }

    // ---- aprendizado do Jev e nota

    /// Etiqueta escolhida à mão vira exemplo para o Jev; guarda os 60 mais recentes, um por conversa.
    pub fn record_label_example(&self, jid: &str, label: &str, at: Option<i64>) -> Result<()> {
        let w = self.write();
        w.touch(jid);
        record_label_example_on(&w, jid, label, at.unwrap_or_else(crate::js::now_ms))
    }

    /// Exemplos recentes de etiquetas que ainda existem, no máximo 2 por etiqueta.
    pub fn label_examples(&self, exclude_jid: &str, limit: usize) -> Result<Vec<LabelExample>> {
        let conn = self.read();
        let rows: Vec<(String, String)> = conn
            .prepare_cached(&format!("select label, snippet from label_examples where chat_jid <> ? and {NOT_LOCKED} and label in (select name from labels) order by created_at desc"))?
            .query_map([exclude_jid], |r| Ok((opt_str(r, 0)?.unwrap_or_default(), opt_str(r, 1)?.unwrap_or_default())))?
            .collect::<Result<_, _>>()?;
        let mut per_label: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut out = Vec::new();
        for (label, snippet) in rows {
            let n = per_label.entry(label.clone()).or_insert(0);
            if *n >= 2 {
                continue;
            }
            *n += 1;
            out.push(LabelExample { label, snippet });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    pub fn set_note(&self, jid: &str, note: Option<&str>) -> Result<Option<Chat>> {
        let w = self.write();
        w.touch(jid);
        let value = note.filter(|n| !js_trim(n).is_empty());
        w.prepare_cached("update chats set note = ? where jid = ?")?.execute(params![value, jid])?;
        get_chat_on(&w, jid)
    }
}

/// Texto atual e texto sem o "Autor: " da mensagem; None se ela não existe.
fn strip_author_row(conn: &Connection, chat_jid: &str, id: &str) -> Result<Option<(String, String)>> {
    let r: Option<(String, Option<String>, bool)> = conn
        .prepare_cached("select text, participant, from_me from messages where chat_jid = ? and id = ?")?
        .query_row(params![chat_jid, id], |r| Ok((opt_str(r, 0)?.unwrap_or_else(|| "null".into()), opt_str(r, 1)?, is_one(r, 2)?)))
        .optional()?;
    Ok(r.map(|(text, participant, from_me)| {
        let body = match author_end(&text, participant.as_deref(), from_me) {
            Some(i) => text[i + 2..].to_string(),
            None => text.clone(),
        };
        (text, body)
    }))
}

/// `media` da exportação; JSON inválido ou `null` vira None (o try/catch do TS).
fn export_media(raw: &str) -> Option<ExportMedia> {
    let m: Value = serde_json::from_str(raw).ok()?;
    if m.is_null() {
        return None;
    }
    Some(ExportMedia {
        kind: js_string(m.get("type")),
        mimetype: match m.get("mimetype") {
            None | Some(Value::Null) => String::new(),
            v => js_string(v),
        },
        file_name: match m.get("fileName") {
            None => Value::Null,
            Some(v) => v.clone(),
        },
    })
}

pub(crate) fn record_label_example_on(conn: &Connection, jid: &str, label: &str, at: i64) -> Result<()> {
    let mut texts: Vec<String> = conn
        .prepare_cached("select text from messages where chat_jid = ? and kind = 'text' and deleted_at is null order by at desc, rowid desc limit 8")?
        .query_map([jid], |r| Ok(opt_str(r, 0)?.unwrap_or_default()))?
        .collect::<Result<_, _>>()?;
    texts.reverse();
    // `slice(-600)` conta unidades UTF-16; um par cortado ao meio vira U+FFFD, como no SQLite do Node.
    let units: Vec<u16> = texts.join(" / ").encode_utf16().collect();
    let snippet = String::from_utf16_lossy(&units[units.len().saturating_sub(600)..]);
    if snippet.is_empty() {
        return Ok(());
    }
    in_tx(conn, |c| {
        c.prepare_cached("delete from label_examples where chat_jid = ?")?.execute([jid])?;
        c.prepare_cached("insert into label_examples (chat_jid, label, snippet, created_at) values (?, ?, ?, ?)")?.execute(params![jid, label, snippet, at])?;
        c.execute_batch("delete from label_examples where id not in (select id from label_examples order by created_at desc limit 60)")?;
        Ok(())
    })
}
