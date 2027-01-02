//! Ações das rotas que mexem no WhatsApp e no Store ao mesmo tempo, porte das funções de
//! `createHandler` em `server/app.ts` (mesmas mensagens de erro, mesmos eventos para a tela).

use std::collections::HashMap;
use std::future::Future;

use inbox_core::Store;
use inbox_core::inputs::{ChatLabels, ChatPatch, QuickReplyIn};
use inbox_core::js::{js_trim, now_ms};
use inbox_core::types::{Chat, QuickReply};
use inbox_core::wa::{ContactCard, OutgoingFile, Place, SendOptions, TypingState, WA_STARTING_ERROR};
use regex::Regex;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::app::{Shared, data_media_dir};
use crate::export::ExportFile;
use crate::http::HttpError;
use crate::chat_lock::Quem;
use crate::media::{Loaded, NO_MEDIA, cache_media};
use crate::schemas::OpenChat;

pub type R<T> = Result<T, HttpError>;

/// Erro simples do Node (`throw new Error`): sai como 500 com a mensagem.
pub fn plain(msg: impl Into<String>) -> HttpError {
    HttpError::from(anyhow::anyhow!(msg.into()))
}

/// `connected()` do Node: sem cliente do WhatsApp, falha com o aviso de "iniciando".
pub fn connected(app: &Shared) -> R<()> {
    if app.wa.enabled() { Ok(()) } else { Err(plain(WA_STARTING_ERROR)) }
}

/// Aviso em segundo plano (`console.warn`): não derruba nada.
fn warn(msg: &str, e: &anyhow::Error) {
    eprintln!("{msg}: {e}");
}

