//! O domínio do Inbox (banco, regras e eventos do `inbox-server`) no mesmo processo da janela: o nativo chama
//! `actions::*` direto e ouve os eventos tipados, sem HTTP no meio. Só sobe para quem segura a trava da pasta.
use crate::{Leitura, dados, fases};
use inbox_core::inputs::ChatPatch;
use inbox_server::evento::Evento;
use inbox_server::{Config, actions, chat_lock, lock};
use std::path::Path;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// Sobe o domínio e fica relendo a lista a cada mudança, até a janela fechar. Falha ao subir não derruba a janela:
/// o nativo continua só lendo.
pub fn roda(usuario: &Path, pasta: &Path, envia: &async_channel::Sender<Leitura>) {
    let tarefas = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(t) => t,
        Err(e) => return falhou(&e.to_string()),
    };
    tarefas.block_on(async {
        let config = Config {
            port: 0,
            data_dir: pasta.to_path_buf(),
            // O nativo não serve página: a pasta não existe.
            dist_dir: pasta.join("dist"),
            // Conectar ao WhatsApp é a tarefa 11 (conta real), ainda não liberada.
            wa_disabled: true,
            mcp_entry: None,
            mcp_file: usuario.join("mcp.json"),
            audio: None,
            camera: None,
            lock: Some(lock::AppLock::open(usuario.join(lock::FILE), lock::default_clock())),
            chat_lock: Some(chat_lock::ChatLock::open(usuario.join(chat_lock::FILE), lock::default_clock())),
        };
        let no_ar = match inbox_server::start(config).await {
            Ok(n) => n,
            Err(e) => return falhou(&e.to_string()),
        };
        let mut eventos = no_ar.events();
        fases::marca("domínio no ar");
        fases::grava();
        let prova = if std::env::var_os("NATIVO_PROVA_DOMINIO").is_some() { fixa_a_segunda(&no_ar.state, usuario, pasta).await } else { None };
        loop {
            let mut provou = false;
            let mut mudou = match eventos.recv().await {
                Ok(e) => olha(&e.evento, prova.as_deref(), &mut provou),
                Err(RecvError::Lagged(_)) => true,
                Err(RecvError::Closed) => break,
            };
            // Uma rajada de eventos vira uma leitura só.
            loop {
                match eventos.try_recv() {
                    Ok(e) => mudou |= olha(&e.evento, prova.as_deref(), &mut provou),
                    Err(TryRecvError::Lagged(_)) => mudou = true,
                    Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                }
            }
            if !mudou {
                continue;
            }
            let (u, p) = (usuario.to_path_buf(), pasta.to_path_buf());
            // Leitura que falha (banco ocupado por um instante) não apaga a lista da tela: a próxima mudança relê.
            if let Ok(Ok(lista)) = tokio::task::spawn_blocking(move || dados::conversas(&u, &p)).await {
                if envia.send(Ok(lista)).await.is_err() {
                    break;
                }
            }
            if provou {
                fases::marca("ação pelo domínio: ok");
                fases::grava();
            }
        }
    });
}

fn falhou(erro: &str) {
    fases::marca(&format!("domínio não subiu: {erro}"));
    fases::grava();
}

/// O evento muda a lista de conversas? `provou` vira verdadeiro quando é a conversa da prova.
fn olha(evento: &Evento, prova: Option<&str>, provou: &mut bool) -> bool {
    if let (Evento::Conversa(c), Some(jid)) = (evento, prova) {
        *provou |= c["jid"] == jid && !c["pinnedAt"].is_null();
    }
    matches!(evento, Evento::Conversa(_) | Evento::Mensagem(_) | Evento::Mudanca(_) | Evento::Remocao(_) | Evento::Recarga(_))
}

/// Prova do CI: fixa a segunda conversa da lista pela mesma ação que o `PATCH` do app atual chama. Devolve o jid.
async fn fixa_a_segunda(app: &inbox_server::app::Shared, usuario: &Path, pasta: &Path) -> Option<String> {
    let jid = dados::conversas(usuario, pasta).ok()?.get(1)?.jid.clone();
    match actions::update_chat(app, &jid, ChatPatch { pinned: Some(true), ..Default::default() }, None).await {
        Ok(_) => Some(jid),
        Err(e) => {
            fases::marca(&format!("ação pelo domínio: falhou ({})", e.message));
            fases::grava();
            None
        }
    }
}
