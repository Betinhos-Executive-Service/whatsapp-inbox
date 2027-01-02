//! O domínio do Inbox (banco, regras e eventos do `inbox-server`) no mesmo processo da janela: o nativo chama
//! `actions::*` direto e ouve os eventos tipados, sem HTTP no meio. Só sobe para quem segura a trava da pasta.
use crate::modelo::Novidade;
use crate::{dados, fases};
use inbox_core::inputs::{ChatPatch, IncomingMessage};
use inbox_server::evento::Evento;
use inbox_server::{Config, actions, chat_lock, lock};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// Acima disto, ler a lista inteira sai mais barato que ler conversa por conversa.
const UMA_A_UMA: usize = 20;

/// Sobe o domínio e passa à tela só a conversa que mudou, até a janela fechar. Falha ao subir não derruba a janela:
/// o nativo continua só lendo.
pub fn roda(usuario: &Path, pasta: &Path, envia: &async_channel::Sender<Novidade>) {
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
        let prova = if std::env::var_os("NATIVO_PROVA_DOMINIO").is_some() { fixa_uma(&no_ar.state, usuario, pasta).await } else { None };
        if let Some(pedido) = std::env::var_os("NATIVO_PROVA_MENSAGEM") {
            tokio::spawn(recebe_ficticias(no_ar.state.clone(), pedido.into()));
        }
        let mut mudou = Mudou::default();
        loop {
            let evento = if mudou.nada() {
                eventos.recv().await
            } else {
                // A leitura anterior falhou: tenta de novo mesmo sem evento.
                match tokio::time::timeout(Duration::from_secs(1), eventos.recv()).await {
                    Ok(e) => e,
                    Err(_) => Err(RecvError::Lagged(0)),
                }
            };
            match evento {
                Ok(e) => mudou.anota(&e.evento),
                Err(RecvError::Lagged(0)) => {}
                Err(RecvError::Lagged(_)) => mudou.tudo = true,
                Err(RecvError::Closed) => break,
            }
            // Uma rajada de eventos vira uma leitura só.
            loop {
                match eventos.try_recv() {
                    Ok(e) => mudou.anota(&e.evento),
                    Err(TryRecvError::Lagged(_)) => mudou.tudo = true,
                    Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                }
            }
            if mudou.nada() {
                continue;
            }
            let provou = prova.as_ref().is_some_and(|jid| mudou.jids.contains(jid));
            let (u, p, m) = (usuario.to_path_buf(), pasta.to_path_buf(), mudou.clone());
            // Leitura que falha (banco ocupado por um instante) não apaga a lista da tela.
            let Ok(Ok(novidades)) = tokio::task::spawn_blocking(move || m.le(&u, &p)).await else { continue };
            mudou = Mudou::default();
            for n in novidades {
                if envia.send(n).await.is_err() {
                    return;
                }
            }
            if provou {
                fases::marca("ação pelo domínio: ok");
                fases::grava();
            }
        }
    });
}

/// O que mudou desde a última leitura que deu certo.
#[derive(Clone, Default)]
struct Mudou {
    tudo: bool,
    jids: BTreeSet<String>,
}

impl Mudou {
    fn nada(&self) -> bool {
        !self.tudo && self.jids.is_empty()
    }

    fn anota(&mut self, evento: &Evento) {
        let jid = match evento {
            Evento::Conversa(c) => &c["jid"],
            Evento::Mensagem(m) | Evento::Mudanca(m) | Evento::Remocao(m) => {
                [&m["chat"]["jid"], &m["chatJid"], &m["message"]["chatJid"]].into_iter().find(|v| v.is_string()).unwrap_or(&Value::Null)
            }
            Evento::Recarga(_) | Evento::PastaTrancada(_) | Evento::ConversaOculta(_) | Evento::Lembrete(_) => &Value::Null,
            _ => return,
        };
        match jid.as_str() {
            Some(jid) => self.jids.extend([jid.to_string()]),
            None => self.tudo = true,
        }
    }

    fn le(&self, usuario: &Path, pasta: &Path) -> Result<Vec<Novidade>, dados::Falha> {
        if self.tudo || self.jids.len() > UMA_A_UMA {
            return Ok(vec![Novidade::Lista(Ok(dados::conversas(usuario, pasta)?))]);
        }
        self.jids.iter().map(|jid| Ok(Novidade::Conversa { jid: jid.clone(), conversa: dados::conversa(pasta, jid)? })).collect()
    }
}

fn falhou(erro: &str) {
    fases::marca(&format!("domínio não subiu: {erro}"));
    fases::grava();
}

/// Prova do CI: fixa uma conversa pela mesma ação que o `PATCH` do app atual chama. Devolve o jid.
async fn fixa_uma(app: &inbox_server::app::Shared, usuario: &Path, pasta: &Path) -> Option<String> {
    let mut conversas = dados::conversas(usuario, pasta).ok()?;
    conversas.sort_by_key(|c| std::cmp::Reverse((c.fixada_em, c.em)));
    let jid = conversas.get(1)?.jid.clone();
    match actions::update_chat(app, &jid, ChatPatch { pinned: Some(true), ..Default::default() }, None).await {
        Ok(_) => Some(jid),
        Err(e) => {
            fases::marca(&format!("ação pelo domínio: falhou ({})", e.message));
            fases::grava();
            None
        }
    }
}

/// Prova do CI: a cada vez que o arquivo `pedido` aparece, grava no banco fictício uma mensagem recebida na conversa
/// escrita nele e avisa como a conexão do WhatsApp avisaria. Nada sai da máquina.
async fn recebe_ficticias(app: inbox_server::app::Shared, pedido: PathBuf) {
    for vez in 1.. {
        let jid = loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            match std::fs::read_to_string(&pedido) {
                Ok(t) if !t.trim().is_empty() => break t.trim().to_string(),
                _ => {}
            }
        };
        let _ = std::fs::remove_file(&pedido);
        let mensagem = IncomingMessage {
            raw_jid: jid.clone(),
            chat_jid: jid,
            id: format!("CHEGOU{vez}"),
            at: crate::modelo::hora::agora_ms(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evento_diz_qual_conversa_reler() {
        let mut m = Mudou::default();
        m.anota(&Evento::Presenca(json!({ "jid": "0" })));
        assert!(m.nada());
        m.anota(&Evento::Conversa(json!({ "jid": "1" })));
        m.anota(&Evento::Mensagem(json!({ "message": { "chatJid": "2" }, "chat": { "jid": "2" } })));
        m.anota(&Evento::Remocao(json!({ "chatJid": "3", "chat": null })));
        assert_eq!(m.jids.iter().collect::<Vec<_>>(), ["1", "2", "3"]);
        assert!(!m.tudo);
        m.anota(&Evento::Recarga(Value::Null));
        assert!(m.tudo);
    }
}