/// Roda a sincronização com o celular sem esperar (o `.catch(console.warn)` sem `await` do Node).
fn background<F>(app: &Shared, msg: &'static str, fut: impl FnOnce(Shared) -> F)
where
    F: Future<Output = anyhow::Result<()>> + Send + 'static,
{
    if !app.wa.enabled() {
        return;
    }
    let fut = fut(app.clone());
    tokio::spawn(async move {
        if let Err(e) = fut.await {
            warn(msg, &e);
        }
    });
}

pub fn chat_of(app: &Shared, jid: &str) -> R<Option<Chat>> {
    Ok(app.store.get_chat(jid)?)
}

/// `onChatChanged(jid)`: avisa a tela da conversa (ou recarrega tudo com "*").
pub fn on_chat_changed(app: &Shared, jid: &str) -> R<()> {
    if jid == "*" {
        app.broadcast("reload", &Value::Null);
    } else {
        app.broadcast("chat", &chat_of(app, jid)?);
    }
    Ok(())
}

// ---- mídia

/// Mídia de uma mensagem (cache em disco ou download). `recover` pede o reenvio ao celular se expirou.
pub async fn read_media(app: &Shared, jid: &str, id: &str, recover: bool) -> anyhow::Result<Loaded> {
    let Some(r) = app.store.get_media_ref(jid, id)? else { anyhow::bail!(NO_MEDIA) };
    app.media.load(&data_media_dir(&app.data_dir), &app.wa, jid, id, &r, recover && app.wa.enabled()).await
}

pub async fn send_media(app: &Shared, jid: &str, file: OutgoingFile, quoted_id: Option<&str>, forwarding_score: Option<u32>) -> R<()> {
    connected(app)?;
    let quoted = match quoted_id {
        Some(q) => app.store.message_key(jid, q)?,
        None => None,
    };
    // Visualização única não fica no histórico; não guarda cópia local.
    let keep = (!file.view_once).then(|| (if file.ptt { "audio/ogg".to_string() } else { file.mimetype.clone() }, file.body.clone()));
    let id = app.wa.send_media(jid, file, SendOptions { quoted, forwarding_score, ..Default::default() }).await?;
    if let (Some(id), Some((mimetype, body))) = (id, keep) {
        let _ = cache_media(&data_media_dir(&app.data_dir), jid, &id, &mimetype, &body).await;
    }
    Ok(())
}

/// Álbum: cada mídia enviada ganha cópia local.
pub async fn send_album(app: &Shared, jid: &str, files: Vec<OutgoingFile>, quoted_id: Option<&str>) -> R<()> {
    connected(app)?;
    let quoted = match quoted_id {
        Some(q) => app.store.message_key(jid, q)?,
        None => None,
    };
    let keep: Vec<(String, Vec<u8>)> = files.iter().map(|f| (f.mimetype.clone(), f.body.clone())).collect();
    let ids = app.wa.send_album(jid, files, SendOptions { quoted, ..Default::default() }).await?;
    let dir = data_media_dir(&app.data_dir);
    for (id, (mimetype, body)) in ids.iter().zip(keep.iter()) {
        let _ = cache_media(&dir, jid, id, mimetype, body).await;
    }
    Ok(())
}

/// Texto simples (ou resposta/menção); `quoted_chat` é a conversa da mensagem citada, quando é outra.
#[allow(clippy::too_many_arguments)]
pub async fn send_text(app: &Shared, jid: &str, text: &str, quoted_id: Option<&str>, quoted_chat: Option<&str>, mentions: Vec<String>, mention_all: bool, id: Option<String>) -> R<()> {
    connected(app)?;
    let quoted = match quoted_id {
        Some(q) => app.store.message_key(quoted_chat.unwrap_or(jid), q)?,
        None => None,
    };
    let link_preview = crate::link_preview::send_preview_async(text).await;
    app.wa.send(jid, text, SendOptions { quoted, mentions, mention_all, id, link_preview, ..Default::default() }).await?;
    Ok(())
}

pub async fn send_sticker(app: &Shared, jid: &str, from_chat: &str, from_id: &str) -> R<()> {
    let m = app.store.get_message(from_chat, from_id)?;
    if m.as_ref().and_then(|m| m.media.as_ref()).and_then(|x| x.get("type")).and_then(Value::as_str) != Some("sticker") {
        return Err(plain("Figurinha não encontrada."));
    }
    let file = read_media(app, from_chat, from_id, false).await?;
    let body = file.bytes().await.map_err(anyhow::Error::from)?;
    send_media(app, jid, OutgoingFile { body, mimetype: "image/webp".into(), file_name: "figurinha.webp".into(), sticker: true, ..Default::default() }, None, None).await
}

// ---- conversas

pub fn show_chat(app: &Shared, jid: &str) -> R<Chat> {
    let chat = app.store.open_chat(jid, None)?;
    app.broadcast("chat", &chat);
    Ok(chat)
}

/// "11 99999-0000" ou "+55 11 99999-0000" vira só dígitos com DDI; sem DDI, assume Brasil (55).
pub fn phone_digits(phone: &str) -> R<String> {
    let mut digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    if digits.starts_with("00") {
        digits.drain(..2);
    }
    if !js_trim(phone).starts_with('+') && (digits.len() == 10 || digits.len() == 11) {
        digits = format!("55{digits}");
    }
    if digits.len() < 8 || digits.len() > 15 {
        return Err(plain("Número inválido. Use DDD e número, com DDI se for de fora do Brasil."));
    }
    Ok(digits)
}

/// Também a resposta para o número de uma conversa trancada: outra entregaria que ela existe.
pub fn no_whatsapp() -> HttpError {
    plain("Este número não tem WhatsApp. Confira o DDD e os dígitos.")
}

/// Conversa que "abrir conversa" quer, sem criar nada ainda.
pub async fn open_target(app: &Shared, target: OpenChat) -> R<String> {
    match target {
        OpenChat::Phone(phone) => {
            connected(app)?;
            let jid = app.wa.check_number(&phone_digits(&phone)?).await?;
            jid.ok_or_else(no_whatsapp)
        }
        OpenChat::Jid(jid) => {
            Ok(if app.wa.enabled() { app.wa.conversation_of(&jid) } else { jid })
        }
    }
}

pub fn no_chat() -> HttpError {
    HttpError::new(404, "Conversa não encontrada.")
}

/// Conversa trancada não existe para quem não pode vê-la: toda ação sobre uma conversa passa por aqui antes.
/// Com `needs_chat`, a que não existe responde igual também para a tela, antes de baixar ou perguntar qualquer
/// coisa ao WhatsApp.
pub fn chat_guard(app: &Shared, quem: Quem, jid: &str, needs_chat: bool) -> R<()> {
    if app.missing(quem, jid)? || (needs_chat && !app.store.has_chat(jid)?) {
        return Err(no_chat());
    }
    Ok(())
}

/// A mensagem respondida tem de estar salva, numa conversa que quem pede vê.
pub fn quoted_saved(app: &Shared, quem: Quem, chat: &str, id: &str) -> R<()> {
    if app.hides(quem, chat)? || app.store.message_key(chat, id)?.is_none() {
        return Err(HttpError::new(404, "A mensagem respondida não está mais salva."));
    }
    Ok(())
}

/// "Digitando…" para o contato, só com a preferência ligada e o WhatsApp no ar; sem isso não faz nada.
pub async fn typing(app: &Shared, jid: &str, composing: bool) -> R<()> {
    let send_typing = crate::prefs::read(&app.store).get("sendTyping").is_some_and(|v| v.as_bool().unwrap_or(false));
    if send_typing && app.wa.enabled() {
        app.wa.typing(jid, if composing { TypingState::Composing } else { TypingState::Paused }).await?;
    }
    Ok(())
}

/// Muda a conversa (etiquetas, adiar, arquivar, silenciar, fixar, lida ou não lida, nota): valida, grava, manda
/// para o WhatsApp o que ele também guarda e avisa a tela. Devolve a conversa como ficou.
pub async fn update_chat(app: &Shared, jid: &str, mut patch: ChatPatch, note: Option<Option<String>>) -> R<Option<Chat>> {
    let known: Vec<String> = app.store.list_labels()?.into_iter().map(|l| l.name).collect();
    if let Some(Some(l)) = &patch.label {
        if !known.contains(l) {
            return Err(HttpError::new(400, "Etiqueta não cadastrada."));
        }
    }
    if patch.extra_labels.as_ref().is_some_and(|l| l.iter().any(|x| !known.contains(x))) {
        return Err(HttpError::new(400, "Etiqueta não cadastrada."));
    }
    if let Some(Some(until)) = patch.snoozed_until {
        if until <= now_ms() {
            return Err(HttpError::new(400, "Escolha um horário no futuro para adiar."));
        }
    }
    // "Marcar como lida" zera as não lidas e manda os recibos, como abrir a conversa.
    if patch.marked_unread == Some(false) {
        mark_read(app, jid).await?;
    }
    let (archived, muted, pinned, unread) = (patch.archived, patch.muted_until, patch.pinned, patch.marked_unread);
    let labels_changed = patch.label.is_some() || patch.extra_labels.is_some();
    patch.marked_unread = (unread == Some(true)).then_some(true);
    let before = app.store.get_chat(jid)?;
    let after = app.store.update_chat(jid, &patch, None)?;
    if let (Some(b), Some(a), true) = (&before, &after, labels_changed) {
        let (add, remove) = label_diff(app, b, a)?;
        if !add.is_empty() || !remove.is_empty() {
            sync_labels(app, jid, add, remove);
        }
    }
    if let Some(n) = &note {
        app.store.set_note(jid, n.as_deref())?;
    }
    if let Some(a) = archived {
        sync_archive(app, jid, a);
    }
    if let Some(until) = muted {
        sync_mute(app, jid, until);
    }
    if let Some(p) = pinned {
        sync_pin(app, jid, p);
    }
    if unread == Some(true) {
        sync_unread(app, jid, true);
    }
    let chat = app.store.get_chat(jid)?;
    app.broadcast("chat", &chat);
    Ok(chat)
}

/// O número achado no WhatsApp; o de conversa trancada que quem pede não vê conta como não achado.
pub(crate) fn visible(app: &Shared, quem: Quem, found: Option<String>) -> R<Option<String>> {
    Ok(match found {
        Some(jid) if !app.hides(quem, &jid)? => Some(jid),
        _ => None,
    })
}

pub async fn check_contact(app: &Shared, quem: Quem, phone: &str) -> R<Value> {
    connected(app)?;
    let Some(jid) = visible(app, quem, app.wa.check_number(&phone_digits(phone)?).await?)? else { return Ok(json!({ "jid": null, "savedName": null })) };
    let saved = app.store.saved_name(&jid)?;
    Ok(json!({ "jid": jid, "savedName": saved }))
}

/// WhatsApp primeiro: se a conta recusar, nada muda aqui.
pub async fn save_contact(app: &Shared, quem: Quem, phone: &str, first_name: &str, last_name: Option<&str>) -> R<Value> {
    let digits = phone_digits(phone)?;
    let first = js_trim(first_name).to_string();
    let last = last_name.map(|l| js_trim(l).to_string()).unwrap_or_default();
    let full = [first.clone(), last].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    connected(app)?;
    let Some(jid) = visible(app, quem, app.wa.check_number(&digits).await?)? else { return Err(no_whatsapp()) };
    app.wa.sync_contact(&jid, &full, &first).await?;
    app.store.set_names(&jid, &inbox_core::inputs::NamesIn { saved: Some(full.clone()), push: None })?;
    if let Some(chat) = chat_of(app, &jid)? {
        app.broadcast("chat", &chat);
    }
    let phone = jid.split('@').next().unwrap_or("").to_string();
    Ok(json!({ "jid": jid, "name": full, "phone": phone }))
}

pub async fn delete_contact(app: &Shared, jid: &str) -> R<()> {
    connected(app)?;
    app.wa.remove_contact(jid).await?;
    if let Some(chat) = app.store.clear_saved_name(jid)? {
        app.broadcast("chat", &chat);
    }
    Ok(())
}

pub async fn mark_read(app: &Shared, jid: &str) -> R<()> {
    let was_marked = app.store.clear_marked_unread(jid)?;
    let keys = app.store.mark_read(jid)?;
    app.broadcast("chat", &chat_of(app, jid)?);
    if !was_marked && keys.is_empty() {
        return Ok(());
    }
    if app.wa.enabled() {
        let (a, b) = tokio::join!(app.wa.mark_read(&keys), app.wa.sync_unread(jid, false));
        if let Err(e) = a {
            warn("Recibo de leitura falhou", &e);
        }
        if let Err(e) = b {
            warn("Marcar como lida no celular falhou", &e);
        }
    }
    Ok(())
}

/// Apaga a conversa: celular primeiro (depois de apagar aqui some a última mensagem que o WhatsApp exige).
pub async fn delete_chat(app: &Shared, jid: &str) -> R<Value> {
    let mut synced = app.wa.enabled();
    if app.wa.enabled() {
        if let Err(e) = app.wa.sync_delete_chat(jid).await {
            synced = false;
            warn("Apagar a conversa no celular falhou", &e);
        }
    }
    app.store.delete_chat(jid)?;
    app.broadcast("reload", &Value::Null);
    Ok(json!({ "synced": synced }))
}

pub fn sync_unread(app: &Shared, jid: &str, unread: bool) {
    let jid = jid.to_string();
    background(app, if unread { "Marcar como não lida no celular falhou" } else { "Marcar como lida no celular falhou" }, move |a| async move { a.wa.sync_unread(&jid, unread).await });
}
pub fn sync_archive(app: &Shared, jid: &str, archived: bool) {
    let jid = jid.to_string();
    background(app, "Arquivar no celular falhou", move |a| async move { a.wa.set_archived(&jid, archived).await });
}
pub fn sync_mute(app: &Shared, jid: &str, until: Option<i64>) {
    let jid = jid.to_string();
    background(app, "Silenciar no celular falhou", move |a| async move { a.wa.set_muted(&jid, until).await });
}
pub fn sync_pin(app: &Shared, jid: &str, pinned: bool) {
    let jid = jid.to_string();
    background(app, "Fixar no celular falhou", move |a| async move { a.wa.set_chat_pinned(&jid, pinned).await });
}
pub fn sync_labels(app: &Shared, jid: &str, add: Vec<String>, remove: Vec<String>) {
    let jid = jid.to_string();
    background(app, "Etiquetas não sincronizadas com o celular", move |a| async move { a.wa.set_chat_labels(&jid, &add, &remove).await });
}

/// Diferença de etiquetas do WhatsApp entre duas versões da conversa.
pub fn label_diff(app: &Shared, before: &Chat, after: &Chat) -> R<(Vec<String>, Vec<String>)> {
    let diff = app.store.wa_label_diff(&ChatLabels::from(before), &ChatLabels::from(after))?;
    Ok((diff.add, diff.remove))
}

// ---- mensagens

const REVOKE_LIMIT_MS: i64 = 60 * 3_600_000;

pub async fn delete_message(app: &Shared, jid: &str, id: &str, mode: &str) -> R<bool> {
    let Some(r) = app.store.message_key(jid, id)? else { return Err(plain("Mensagem não encontrada.")) };
    if mode == "everyone" {
        if !r.from_me {
            return Err(plain("Só dá para apagar para todos as mensagens que você enviou."));
        }
        if now_ms() - r.at > REVOKE_LIMIT_MS {
            return Err(plain("O WhatsApp só deixa apagar para todos até cerca de 2 dias depois do envio. Use Apagar para mim."));
        }
        connected(app)?;
        app.wa.delete_for_everyone(&r).await?;
        if let Some(message) = app.store.mark_revoked(jid, id, None)? {
            app.broadcast("update", &json!({ "message": message, "chat": chat_of(app, jid)? }));
        }
        return Ok(true);
    }
    // Para mim: tenta sincronizar com o celular; sai deste computador de qualquer forma.
    let synced = connected(app).is_ok() && app.wa.delete_for_me(&r).await.is_ok();
    app.store.delete_message(jid, id)?;
    app.broadcast("remove", &json!({ "chatJid": jid, "id": id, "chat": chat_of(app, jid)? }));
    Ok(synced)
}

const FORWARDED_MANY: u32 = 5;

pub async fn forward(app: &Shared, from: &str, id: &str, to: &str) -> R<()> {
    let m = match app.store.get_message(from, id)? {
        Some(m) if !m.deleted => m,
        _ => return Err(plain("Esta mensagem não pode ser encaminhada.")),
    };
    let text = app.store.message_text(from, id)?.unwrap_or_default();
    let extra = app.store.message_extra(from, id)?;
    let ty = extra.as_ref().and_then(|e| e.get("type")).and_then(Value::as_str);
    if ty == Some("poll") {
        let e = extra.as_ref().unwrap();
        let question = e.get("question").and_then(Value::as_str).unwrap_or("").to_string();
        let options: Vec<String> = e.get("options").and_then(Value::as_array).map(|a| a.iter().filter_map(|o| o.as_str().map(String::from)).collect()).unwrap_or_default();
        let selectable = e.get("selectable").and_then(Value::as_f64);
        connected(app)?;
        app.wa.send_poll(to, &question, &options, selectable != Some(1.0)).await?;
        return Ok(());
    }
    if ty == Some("location") {
        let e = extra.as_ref().unwrap();
        let place = Place {
            lat: e.get("lat").and_then(Value::as_f64).unwrap_or(0.0),
            lng: e.get("lng").and_then(Value::as_f64).unwrap_or(0.0),
            name: e.get("name").and_then(Value::as_str).map(String::from),
            address: e.get("address").and_then(Value::as_str).map(String::from),
        };
        connected(app)?;
        app.wa.send_location(to, place).await?;
        return Ok(());
    }
    let cards: Vec<ContactCard> = m
        .contacts
        .as_ref()
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    let p = c.get("phones")?.as_array()?.first()?;
                    let phone = p.get("wa").and_then(Value::as_str).or_else(|| p.get("number").and_then(Value::as_str))?;
                    Some(ContactCard { name: c.get("name").and_then(Value::as_str).unwrap_or("").to_string(), phone: phone.to_string() })
                })
                .collect()
        })
        .unwrap_or_default();
    if !cards.is_empty() {
        connected(app)?;
        app.wa.send_contacts(to, &cards).await?;
        return Ok(());
    }
    if m.kind == "call" || m.kind == "system" {
        return Err(plain("Avisos e ligações não podem ser encaminhados."));
    }
    // Selo "Encaminhada" no destino: o score cresce a cada encaminhamento.
    let score = if m.forwarded == 2 { FORWARDED_MANY } else if m.forwarded == 1 { 2 } else { 1 };
    let media = m.media.as_ref();
    if media.and_then(|x| x.get("type")).and_then(Value::as_str) == Some("sticker") {
        let file = read_media(app, from, id, false).await?;
        let body = file.bytes().await.map_err(anyhow::Error::from)?;
        return send_media(app, to, OutgoingFile { body, mimetype: "image/webp".into(), file_name: "figurinha.webp".into(), sticker: true, ..Default::default() }, None, Some(score)).await;
    }
    let Some(media) = media else {
        connected(app)?;
        let link_preview = crate::link_preview::send_preview_async(&text).await;
        app.wa.send(to, &text, SendOptions { forwarding_score: Some(score), link_preview, ..Default::default() }).await?;
        return Ok(());
    };
    // Mídia: baixa (ou lê do cache) e envia de novo, com a mesma legenda.
    let file = read_media(app, from, id, false).await?;
    let body = file.bytes().await.map_err(anyhow::Error::from)?;
    static TAG: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r"^\[[^\]]+\]\s*").unwrap());
    let mut caption = tag.replace(&text, "").into_owned();
    let media_name = media.get("fileName").and_then(Value::as_str).filter(|n| !n.is_empty());
    if let Some(n) = media_name {
        if caption.starts_with(n) {
            caption = js_trim(&caption[n.len()..]).to_string();
        }
    }
    let out = OutgoingFile {
        body,
        mimetype: file.mimetype.clone(),
        file_name: file.file_name.clone().or_else(|| media_name.map(String::from)).unwrap_or_else(|| "arquivo".into()),
        caption: (!caption.is_empty()).then_some(caption),
        ptt: media.get("ptt").and_then(Value::as_bool).unwrap_or(false),
        seconds: media.get("seconds").and_then(Value::as_f64).map(|s| s as u32),
        ..Default::default()
    };
    send_media(app, to, out, None, Some(score)).await
}

