//! Escritas e leituras auxiliares do `Store` (porte de `server/db.ts`): contatos, LID, fotos, mídia, rascunho,
//! lembretes, etiquetas (locais e do WhatsApp), gastos com IA, configurações.

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value as Sql, types::ValueRef};
use serde_json::Value;

use crate::inputs::*;
use crate::js::{js_string, js_trim, same_label_name};
use crate::schema::NOT_LOCKED;
use crate::store::*;
use crate::store_write::in_tx;
use crate::types::*;

/// Mesmas tarifas de `CLAUDE_API_RATES` em `server/pricing.ts` (US$ por milhão de tokens), na ordem original.
const CLAUDE_API_RATES: [(&str, f64, f64, f64); 4] = [
    ("claude-fable-5-1", 10.0, 0.25, 50.0),
    ("claude-opus-5-5", 4.0, 0.2, 20.0),
    ("claude-sonnet-5-5", 2.0, 0.2, 10.0),
    ("claude-haiku-5-5", 0.1, 0.01, 0.5),
];

fn claude_rate(id: &str) -> Option<(f64, f64, f64)> {
    CLAUDE_API_RATES.iter().find(|r| r.0 == id).map(|r| (r.1, r.2, r.3))
}

/// Quanto custaria pela API uma chamada feita pelo plano (modelo gravado como `claude-<alias>`).
fn claude_plan_equivalent_usd(model: Option<&str>, u: &TokenUsage) -> f64 {
    let alias = model.unwrap_or("");
    let alias = alias.strip_prefix("claude-").unwrap_or(alias);
    let prefix = format!("claude-{alias}-");
    let id = CLAUDE_API_RATES.iter().map(|r| r.0).find(|k| k.starts_with(&prefix)).unwrap_or("claude-sonnet-5-5");
    let (input, cached, output) = claude_rate(id).unwrap_or((2.0, 0.2, 10.0));
    let fresh = (u.input_tokens - u.cached_tokens).max(0) as f64;
    (fresh * input + u.cached_tokens as f64 * cached + u.output_tokens as f64 * output) / 1_000_000.0
}

