//! Eventos ao vivo do domínio, tipados: o que a tela nativa recebe direto e o que o SSE escreve em texto.
//!
//! O dado de cada evento é o mesmo JSON do contrato HTTP (`tests/api-contract.json`): quem consome no mesmo
//! processo casa pela variante e lê os campos; quem consome por HTTP recebe `Emitido::sse`, byte a byte o
//! texto que `/api/events` sempre mandou.

use std::sync::Arc;

use serde_json::Value;

/// Marca (comentário SSE) na frente dos eventos de conversa trancada: `http::events` não os entrega ao MCP.
pub const LOCKED_MARK: &str = ": trancada\n";

/// Um evento do domínio. O nome no SSE é o de `nome()`.
#[derive(Clone, Debug, PartialEq)]
pub enum Evento {
    /// `connection`: estado da conexão com o WhatsApp.
    Conexao(Value),
    /// `chat`: a conversa mudou (o objeto inteiro).
    Conversa(Value),
    /// `message`: mensagem nova, com a conversa.
    Mensagem(Value),
    /// `update`: mensagem existente mudou (apagada, editada, reação, entrega).
    Mudanca(Value),
    /// `remove`: mensagem saiu da conversa.
    Remocao(Value),
    /// `presence`: digitando, gravando, visto por último.
    Presenca(Value),
    /// `call`: a chamada mudou de fase.
    Ligacao(Value),
    /// `reload`: a tela deve ler tudo de novo.
    Recarga(Value),
    /// `reminder`: lembrete venceu.
    Lembrete(Value),
    /// `ping`: batida para a conexão do SSE não cair.
    Batida(Value),
    /// `state`: estado público do app (preferências, etiquetas, conexão).
    Estado(Value),
    /// `lock`: bloqueio por senha.
    Bloqueio(Value),
    /// `locked-folder`: a pasta de conversas trancadas abriu ou fechou.
    PastaTrancada(Value),
    /// `chat-hidden`: a conversa foi trancada e some de quem não pode vê-la.
    ConversaOculta(Value),
    /// `transcript`: transcrição de áudio pronta.
    Transcricao(Value),
    /// `ai`: resultado da classificação.
    Ia(Value),
    /// `audio-status`: andamento da transcrição.
    EstadoDoAudio(Value),
    /// `audio-summary`: resumo do áudio.
    ResumoDoAudio(Value),
    /// Nome que esta lista ainda não conhece: segue para a tela como veio.
    Outro { nome: String, dado: Value },
}

impl Evento {
    pub fn de(nome: &str, dado: Value) -> Self {
        match nome {
            "connection" => Self::Conexao(dado),
            "chat" => Self::Conversa(dado),
            "message" => Self::Mensagem(dado),
            "update" => Self::Mudanca(dado),
            "remove" => Self::Remocao(dado),
            "presence" => Self::Presenca(dado),
            "call" => Self::Ligacao(dado),
            "reload" => Self::Recarga(dado),
            "reminder" => Self::Lembrete(dado),
            "ping" => Self::Batida(dado),
            "state" => Self::Estado(dado),
            "lock" => Self::Bloqueio(dado),
            "locked-folder" => Self::PastaTrancada(dado),
            "chat-hidden" => Self::ConversaOculta(dado),
            "transcript" => Self::Transcricao(dado),
            "ai" => Self::Ia(dado),
            "audio-status" => Self::EstadoDoAudio(dado),
            "audio-summary" => Self::ResumoDoAudio(dado),
            _ => Self::Outro { nome: nome.to_string(), dado },
        }
    }

    pub fn nome(&self) -> &str {
        match self {
            Self::Conexao(_) => "connection",
            Self::Conversa(_) => "chat",
            Self::Mensagem(_) => "message",
            Self::Mudanca(_) => "update",
            Self::Remocao(_) => "remove",
            Self::Presenca(_) => "presence",
            Self::Ligacao(_) => "call",
            Self::Recarga(_) => "reload",
            Self::Lembrete(_) => "reminder",
            Self::Batida(_) => "ping",
            Self::Estado(_) => "state",
            Self::Bloqueio(_) => "lock",
            Self::PastaTrancada(_) => "locked-folder",
            Self::ConversaOculta(_) => "chat-hidden",
            Self::Transcricao(_) => "transcript",
            Self::Ia(_) => "ai",
            Self::EstadoDoAudio(_) => "audio-status",
            Self::ResumoDoAudio(_) => "audio-summary",
            Self::Outro { nome, .. } => nome.as_str(),
        }
    }

    pub fn dado(&self) -> &Value {
        match self {
            Self::Conexao(d)
            | Self::Conversa(d)
            | Self::Mensagem(d)
            | Self::Mudanca(d)
            | Self::Remocao(d)
            | Self::Presenca(d)
            | Self::Ligacao(d)
            | Self::Recarga(d)
            | Self::Lembrete(d)
            | Self::Batida(d)
            | Self::Estado(d)
            | Self::Bloqueio(d)
            | Self::PastaTrancada(d)
            | Self::ConversaOculta(d)
            | Self::Transcricao(d)
            | Self::Ia(d)
            | Self::EstadoDoAudio(d)
            | Self::ResumoDoAudio(d)
            | Self::Outro { dado: d, .. } => d,
        }
    }
}

/// Um evento que saiu no canal, com o que cada consumidor precisa para decidir se o entrega.
#[derive(Debug)]
pub struct Emitido {
    pub evento: Evento,
    /// Trata de conversa trancada (ou da pasta delas): não vai para o MCP.
    pub trancada: bool,
    sse: Arc<str>,
}

impl Emitido {
    /// `corpo` é o JSON do dado como o servidor sempre o escreveu (campos na ordem do tipo de origem).
    pub(crate) fn novo(evento: Evento, trancada: bool, corpo: &str) -> Self {
        let marca = if trancada { LOCKED_MARK } else { "" };
        let sse = Arc::from(format!("{marca}event: {}\ndata: {corpo}\n\n", evento.nome()));
        Self { evento, trancada, sse }
    }

    /// O evento escrito em SSE, um texto só para todos os clientes.
    pub fn sse(&self) -> &Arc<str> {
        &self.sse
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nome_vai_e_volta() {
        for nome in ["connection", "chat", "message", "update", "remove", "presence", "call", "reload", "reminder", "ping", "state", "lock", "locked-folder", "chat-hidden", "transcript", "ai", "audio-status", "audio-summary", "novo-no-futuro"] {
            let e = Evento::de(nome, json!({ "jid": "1@s.whatsapp.net" }));
            assert_eq!(e.nome(), nome);
            assert_eq!(e.dado()["jid"], "1@s.whatsapp.net");
            assert_eq!(matches!(e, Evento::Outro { .. }), nome == "novo-no-futuro");
        }
    }

    #[test]
    fn sse_e_o_texto_de_sempre() {
        let dado = json!({ "jid": "1@s.whatsapp.net" });
        let aberto = Emitido::novo(Evento::de("chat", dado.clone()), false, r#"{"jid":"1@s.whatsapp.net"}"#);
        assert_eq!(&**aberto.sse(), "event: chat\ndata: {\"jid\":\"1@s.whatsapp.net\"}\n\n");
        let trancado = Emitido::novo(Evento::de("chat", dado), true, r#"{"jid":"1@s.whatsapp.net"}"#);
        assert_eq!(&**trancado.sse(), ": trancada\nevent: chat\ndata: {\"jid\":\"1@s.whatsapp.net\"}\n\n");
    }
}