// ---- respostas rápidas

/// Atalho do WhatsApp Business ("/Bom Dia") no formato do app ("bom-dia").
pub fn to_shortcut(raw: &str) -> String {
    let folded: String = raw.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect::<String>().to_lowercase();
    let mut out = String::new();
    let mut dash = false;
    for c in folded.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out.chars().take(30).collect()
}

/// Mesmo atalho atualiza o texto; novas vão ao fim (limite de 100).
pub fn merge_quick_replies(current: &[QuickReply], incoming: &[QuickReply]) -> (Vec<QuickReplyIn>, i64, i64) {
    let mut list: Vec<QuickReplyIn> = current.iter().map(|q| QuickReplyIn { shortcut: q.shortcut.clone(), text: q.text.clone() }).collect();
    let (mut added, mut updated) = (0, 0);
    for q in incoming {
        let shortcut = to_shortcut(&q.shortcut);
        let trimmed = js_trim(&q.text);
        let text: String = if trimmed.encode_utf16().count() > 4096 { String::from_utf16_lossy(&trimmed.encode_utf16().take(4096).collect::<Vec<_>>()) } else { trimmed.to_string() };
        if shortcut.is_empty() || text.is_empty() {
            continue;
        }
        if let Some(same) = list.iter_mut().find(|x| x.shortcut == shortcut) {
            if same.text != text {
                same.text = text;
                updated += 1;
            }
        } else if list.len() < 100 {
            list.push(QuickReplyIn { shortcut, text });
            added += 1;
        }
    }
    (list, added, updated)
}