/// Dia no formato yyyy-mm-dd em America/Sao_Paulo. O Brasil não tem horário de verão desde 2019: UTC-3 fixo.
fn sp_day(at_ms: i64) -> String {
    let days = (at_ms - 3 * 3_600_000).div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn list_labels_on(conn: &Connection) -> Result<Vec<Label>> {
    let mut stmt = conn.prepare_cached("select name, description, wa_id from labels order by position")?;
    let rows = stmt.query_map([], |r| {
        Ok(Label { name: opt_str(r, 0)?.unwrap_or_default(), description: opt_str(r, 1)?.unwrap_or_default(), wa_id: opt_str(r, 2)?.filter(|s| !s.is_empty()) })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn list_quick_replies_on(conn: &Connection) -> Result<Vec<QuickReply>> {
    let mut stmt = conn.prepare_cached("select shortcut, text from quick_replies order by position")?;
    let rows = stmt.query_map([], |r| Ok(QuickReply { shortcut: opt_str(r, 0)?.unwrap_or_default(), text: opt_str(r, 1)?.unwrap_or_default() }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn list_wa_labels_on(conn: &Connection) -> Result<Vec<WaLabel>> {
    let mut stmt = conn.prepare_cached("select id, name, color, deleted, predefined_id from wa_labels order by name")?;
    let rows = stmt.query_map([], |r| {
        Ok(WaLabel { id: opt_str(r, 0)?.unwrap_or_default(), name: opt_str(r, 1)?.unwrap_or_default(), color: opt_i64(r, 2)?, deleted: is_one(r, 3)?, predefined_id: opt_str(r, 4)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn reminder_row(r: &Row) -> rusqlite::Result<Reminder> {
    Ok(Reminder {
        id: opt_i64(r, 0)?.unwrap_or(0),
        chat_jid: opt_str(r, 1)?.unwrap_or_default(),
        due_at: opt_i64(r, 2)?.unwrap_or(0),
        text: opt_str(r, 3)?.unwrap_or_default(),
        fired_at: opt_i64(r, 4)?,
    })
}

fn clear_conversations_on(conn: &Connection) -> Result<()> {
    in_tx(conn, |c| {
        c.execute_batch("delete from label_examples; delete from reminders; delete from poll_votes; delete from pins; delete from messages; delete from chats; delete from contacts;")?;
        // O par LID → número das trancadas fica: sem ele a mensagem que chega pelo LID abriria a conversa destrancada.
        c.execute("delete from lid_map where pn not in (select jid from locked_chats)", [])?;
        // A agenda precisa ser pedida de novo na próxima conexão.
        c.execute("delete from settings where key = 'contacts_backfill'", [])?;
        Ok(())
    })
}

fn map_lid_on(c: &Connection, lid: &str, pn: &str) -> Result<Option<Chat>> {
    // Trancada de um lado (o LID, ou o número que ele tinha antes de trocar), trancada na conversa que resulta.
    let locked = c
        .prepare_cached("insert or ignore into locked_chats (jid) select ?1 where exists (select 1 from locked_chats where jid = ?2 or jid = (select pn from lid_map where lid = ?2))")?
        .execute(params![pn, lid])?
        > 0;
    c.prepare_cached("delete from locked_chats where jid = ?")?.execute([lid])?;
    c.prepare_cached("insert into lid_map (lid, pn) values (?, ?) on conflict(lid) do update set pn = excluded.pn")?.execute(params![lid, pn])?;
    // Nome que chegou pelo LID passa a valer para o número.
    c.prepare_cached(
        "insert into contacts (jid, saved_name, push_name) select ?, saved_name, push_name from contacts where jid = ? and true
         on conflict(jid) do update set saved_name = coalesce(contacts.saved_name, excluded.saved_name),
                                        push_name = coalesce(contacts.push_name, excluded.push_name)",
    )?
    .execute(params![pn, lid])?;
    c.prepare_cached(
        "update chats set saved_name = coalesce(saved_name, (select saved_name from contacts where jid = ?)),
                          push_name = coalesce(push_name, (select push_name from contacts where jid = ?))
         where jid = ?",
    )?
    .execute(params![pn, pn, pn])?;
    // Exemplos e uso de IA não têm chave estrangeira que os leve junto.
    for t in ["label_examples", "ai_usage"] {
        c.prepare_cached(&format!("update {t} set chat_jid = ? where chat_jid = ?"))?.execute(params![pn, lid])?;
    }
    type LidChat = (i64, Option<String>, Option<String>, i64, Option<String>, i64);
    let lid_chat: Option<LidChat> = c
        .prepare_cached("select unread, saved_name, push_name, last_at, last_text, last_from_me from chats where jid = ?")?
        .query_row([lid], |r| Ok((opt_i64(r, 0)?.unwrap_or(0), opt_str(r, 1)?, opt_str(r, 2)?, opt_i64(r, 3)?.unwrap_or(0), opt_str(r, 4)?, opt_i64(r, 5)?.unwrap_or(0))))
        .optional()?;
    let Some((unread, saved, push, last_at, last_text, last_from_me)) = lid_chat else { return if locked { get_chat_on(c, pn) } else { Ok(None) } };
    if !c.prepare_cached("select 1 from chats where jid = ?")?.exists([pn])? {
        c.prepare_cached("update chats set jid = ? where jid = ?")?.execute(params![pn, lid])?;
        return get_chat_on(c, pn);
    }
    for t in ["messages", "reactions", "chat_labels", "poll_votes", "pins"] {
        c.prepare_cached(&format!("update or ignore {t} set chat_jid = ? where chat_jid = ?"))?.execute(params![pn, lid])?;
    }
    c.prepare_cached("update reminders set chat_jid = ? where chat_jid = ?")?.execute(params![pn, lid])?;
    c.prepare_cached("update chats set note = coalesce(note, (select note from chats where jid = ?)) where jid = ?")?.execute(params![lid, pn])?;
    c.prepare_cached(
        "update chats set
           unread = unread + ?,
           saved_name = coalesce(saved_name, ?),
           push_name = coalesce(push_name, ?),
           last_at = max(last_at, ?),
           last_text = case when ? > last_at then ? else last_text end,
           last_from_me = case when ? > last_at then ? else last_from_me end
         where jid = ?",
    )?
    .execute(params![unread, saved, push, last_at, last_at, last_text, last_at, last_from_me, pn])?;
    c.prepare_cached("delete from chats where jid = ?")?.execute([lid])?;
    get_chat_on(c, pn)
}

impl Store {
    // ---- contatos e LID

    pub fn saved_name(&self, jid: &str) -> Result<Option<String>> {
        let conn = self.read();
        Ok(conn.prepare_cached("select saved_name from contacts where jid = ?")?.query_row([jid], |r| opt_str(r, 0)).optional()?.flatten().filter(|s| !s.is_empty()))
    }

    /// Tira da agenda; a conversa fica e o nome volta ao do perfil ou ao número. `set_names` não limpa nomes.
    pub fn clear_saved_name(&self, jid: &str) -> Result<Option<Chat>> {
        let w = self.write();
        w.touch_all();
        w.prepare_cached("update contacts set saved_name = null where jid = ?")?.execute([jid])?;
        w.prepare_cached("update chats set saved_name = null where jid = ?")?.execute([jid])?;
        get_chat_on(&w, jid)
    }

    pub fn pn_for_lid(&self, lid: &str) -> Result<Option<String>> {
        let conn = self.read();
        pn_for_lid_on(&conn, lid)
    }

    /// Registra o par e funde a conversa que existia só pelo LID na conversa do número.
    pub fn map_lid(&self, lid: &str, pn: &str) -> Result<Option<Chat>> {
        let w = self.write();
        // O nome do contato aparece em reações e votos de outras conversas: vale para todas.
        w.touch_all();
        w.touch(lid);
        w.touch(pn);
        in_tx(&w, |c| map_lid_on(c, lid, pn))
    }

    // ---- fotos de perfil (cache em disco; file null = sem foto ou foto privada)

    pub fn get_photo(&self, jid: &str) -> Result<Option<Photo>> {
        let conn = self.read();
        Ok(conn
            .prepare_cached("select file, fetched_at from photos where jid = ?")?
            .query_row([jid], |r| Ok(Photo { file: opt_str(r, 0)?, fetched_at: opt_i64(r, 1)?.unwrap_or(0) }))
            .optional()?)
    }

    pub fn set_photo(&self, jid: &str, file: Option<&str>, at: Option<i64>) -> Result<()> {
        let w = self.write();
        w.touch(jid);
        w.prepare_cached("insert into photos (jid, file, fetched_at) values (?, ?, ?) on conflict(jid) do update set file = excluded.file, fetched_at = excluded.fetched_at")?
            .execute(params![jid, file, at.unwrap_or_else(crate::js::now_ms)])?;
        Ok(())
    }

    /// Foto trocada no WhatsApp: a próxima consulta busca de novo.
    pub fn forget_photo(&self, jid: &str) -> Result<()> {
        let w = self.write();
        w.touch(jid);
        w.prepare_cached("delete from photos where jid = ?")?.execute([jid])?;
        Ok(())
    }

    // ---- mídia

    /// Referência completa (com a chave) só para o download no servidor.
    pub fn get_media_ref(&self, jid: &str, id: &str) -> Result<Option<String>> {
        get_media_ref_on(&self.read(), jid, id)
    }

    /// Caminho novo depois que o celular subiu a mídia expirada de novo; a chave não muda.
    pub fn update_media_path(&self, jid: &str, id: &str, direct_path: &str, url: &str) -> Result<()> {
        let w = self.write();
        let Some(r) = get_media_ref_on(&w, jid, id)?.filter(|s| !s.is_empty()) else { return Ok(()) };
        let mut media = match serde_json::from_str::<Value>(&r)? {
            Value::Object(m) => m,
            Value::Null => Default::default(),
            _ => return Err(anyhow!("media da mensagem {id} não é um objeto")),
        };
        // Chave existente mantém a posição; nova entra no fim, como o spread do JS.
        media.insert("directPath".into(), direct_path.into());
        media.insert("url".into(), url.into());
        w.touch(jid);
        w.prepare_cached("update messages set media = ? where chat_jid = ? and id = ?")?.execute(params![serde_json::to_string(&media)?, jid, id])?;
        Ok(())
    }

    // ---- rascunho pendente (um por conversa; o mais novo substitui)

    pub fn set_pending_draft(&self, jid: &str, d: &PendingDraftIn, at: Option<i64>) -> Result<Option<Chat>> {
        let w = self.write();
        if !w.prepare_cached("select 1 from chats where jid = ?")?.exists([jid])? {
            return Ok(None);
        }
        w.touch(jid);
        w.prepare_cached(
            "insert into drafts (chat_jid, text, quoted_id, media_body, media_mime, media_name, source, created_at) values (?, ?, ?, ?, ?, ?, ?, ?)
             on conflict(chat_jid) do update set text = excluded.text, quoted_id = excluded.quoted_id, media_body = excluded.media_body,
               media_mime = excluded.media_mime, media_name = excluded.media_name, source = excluded.source, created_at = excluded.created_at",
        )?
        .execute(params![
            jid,
            d.text,
            d.quoted_id,
            d.media.as_ref().map(|m| m.body.as_slice()),
            d.media.as_ref().map(|m| m.mimetype.as_str()),
            d.media.as_ref().map(|m| m.file_name.as_str()),
            d.source,
            at.unwrap_or_else(crate::js::now_ms)
        ])?;
        get_chat_on(&w, jid)
    }

    pub fn get_pending_draft(&self, jid: &str) -> Result<Option<PendingDraft>> {
        let conn = self.read();
        Ok(conn
            .prepare_cached("select text, quoted_id, media_body, media_mime, media_name, source, created_at from drafts where chat_jid = ?")?
            .query_row([jid], |r| {
                let body = match r.get_ref(2)? {
                    ValueRef::Blob(b) => Some(b.to_vec()),
                    _ => None,
                };
                Ok(PendingDraft {
                    text: opt_str(r, 0)?.unwrap_or_default(),
                    quoted_id: opt_str(r, 1)?,
                    media: body.map(|body| -> rusqlite::Result<PendingDraftMedia> {
                        Ok(PendingDraftMedia {
                            body,
                            mimetype: opt_str(r, 3)?.unwrap_or_else(|| "application/octet-stream".into()),
                            file_name: opt_str(r, 4)?.unwrap_or_else(|| "arquivo".into()),
                        })
                    }).transpose()?,
                    source: opt_str(r, 5)?.unwrap_or_default(),
                    created_at: opt_i64(r, 6)?.unwrap_or(0),
                })
            })
            .optional()?)
    }

    pub fn clear_pending_draft(&self, jid: &str) -> Result<bool> {
        let w = self.write();
        w.touch(jid);
        Ok(w.prepare_cached("delete from drafts where chat_jid = ?")?.execute([jid])? > 0)
    }

    // ---- lembretes

    pub fn list_reminders(&self, jid: &str) -> Result<Vec<Reminder>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached("select id, chat_jid, due_at, text, fired_at from reminders where chat_jid = ? and done_at is null order by due_at")?;
        let rows = stmt.query_map([jid], reminder_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn add_reminder(&self, jid: &str, due_at: i64, text: &str, at: Option<i64>) -> Result<Reminder> {
        let w = self.write();
        w.touch(jid);
        Ok(w.prepare_cached("insert into reminders (chat_jid, due_at, text, created_at) values (?, ?, ?, ?) returning id, chat_jid, due_at, text, fired_at")?
            .query_row(params![jid, due_at, js_trim(text), at.unwrap_or_else(crate::js::now_ms)], reminder_row)?)
    }

    pub fn reminder_chat(&self, id: i64) -> Result<Option<String>> {
        let conn = self.read();
        Ok(conn.prepare_cached("select chat_jid from reminders where id = ?")?.query_row([id], |r| r.get(0)).optional()?)
    }

    /// Conclui (`done`) ou apaga; devolve a conversa do lembrete para atualizar a tela.
    pub fn finish_reminder(&self, id: i64, mode: &str, at: Option<i64>) -> Result<Option<String>> {
        let w = self.write();
        let Some(jid) = w.prepare_cached("select chat_jid from reminders where id = ?")?.query_row([id], |r| opt_str(r, 0)).optional()?.flatten() else { return Ok(None) };
        w.touch(&jid);
        if mode == "done" {
            w.prepare_cached("update reminders set done_at = ? where id = ?")?.execute(params![at.unwrap_or_else(crate::js::now_ms), id])?;
        } else {
            w.prepare_cached("delete from reminders where id = ?")?.execute([id])?;
        }
        Ok(Some(jid))
    }

    /// Tira as conversas trancadas de uma cópia do banco, com nome e número, sem deixar o texto nas páginas livres nem no índice da busca.
    pub fn drop_locked_from(copy: &std::path::Path) -> Result<()> {
        let conn = Connection::open(copy)?;
        conn.execute_batch(
            "pragma foreign_keys = on;
             create temp table gone as select jid from locked_jids;
             delete from label_examples where chat_jid in (select jid from gone);
             delete from ai_usage where chat_jid in (select jid from gone);
             delete from chats where jid in (select jid from gone);
             delete from contacts where jid in (select jid from gone);
             delete from photos where jid in (select jid from gone);
             delete from settings where key in (select 'poll_lid:' || jid from gone);
             delete from lid_map where lid in (select jid from gone);
             delete from locked_chats;
             insert into messages_fts (messages_fts) values ('optimize');
             vacuum;",
        )?;
        Ok(())
    }

    /// Lembretes vencidos que ainda não avisaram: marca como avisados e reabre a conversa. Devolve cada um com a conversa atualizada.
    pub fn fire_due_reminders(&self, now: Option<i64>) -> Result<Vec<ReminderFired>> {
        let now = now.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        in_tx(&w, |c| {
            let due: Vec<Reminder> = c
                .prepare_cached("select id, chat_jid, due_at, text, fired_at from reminders where done_at is null and fired_at is null and due_at <= ? order by due_at")?
                .query_map([now], reminder_row)?
                .collect::<Result<_, _>>()?;
            for r in &due {
                c.prepare_cached("update reminders set fired_at = ? where id = ?")?.execute(params![now, r.id])?;
                c.prepare_cached("update chats set status = 'aberta' where jid = ?")?.execute([&r.chat_jid])?;
                w.touch(&r.chat_jid);
            }
            due.into_iter()
                .map(|mut r| {
                    r.fired_at = Some(now);
                    let chat = get_chat_on(c, &r.chat_jid)?.ok_or_else(|| anyhow!("conversa {} não existe", r.chat_jid))?;
                    Ok(ReminderFired { reminder: r, chat })
                })
                .collect()
        })
    }

    /// Conversas adiadas cuja hora chegou: voltam para "Abertas".
    pub fn wake_snoozed(&self, now: Option<i64>) -> Result<Vec<Chat>> {
        let now = now.unwrap_or_else(crate::js::now_ms);
        let w = self.write();
        in_tx(&w, |c| {
            let due: Vec<String> = c
                .prepare_cached("select jid from chats where snoozed_until is not null and snoozed_until <= ?")?
                .query_map([now], |r| Ok(opt_str(r, 0)?.unwrap_or_default()))?
                .collect::<Result<_, _>>()?;
            for jid in &due {
                c.prepare_cached("update chats set snoozed_until = null, status = 'aberta', archived = 0 where jid = ?")?.execute([jid])?;
                w.touch(jid);
            }
            due.iter().map(|j| get_chat_on(c, j)?.ok_or_else(|| anyhow!("conversa {j} não existe"))).collect()
        })
    }

    // ---- respostas rápidas

    pub fn save_quick_replies(&self, list: &[QuickReplyIn]) -> Result<Vec<QuickReply>> {
        let w = self.write();
        w.no_chat_effect();
        in_tx(&w, |c| {
            c.execute_batch("delete from quick_replies")?;
            let mut insert = c.prepare_cached("insert into quick_replies (shortcut, text, position) values (?, ?, ?)")?;
            for (i, q) in list.iter().enumerate() {
                insert.execute(params![q.shortcut, q.text, i as i64])?;
            }
            Ok(())
        })?;
        list_quick_replies_on(&w)
    }

    // ---- conta conectada

    /// Apaga conversas, mensagens e contatos deste computador. Etiquetas e configurações ficam.
    pub fn clear_conversations(&self) -> Result<()> {
        let w = self.write();
        w.touch_all();
        clear_conversations_on(&w)
    }

    /// Chamado quando o WhatsApp conecta. Se o número for outro, as conversas do número anterior saem. Devolve true se apagou.
    pub fn switch_account(&self, number: &str) -> Result<bool> {
        let w = self.write();
        let previous: Option<String> = w.prepare_cached("select value from settings where key = 'account'")?.query_row([], |r| opt_str(r, 0)).optional()?.flatten();
        if previous.as_deref() == Some(number) {
            return Ok(false);
        }
        if previous.as_deref().is_some_and(|p| !p.is_empty()) {
            w.touch_all();
            clear_conversations_on(&w)?;
        }
        w.prepare_cached("insert into settings (key, value) values ('account', ?) on conflict(key) do update set value = excluded.value")?.execute([number])?;
        Ok(previous.is_some())
    }

    // ---- etiquetas e configurações

    pub fn save_labels(&self, labels: &[LabelInput]) -> Result<Vec<Label>> {
        let w = self.write();
        w.touch_all();
        in_tx(&w, |c| {
            // Quem salva sem `waId` (editor antigo) não perde o elo com o celular: ele é reaproveitado pelo nome.
            let mut previous = std::collections::HashMap::new();
            for r in c.prepare_cached("select name, wa_id from labels")?.query_map([], |r| Ok((opt_str(r, 0)?.unwrap_or_default(), opt_str(r, 1)?)))? {
                let (n, w) = r?;
                previous.insert(n, w);
            }
            c.execute_batch("delete from labels")?;
            let mut insert = c.prepare_cached("insert into labels (name, description, position, wa_id) values (?, ?, ?, ?)")?;
            for (i, l) in labels.iter().enumerate() {
                let wa = match &l.wa_id {
                    None => previous.get(&l.name).cloned().flatten(),
                    Some(v) => v.clone(),
                };
                insert.execute(params![l.name, l.description, i as i64, wa])?;
            }
            // Etiqueta removida deixa de valer nas conversas.
            c.execute_batch("update chats set label = null, label_source = null where label is not null and label not in (select name from labels)")?;
            c.execute_batch("delete from chat_labels where label not in (select name from labels)")?;
            Ok(())
        })?;
        list_labels_on(&w)
    }

    pub fn list_wa_labels(&self) -> Result<Vec<WaLabel>> {
        list_wa_labels_on(&self.read())
    }

    /// Definição vinda do celular (criada, renomeada ou apagada). Renomear no celular renomeia a etiqueta local ligada, em cascata
    /// nas conversas; apagar só desliga. Sem local ligada, liga pela igualdade do nome sem acento. Devolve true se algo mudou na tela.
    pub fn apply_wa_label(&self, l: &WaLabelIn, at: Option<i64>) -> Result<bool> {
        let w = self.write();
        in_tx(&w, |c| {
            let name = js_trim(&l.name);
            let predefined = match &l.predefined_id {
                None | Some(Value::Null) => None,
                v => Some(js_string(v.as_ref())),
            };
            c.prepare_cached(
                "insert into wa_labels (id, name, color, deleted, predefined_id, updated_at) values (?, ?, ?, ?, ?, ?)
                 on conflict (id) do update set name = excluded.name, color = excluded.color, deleted = excluded.deleted, predefined_id = excluded.predefined_id, updated_at = excluded.updated_at",
            )?
            .execute(params![l.id, if name.is_empty() { l.id.as_str() } else { name }, l.color, l.deleted.unwrap_or(false) as i64, predefined, at.unwrap_or_else(crate::js::now_ms)])?;
            let linked: Option<String> = c.prepare_cached("select name from labels where wa_id = ?")?.query_row([&l.id], |r| opt_str(r, 0)).optional()?.flatten();
            if l.deleted.unwrap_or(false) {
                let Some(_) = linked else { return Ok(false) };
                c.prepare_cached("update labels set wa_id = null where wa_id = ?")?.execute([&l.id])?;
                return Ok(true);
            }
            if name.is_empty() {
                return Ok(false);
            }
            if let Some(current) = linked {
                if current == name {
                    return Ok(false);
                }
                // Já existe outra com esse nome: não mistura.
                if c.prepare_cached("select 1 from labels where name = ?")?.exists([name])? {
                    return Ok(false);
                }
                w.touch_all();
                c.prepare_cached("update labels set name = ? where name = ?")?.execute(params![name, current])?;
                c.prepare_cached("update chats set label = ? where label = ?")?.execute(params![name, current])?;
                c.prepare_cached("update chat_labels set label = ? where label = ?")?.execute(params![name, current])?;
                c.prepare_cached("update label_examples set label = ? where label = ?")?.execute(params![name, current])?;
                return Ok(true);
            }
            let unlinked: Vec<String> = c
                .prepare_cached("select name from labels where wa_id is null")?
                .query_map([], |r| Ok(opt_str(r, 0)?.unwrap_or_default()))?
                .collect::<Result<_, _>>()?;
            let Some(found) = unlinked.iter().find(|n| same_label_name(n, name)) else { return Ok(false) };
            c.prepare_cached("update labels set wa_id = ? where name = ?")?.execute(params![l.id, found])?;
            Ok(true)
        })
    }

    /// Conversa ganhou/perdeu uma etiqueta no celular. Idempotente; etiqueta não ligada a uma local é ignorada.
    pub fn apply_wa_association(&self, jid: &str, label_id: &str, add: bool) -> Result<Option<Chat>> {
        let w = self.write();
        let Some(name) = w.prepare_cached("select name from labels where wa_id = ?")?.query_row([label_id], |r| opt_str(r, 0)).optional()?.flatten() else { return Ok(None) };
        if !w.prepare_cached("select 1 from chats where jid = ?")?.exists([jid])? {
            return Ok(None);
        }
        w.touch(jid);
        let changed = in_tx(&w, |c| {
            let label: Option<String> = c.prepare_cached("select label from chats where jid = ?")?.query_row([jid], |r| opt_str(r, 0))?;
            if add {
                let has = label.as_deref() == Some(name.as_str()) || c.prepare_cached("select 1 from chat_labels where chat_jid = ? and label = ?")?.exists(params![jid, name])?;
                if has {
                    return Ok(false);
                }
                if label.is_none() {
                    c.prepare_cached("update chats set label = ?, label_source = 'manual' where jid = ?")?.execute(params![name, jid])?;
                } else {
                    c.prepare_cached("insert or ignore into chat_labels (chat_jid, label) values (?, ?)")?.execute(params![jid, name])?;
                }
                return Ok(true);
            }
            let in_extras = c.prepare_cached("delete from chat_labels where chat_jid = ? and label = ?")?.execute(params![jid, name])? > 0;
            if label.as_deref() == Some(name.as_str()) {
                // Principal saiu: promove a primeira extra (ou fica sem).
                let next: Option<String> = c.prepare_cached("select label from chat_labels where chat_jid = ? order by label limit 1")?.query_row([jid], |r| opt_str(r, 0)).optional()?.flatten();
                if let Some(n) = &next {
                    c.prepare_cached("delete from chat_labels where chat_jid = ? and label = ?")?.execute(params![jid, n])?;
                }
                c.prepare_cached("update chats set label = ?, label_source = ? where jid = ?")?.execute(params![next, next.as_ref().map(|_| "manual"), jid])?;
                return Ok(true);
            }
            Ok(in_extras)
        })?;
        if changed { get_chat_on(&w, jid) } else { Ok(None) }
    }

    /// Ids do WhatsApp a associar/desassociar para o celular refletir a mudança de etiquetas de uma conversa.
    pub fn wa_label_diff(&self, before: &ChatLabels, after: &ChatLabels) -> Result<WaLabelDiff> {
        let conn = self.read();
        let mut ids = std::collections::HashMap::new();
        for r in conn.prepare_cached("select name, wa_id from labels where wa_id is not null")?.query_map([], |r| Ok((opt_str(r, 0)?.unwrap_or_default(), opt_str(r, 1)?.unwrap_or_default())))? {
            let (n, w) = r?;
            ids.insert(n, w);
        }
        let all = |c: &ChatLabels| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for n in c.label.iter().filter(|l| !l.is_empty()).chain(c.extra_labels.iter()) {
                if let Some(id) = ids.get(n) {
                    if !out.contains(id) {
                        out.push(id.clone());
                    }
                }
            }
            out
        };
        let (a, b) = (all(before), all(after));
        Ok(WaLabelDiff { add: b.iter().filter(|i| !a.contains(i)).cloned().collect(), remove: a.iter().filter(|i| !b.contains(i)).cloned().collect() })
    }

    /// Cria etiquetas locais para as do celular ainda sem elo (até o limite de 30). Devolve quantas criou e quantas ficaram de fora.
    pub fn import_wa_labels(&self) -> Result<ImportWaLabels> {
        let w = self.write();
        w.touch_all();
        in_tx(&w, |c| {
            // `labels` é a foto do início, como no Node: as criadas no laço não entram na busca por nome sem acento.
            let labels = list_labels_on(c)?;
            let mut linked: std::collections::HashSet<String> = labels.iter().filter_map(|l| l.wa_id.clone()).collect();
            let mut names: std::collections::HashSet<String> = labels.iter().map(|l| l.name.clone()).collect();
            let (mut created, mut skipped) = (0, 0);
            let mut position = labels.len() as i64;
            for wl in list_wa_labels_on(c)? {
                if wl.deleted || linked.contains(&wl.id) {
                    continue;
                }
                if let Some(same) = labels.iter().find(|l| l.wa_id.is_none() && same_label_name(&l.name, &wl.name)) {
                    c.prepare_cached("update labels set wa_id = ? where name = ?")?.execute(params![wl.id, same.name])?;
                    linked.insert(wl.id);
                    continue;
                }
                if names.contains(&wl.name) || position >= 30 {
                    skipped += 1;
                    continue;
                }
                c.prepare_cached("insert into labels (name, description, position, wa_id) values (?, ?, ?, ?)")?.execute(params![wl.name, "Etiqueta do WhatsApp Business.", position, wl.id])?;
                position += 1;
                names.insert(wl.name);
                created += 1;
            }
            Ok(ImportWaLabels { created, skipped })
        })
    }

    // ---- gastos com IA

    pub fn record_ai_usage(&self, row: &AiUsageRow) -> Result<()> {
        let w = self.write();
        w.prepare_cached(
            "insert into ai_usage (at, provider, kind, chat_jid, model, input_tokens, output_tokens, cached_tokens, cost_usd, label, confidence, needs_reply, urgent, ok)
             values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .execute(params![
            row.at, row.provider, row.kind, row.chat_jid, row.model, row.usage.input_tokens, row.usage.output_tokens, row.usage.cached_tokens, row.cost_usd,
            row.label, row.confidence, row.needs_reply, row.urgent, row.ok as i64
        ])?;
        // Os totais de IA entram no cartão da conversa.
        match &row.chat_jid {
            Some(j) => w.touch(j),
            None => w.no_chat_effect(),
        }
        Ok(())
    }

    /// Resumo para o painel de gastos. `since_at` = None: tudo.
    pub fn ai_usage_summary(&self, since_at: Option<i64>, usd_brl: f64, provider: Option<&str>) -> Result<AiUsageSummary> {
        let since = since_at.unwrap_or(0);
        // Filtro opcional por provedor, aplicado a todas as consultas do painel.
        let pf = if provider.is_some() { " and provider = ?" } else { "" };
        let args = || -> Vec<Sql> {
            let mut a = vec![Sql::Integer(since)];
            if let Some(p) = provider {
                a.push(Sql::Text(p.to_string()));
            }
            a
        };
        let conn = self.read();
        let totals = conn
            .prepare_cached(&format!(
                "select count(*) calls, coalesce(sum(ok = 0), 0) failures, coalesce(sum(input_tokens), 0) input_tokens,
                        coalesce(sum(output_tokens), 0) output_tokens, coalesce(sum(cached_tokens), 0) cached_tokens, coalesce(sum(cost_usd), 0) cost_usd
                 from ai_usage where at >= ?{pf}"
            ))?
            .query_row(params_from_iter(args()), |r| {
                Ok(UsageTotals { calls: r.get(0)?, failures: r.get(1)?, input_tokens: r.get(2)?, output_tokens: r.get(3)?, cached_tokens: r.get(4)?, cost_usd: r.get(5)? })
            })?;
        let group = |col: &str| -> Result<Vec<(String, i64, i64, f64)>> {
            let mut stmt = conn.prepare_cached(&format!(
                "select {col} k, count(*) calls, coalesce(sum(input_tokens + output_tokens), 0) tokens, coalesce(sum(cost_usd), 0) cost_usd
                 from ai_usage where at >= ?{pf} group by {col} order by cost_usd desc, calls desc"
            ))?;
            let rows = stmt.query_map(params_from_iter(args()), |r| Ok((opt_str(r, 0)?.unwrap_or_default(), r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        // Dia em America/Sao_Paulo: o SQLite só conhece UTC, então o agrupamento por dia é feito aqui.
        let mut by_day: Vec<UsageByDay> = Vec::new();
        {
            let mut stmt = conn.prepare_cached(&format!("select at, cost_usd from ai_usage where at >= ?{pf} order by at"))?;
            let mut rows = stmt.query(params_from_iter(args()))?;
            while let Some(r) = rows.next()? {
                let day = sp_day(opt_i64(r, 0)?.unwrap_or(0));
                let cost: f64 = opt_f64(r, 1)?.unwrap_or(0.0);
                // `at` crescente com fuso fixo: o dia só avança, então basta olhar o último.
                match by_day.last_mut() {
                    Some(d) if d.day == day => {
                        d.calls += 1;
                        d.cost_usd += cost;
                    }
                    _ => by_day.push(UsageByDay { day, calls: 1, cost_usd: 0.0 + cost }),
                }
            }
        }
        let (cls_total, cls_failures, avg_conf, needs_reply, urgent) = conn
            .prepare_cached(&format!(
                "select count(*) total, coalesce(sum(ok = 0), 0) failures, avg(case when ok = 1 then confidence end) avg_confidence,
                        avg(case when ok = 1 then needs_reply end) needs_reply, avg(case when ok = 1 then urgent end) urgent
                 from ai_usage where kind = 'classificar' and at >= ?{pf}"
            ))?
            .query_row(params_from_iter(args()), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, opt_f64(r, 2)?, opt_f64(r, 3)?, opt_f64(r, 4)?)))?;
        let by_label: Vec<UsageByLabel> = conn
            .prepare_cached(&format!(
                "select label, count(*) count, avg(confidence) avg_confidence from ai_usage
                 where kind = 'classificar' and ok = 1 and label is not null and at >= ?{pf} group by label order by count desc, label"
            ))?
            .query_map(params_from_iter(args()), |r| Ok(UsageByLabel { label: opt_str(r, 0)?.unwrap_or_default(), count: r.get(1)?, avg_confidence: opt_f64(r, 2)?.unwrap_or(0.0) }))?
            .collect::<Result<_, _>>()?;
        // Só o ranking esconde a trancada, até depois de apagada: os totais acima contam o gasto dela.
        let top_chats: Vec<UsageTopChat> = conn
            .prepare_cached(&format!(
                "select u.chat_jid jid, c.saved_name, c.push_name, count(*) calls, coalesce(sum(u.cost_usd), 0) cost_usd
                 from ai_usage u left join chats c on c.jid = u.chat_jid
                 where u.chat_jid is not null and u.{NOT_LOCKED} and u.at >= ?{} group by u.chat_jid order by cost_usd desc, calls desc limit 5",
                pf.replace("provider", "u.provider")
            ))?
            .query_map(params_from_iter(args()), |r| {
                let jid = opt_str(r, 0)?.unwrap_or_default();
                let name = non_empty(opt_str(r, 1)?)
                    .or_else(|| non_empty(opt_str(r, 2).ok().flatten()))
                    .unwrap_or_else(|| phone_of(&jid).map_or("Conversa apagada".to_string(), |p| format!("+{p}")));
                Ok(UsageTopChat { jid, name, calls: r.get(3)?, cost_usd: r.get(4)? })
            })?
            .collect::<Result<_, _>>()?;
        let mut claude = UsageClaude::default();
        if provider.is_none() || provider == Some("claude") {
            let mut stmt = conn.prepare_cached("select model, input_tokens, output_tokens, cached_tokens, cost_usd from ai_usage where provider = 'claude' and at >= ?")?;
            let mut rows = stmt.query([since])?;
            while let Some(r) = rows.next()? {
                let model = opt_str(r, 0)?;
                if model.as_deref().is_some_and(|m| claude_rate(m).is_some()) {
                    claude.api_calls += 1;
                    claude.api_usd += opt_f64(r, 4)?.unwrap_or(0.0);
                } else {
                    let u = TokenUsage { input_tokens: opt_i64(r, 1)?.unwrap_or(0), output_tokens: opt_i64(r, 2)?.unwrap_or(0), cached_tokens: opt_i64(r, 3)?.unwrap_or(0) };
                    claude.plan_calls += 1;
                    claude.plan_tokens += u.input_tokens + u.output_tokens;
                    claude.plan_equiv_usd += claude_plan_equivalent_usd(model.as_deref(), &u);
                }
            }
        }
        let by_kind = group("kind")?.into_iter().map(|(kind, calls, tokens, cost_usd)| UsageByKind { kind, calls, tokens, cost_usd }).collect();
        let by_provider = group("provider")?.into_iter().map(|(provider, calls, tokens, cost_usd)| UsageByProvider { provider, calls, tokens, cost_usd }).collect();
        Ok(AiUsageSummary {
            since_at,
            usd_brl,
            provider: provider.map(str::to_string),
            claude,
            totals,
            by_kind,
            by_provider,
            by_day,
            classification: UsageClassification { total: cls_total, failures: cls_failures, avg_confidence: avg_conf, needs_reply_share: needs_reply, urgent_share: urgent, by_label },
            top_chats,
        })
    }

    pub fn list_settings(&self) -> Result<Vec<(String, String)>> {
        let conn = self.read();
        let mut stmt = conn.prepare_cached("select key, value from settings order by key")?;
        let rows = stmt.query_map([], |r| Ok((opt_str(r, 0)?.unwrap_or_default(), opt_str(r, 1)?.unwrap_or_default())))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn get_media_ref_on(conn: &Connection, jid: &str, id: &str) -> Result<Option<String>> {
    Ok(conn.prepare_cached("select media from messages where chat_jid = ? and id = ?")?.query_row(params![jid, id], |r| crate::store_write::text_only(r, 0)).optional()?.flatten())
}
