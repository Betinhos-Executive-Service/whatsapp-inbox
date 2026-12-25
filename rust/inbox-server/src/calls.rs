//! Chamadas de voz e vídeo: as rotas de `docs/features/chamadas-voz-video/contrato.md` (só o servidor Rust tem).
//! Sem WhatsApp conectado as ações dão 503, como as de envio; 409 se já há chamada; 400 em grupo.

use inbox_core::calls::{Call, CallFailure};
use inbox_core::wa::{SendOptions, WA_NOT_CONNECTED_ERROR};
use serde_json::{Value, json};

use crate::actions::R;
use crate::app::Shared;
use crate::http::{ApiResult, HttpError, json};
use crate::routes::Ctx;
use crate::schemas as sc;

/// `GET /api/calls`: o que a interface usa para decidir se mostra Ligar e a faixa.
pub fn info(ctx: &Ctx) -> Value {
    let app = &ctx.app;
    if !supported(app) {
        return json!({ "supported": false, "current": Value::Null, "devices": [], "device": Value::Null });
    }
    let (devices, device) = app.wa.call_devices();
    json!({ "supported": true, "current": app.wa.current_call().and_then(|c| app.call_view(&c, ctx.locked_hidden())), "devices": devices, "device": device })
}

/// Página do `GET /api/calls/history`. Lê só o banco: vale mesmo sem WhatsApp conectado.
pub const HISTORY_PAGE: i64 = 50;

fn supported(app: &Shared) -> bool {
    app.wa.enabled() && app.wa.calls_supported()
}

/// Status HTTP de uma falha esperada de chamada.
pub fn status_of(f: CallFailure) -> u16 {
    match f {
        CallFailure::Busy | CallFailure::NotAnswered | CallFailure::NoVideo | CallFailure::RequestGone => 409,
        CallFailure::Group | CallFailure::InvalidJid => 400,
        CallFailure::NotFound => 404,
        CallFailure::Unsupported => 501,
    }
}

fn http(f: CallFailure) -> HttpError {
    HttpError::new(status_of(f), f.to_string())
}

fn fail(e: anyhow::Error) -> HttpError {
    match e.downcast_ref::<CallFailure>() {
        Some(f) => http(*f),
        None => HttpError::from(e),
    }
}

/// O recurso existe neste app (501 se não). Encerrar uma chamada só precisa disto: sem conexão ela acaba localmente.
fn available(app: &Shared) -> R<()> {
    if !supported(app) {
        return Err(http(CallFailure::Unsupported));
    }
    Ok(())
}

/// Recurso existe e o WhatsApp está conectado (503 como nas rotas de envio).
fn ready(app: &Shared) -> R<()> {
    available(app)?;
    if !app.wa.state().is_connected() {
        return Err(HttpError::new(503, WA_NOT_CONNECTED_ERROR));
    }
    Ok(())
}

/// Chamada em grupo: 400.
fn not_group(jid: &str) -> R<()> {
    if inbox_wa::jid::is_group(jid) {
        return Err(http(CallFailure::Group));
    }
    Ok(())
}

/// O MCP não tem as rotas da câmera.
fn not_mcp(ctx: &Ctx) -> R<()> {
    if ctx.from_mcp() { Err(HttpError::new(404, "Rota não encontrada.")) } else { Ok(()) }
}

/// O que liga a câmera: só a página pede, com a opção ligada e o app desbloqueado.
fn camera_allowed(ctx: &Ctx) -> R<()> {
    let app = &ctx.app;
    not_mcp(ctx)?;
    // O `guard` deixa passar escrita sem `Origin` (processo local): ela não liga a câmera.
    if !crate::video::from_page(app, &ctx.headers) {
        return Err(HttpError::new(403, "Origem não permitida."));
    }
    available(app)?;
    if !app.store.video_calls() {
        return Err(http(CallFailure::Unsupported));
    }
    if app.lock.locked() {
        return Err(HttpError::new(423, "O app está bloqueado."));
    }
    ready(app)
}

/// `POST /api/chats/:jid/call`.
pub async fn start(ctx: &mut Ctx, jid: &str) -> ApiResult {
    let app = &ctx.app.clone();
    let video = sc::call_start(&ctx.body().await?)?;
    not_group(jid)?;
    if video { camera_allowed(ctx)? } else { ready(app)? }
    if app.wa.current_call().is_some() {
        return Err(http(CallFailure::Busy));
    }
    json(&app.wa.start_call(jid, video).await.map_err(fail)?)
}