// ---- configurações

pub async fn save_settings(app: &Shared, s: crate::schemas::SettingsIn) -> R<()> {
    if let Some(prefs) = s.prefs {
        crate::prefs::save(&app.store, prefs)?;
        // Sem a opção as rotas da câmera deixam de responder: ela não pode ficar ligada sem ter como desligar.
        if !app.store.video_calls() {
            app.wa.release_camera();
        }
    }
    let st = &app.store;
    if let Some(k) = &s.jev {
        st.set_setting("jev_api_key", k.as_deref())?;
    }
    if let Some(k) = &s.groq {
        st.set_setting("groq_api_key", k.as_deref())?;
    }
    if let Some(k) = &s.anthropic {
        st.set_setting("anthropic_api_key", k.as_deref())?;
    }
    let flag = |b: bool| if b { "1" } else { "0" };
    if let Some(b) = s.auto_transcribe {
        st.set_setting("auto_transcribe", Some(flag(b)))?;
    }
    if let Some(b) = s.auto_summarize {
        st.set_setting("auto_summarize", Some(flag(b)))?;
    }
    if let Some(k) = &s.deepseek {
        st.set_setting("deepseek_api_key", k.as_deref())?;
        // A tela de IA mostra se a chave existe: reenvia o estado dela.
        app.ai.broadcast_state();
    }
    if let Some(b) = s.auto_classify {
        st.set_setting("auto_classify", Some(flag(b)))?;
    }
    if let Some(p) = &s.classify_provider {
        st.set_setting("classify_provider", Some(p))?;
    }
    if let Some(l) = &s.translate_lang {
        st.set_setting("translate_lang", Some(l))?;
    }
    if let Some(b) = s.auto_translate {
        st.set_setting("auto_translate", Some(flag(b)))?;
    }
    app.broadcast("state", &app.public_state());
    Ok(())
}

