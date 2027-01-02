//! O domínio do Inbox (banco, regras e eventos do `inbox-server`) no mesmo processo da janela: o nativo chama
//! `actions::*` direto e ouve os eventos tipados, sem HTTP no meio. Só sobe para quem segura a trava da pasta.
use crate::modelo::{Novidade, Pedido};
use crate::{dados, fases, prova};
use inbox_server::app::Shared;
use inbox_server::evento::Evento;
use inbox_server::{Config, actions, chat_lock, lock};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// Acima disto, ler a lista inteira sai mais barato que ler conversa por conversa.
const UMA_A_UMA: usize = 20;

/// Sobe o domínio e passa à tela só a conversa que mudou, até a janela fechar. Falha ao subir não derruba a janela:
/// o nativo continua só lendo.
pub fn roda(usuario: &Path, pasta: &Path, envia: &async_channel::Sender<Novidade>, pedidos: async_channel::Receiver<Pedido>) {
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
        tokio::spawn(atende(no_ar.state.clone(), pedidos));
        let fixada = if prova::pedida("NATIVO_PROVA_DOMINIO").is_some() { prova::fixa_uma(&no_ar.state, usuario, pasta).await } else { None };
        if let Some(pedido) = prova::pedida("NATIVO_PROVA_MENSAGEM") {
            tokio::spawn(prova::recebe_ficticias(no_ar.state.clone(), pedido.into()));
        }
        let mut mudou = Mudou::default();
        loop {
            // Sobrou algo para ler: a leitura anterior falhou e é tentada de novo mesmo sem evento.
            let espera = if mudou.nada() { Duration::MAX } else { Duration::from_secs(1) };
            match tokio::time::timeout(espera, eventos.recv()).await {
                Err(_) => {}
                Ok(Ok(e)) => mudou.anota(&e.evento),
                Ok(Err(RecvError::Lagged(_))) => mudou.tudo = true,
                Ok(Err(RecvError::Closed)) => break,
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
            let (u, p, m) = (usuario.to_path_buf(), pasta.to_path_buf(), mudou.clone());
            // Leitura que falha (banco ocupado por um instante) não apaga a lista da tela.
            let Ok(Ok(novidades)) = tokio::task::spawn_blocking(move || m.le(&u, &p)).await else { continue };
            mudou = Mudou::default();
            let provou = fixada.as_ref().is_some_and(|jid| novidades.iter().any(|n| mostra_fixada(n, jid)));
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

/// Faz o que a tela pede, na ordem. O resultado volta a ela como evento.
async fn atende(app: Shared, pedidos: async_channel::Receiver<Pedido>) {
    while let Ok(pedido) = pedidos.recv().await {
        let resultado = match pedido {
            Pedido::MarcaLida(jid) => actions::mark_read(&app, &jid).await,
        };
        if let Err(e) = resultado {
            fases::marca(&format!("marcar como lida: falhou ({})", e.message));
            fases::grava();
        }
    }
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
        dados::sem_senha(usuario)?;
        self.jids.iter().map(|jid| Ok(Novidade::Conversa { jid: jid.clone(), conversa: dados::conversa(pasta, jid)? })).collect()
    }
}

/// A leitura que vai para a tela já traz a conversa fixada?
fn mostra_fixada(novidade: &Novidade, jid: &str) -> bool {
    match novidade {
        Novidade::Conversa { conversa: Some(c), .. } => c.jid == jid && c.fixada_em.is_some(),
        Novidade::Lista(Ok(conversas)) => conversas.iter().any(|c| c.jid == jid && c.fixada_em.is_some()),
        _ => false,
    }
}

fn falhou(erro: &str) {
    fases::marca(&format!("domínio não subiu: {erro}"));
    fases::grava();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