/// `POST /api/calls/:id/{accept,reject,hangup,mute,camera,video}`; `None` = verbo desconhecido.
pub async fn act(ctx: &mut Ctx, id: &str, verb: &str) -> Option<ApiResult> {
    match verb {
        "accept" | "reject" | "hangup" | "mute" => Some(run(ctx, id, verb).await),
        "camera" | "video" => Some(picture(ctx, id, verb).await),
        _ => None,
    }
}

/// Câmera da chamada e pedido de vídeo.
async fn picture(ctx: &mut Ctx, id: &str, verb: &str) -> ApiResult {
    let body = ctx.body().await?;
    let app = ctx.app.clone();
    let call = if verb == "camera" {
        let (on, device) = sc::call_camera(&body)?;
        if on {
            camera_allowed(ctx)?;
        } else {
            // Desligar vale sempre, mesmo com a opção desligada ou o app bloqueado.
            not_mcp(ctx)?;
            available(&app)?;
        }
        app.wa.call_camera(id, on, device.as_deref()).await
    } else {
        let accept = sc::call_video(&body)?;
        camera_allowed(ctx)?;
        app.wa.call_video_request(id, accept).await
    }
    .map_err(fail)?;
    json(&app.call_view(&call, ctx.locked_hidden()))
}

async fn run(ctx: &mut Ctx, id: &str, verb: &str) -> ApiResult {
    let app = ctx.app.clone();
    let id = id.to_owned();
    // O corpo é validado antes de olhar a conexão: pedido malformado é 400 de qualquer jeito.
    let (message, flag) = match verb {
        "reject" => (sc::call_reject(&ctx.body().await?)?, false),
        "mute" => (None, sc::call_mute(&ctx.body().await?)?),
        // Atendida de fora da tela ou com o app bloqueado, a de vídeo só recebe.
        "accept" => (None, sc::call_accept(&ctx.body().await?)? && camera_allowed(ctx).is_ok()),
        _ => (None, false),
    };
    if verb == "hangup" { available(&app)? } else { ready(&app)? }
    let call: Call = match verb {
        "accept" => app.wa.accept_call(&id, flag).await,
        "reject" => app.wa.reject_call(&id).await,
        "hangup" => app.wa.hangup_call(&id).await,
        _ => app.wa.mute_call(&id, flag).await,
    }
    .map_err(fail)?;
    if let Some(text) = message {
        // A recusa já valeu; se o texto não sair, a tela segue e o erro vai para o log.
        if let Err(e) = app.wa.send(&call.chat_jid, &text, SendOptions::default()).await {
            eprintln!("[chamadas] recusa sem mensagem enviada: {e}");
        }
    }
    json(&app.call_view(&call, ctx.locked_hidden()))
}

/// `POST /api/calls/device`.
pub async fn device(ctx: &mut Ctx) -> ApiResult {
    let app = ctx.app.clone();
    let id = sc::call_device(&ctx.body().await?)?;
    ready(&app)?;
    let chosen = app.wa.set_call_device(id.as_deref()).map_err(fail)?;
    json(&json!({ "device": chosen }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falhas_viram_status() {
        assert_eq!(status_of(CallFailure::Busy), 409);
        assert_eq!(status_of(CallFailure::Group), 400);
        assert_eq!(status_of(CallFailure::InvalidJid), 400);
        assert_eq!(status_of(CallFailure::NotFound), 404);
        let e = fail(anyhow::Error::from(CallFailure::Busy));
        assert_eq!((e.status.as_u16(), e.message.as_str()), (409, "Já existe uma chamada em andamento."));
        assert_eq!(fail(anyhow::anyhow!("falhou")).status.as_u16(), 500);
    }

    #[test]
    fn grupo_e_400_e_individual_passa() {
        let e = not_group("120363000000000000@g.us").unwrap_err();
        assert_eq!((e.status.as_u16(), e.message.as_str()), (400, "Chamadas em grupo não são suportadas."));
        assert!(not_group("5521999999999@s.whatsapp.net").is_ok());
        assert!(not_group("123@lid").is_ok());
    }
}