// ---- arquivos de saída

pub(crate) async fn export_chat(app: &Shared, jid: &str, with_media: bool) -> R<ExportFile> {
    let Some(chat) = chat_of(app, jid)? else { return Err(plain("Conversa não encontrada.")) };
    let rows = app.store.export_rows(jid)?;
    // Mídia do cache (ou baixada do WhatsApp); a que expirou fica marcada no texto em vez de derrubar o export.
    let mut loaded: HashMap<String, Vec<u8>> = HashMap::new();
    if with_media {
        for r in &rows {
            if r.media.is_none() || r.deleted {
                continue;
            }
            if let Ok(f) = read_media(app, jid, &r.id, false).await {
                if let Ok(body) = f.bytes().await {
                    loaded.insert(r.id.clone(), body);
                }
            }
        }
    }
    let name = chat.name.clone();
    let out = tokio::task::spawn_blocking(move || crate::export::export_chat(&name, &rows, with_media, now_ms(), &mut |id| loaded.remove(id))).await.map_err(anyhow::Error::from)?;
    Ok(out)
}

/// Cópia consistente do banco (`vacuum into`), lida e apagada em seguida. Com `hide_locked`, sem as trancadas.
pub async fn backup(app: &Shared, hide_locked: bool) -> R<Vec<u8>> {
    let store = app.store.clone();
    let file = std::env::temp_dir().join(format!("whatsapp-inbox-backup-{}-{}.db", std::process::id(), now_ms()));
    let target = file.clone();
    let made = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let any_locked = store.any_locked()?;
        let conn = store.read();
        conn.execute("vacuum into ?1", [target.to_string_lossy().as_ref()])?;
        drop(conn);
        if hide_locked && any_locked {
            Store::drop_locked_from(&target)?;
        }
        Ok(())
    })
    .await
    .map_err(anyhow::Error::from)?;
    let body = match made {
        Ok(()) => tokio::fs::read(&file).await.map_err(anyhow::Error::from),
        Err(e) => Err(e),
    };
    let _ = tokio::fs::remove_file(&file).await;
    Ok(body?)
}

