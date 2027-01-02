//! Provas que o CI pede por variável de ambiente, no mesmo executável que vai para o usuário.
use crate::{dados, fases};
use gpui::{UniformListScrollHandle, Window, point, px};
use inbox_core::inputs::{ChatPatch, IncomingMessage};
use inbox_core::js::now_ms;
use inbox_server::actions;
use inbox_server::app::Shared;
use serde_json::json;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Só vale com a pasta de dados trocada: prova que grava nunca roda sobre a pasta real da pessoa.
pub fn pedida(nome: &str) -> Option<OsString> {
    std::env::var_os("INBOX_USER_DATA").and_then(|_| std::env::var_os(nome))
}

/// Fixa uma conversa pela mesma ação que o `PATCH` do app atual chama. Devolve o jid.
pub async fn fixa_uma(app: &Shared, usuario: &Path, pasta: &Path) -> Option<String> {
    let jid = dados::conversas(usuario, pasta).ok()?.into_iter().filter(|c| c.fixada_em.is_none()).max_by_key(|c| c.em)?.jid;
    match actions::update_chat(app, &jid, ChatPatch { pinned: Some(true), ..Default::default() }, None).await {
        Ok(_) => Some(jid),
        Err(e) => {
            fases::marca(&format!("ação pelo domínio: falhou ({})", e.message));
            fases::grava();
            None
        }
    }
}

/// A cada vez que o arquivo `pedido` aparece, grava no banco fictício uma mensagem recebida na conversa
/// escrita nele e avisa como a conexão do WhatsApp avisaria. Nada sai da máquina.
pub async fn recebe_ficticias(app: Shared, pedido: PathBuf) {
    for vez in 1.. {
        let jid = loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            match std::fs::read_to_string(&pedido) {
                // Pedido que não sai do disco não vale: seria atendido de novo a cada volta.
                Ok(t) if !t.trim().is_empty() && std::fs::remove_file(&pedido).is_ok() => break t.trim().to_string(),
                _ => {}
            }
        };
        let mensagem = IncomingMessage {
            raw_jid: jid.clone(),
            chat_jid: jid,
            id: format!("CHEGOU{vez}"),
            at: now_ms(),
            text: "Mensagem fictícia que acabou de chegar".into(),
            kind: "text".into(),
            ..Default::default()
        };
        let resultado = match app.store.add_message(&mensagem, true) {
            Ok(Some(m)) => {
                app.broadcast("message", &json!({ "message": m.message, "chat": m.chat }));
                "ok".to_string()
            }
            Ok(None) => "já existia".to_string(),
            Err(e) => format!("falhou ({e})"),
        };
        fases::marca(&format!("mensagem recebida {vez}: {resultado}"));
        fases::grava();
    }
}

/// Rola as conversas até o fim e volta, em 400 quadros de 180 px, e anota o intervalo entre quadros.
pub fn rolagem(window: &mut Window, alca: UniformListScrollHandle) {
    rola(window, alca, Instant::now(), Vec::new());
}

fn rola(window: &mut Window, alca: UniformListScrollHandle, antes: Instant, mut quadros: Vec<f64>) {
    let base = alca.0.borrow().base_handle.clone();
    let passo = if quadros.len() < 200 { -180. } else { 180. };
    base.set_offset(point(px(0.), base.offset().y + px(passo)));
    window.refresh();
    window.on_next_frame(move |window, _| {
        quadros.push(antes.elapsed().as_secs_f64() * 1000.);
        if quadros.len() < 400 {
            return rola(window, alca, Instant::now(), quadros);
        }
        quadros.sort_by(f64::total_cmp);
        fases::marca(&format!("rolagem: mediana {:.1} ms, p95 {:.1} ms, pior {:.1} ms por quadro; fim", quadros[200], quadros[380], quadros[399]));
        fases::grava();
    });
}