/// Voucher em PDF vira rascunho pendente da conversa.
pub(crate) async fn propose_voucher(app: &Shared, jid: &str, caption: String, voucher: crate::voucher::Voucher) -> R<Chat> {
    let dir = app.dist_dir.join("voucher");
    let (body, file_name) = tokio::task::spawn_blocking(move || crate::voucher::render_voucher_pdf(&dir, &voucher)).await.map_err(anyhow::Error::from)??;
    let draft = inbox_core::inputs::PendingDraftIn {
        text: caption,
        quoted_id: None,
        media: Some(inbox_core::inputs::PendingDraftMedia { body, mimetype: "application/pdf".into(), file_name }),
        source: "claude".into(),
    };
    let chat = app.store.set_pending_draft(jid, &draft, None)?;
    app.broadcast("chat", &chat);
    Ok(chat.map(Ok).unwrap_or_else(|| Err(plain("Conversa não encontrada.")))?)
}

pub async fn reset(app: &Shared, reconnect: bool) -> R<()> {
    app.store.clear_conversations()?;
    app.broadcast("reload", &Value::Null);
    if reconnect {
        connected(app)?;
        app.wa.logout().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atalhos_e_numeros() {
        assert_eq!(to_shortcut("/Bom Dia!"), "bom-dia");
        assert_eq!(to_shortcut("  Ação  Rápida "), "acao-rapida");
        assert_eq!(phone_digits("(11) 99999-0000").unwrap(), "5511999990000");
        assert_eq!(phone_digits("+1 415 555 0100").unwrap(), "14155550100");
        assert!(phone_digits("123").is_err());
    }
}
