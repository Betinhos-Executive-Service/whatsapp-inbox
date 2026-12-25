//! Chamadas de voz: o objeto `Call` que a interface recebe (evento SSE `call` e `GET /api/calls`)
//! e os erros que o servidor traduz em status HTTP. Contrato em
//! `docs/features/chamadas-voz-video/contrato.md`.

use serde::Serialize;

/// Quem começou a chamada.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallDirection {
    In,
    Out,
}

/// Fase da chamada. `Ringing`: recebida tocando; `Calling`: feita, esperando atender.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallPhase {
    Ringing,
    Calling,
    Connecting,
    Active,
    Ended,
}

/// Por que a chamada terminou (só em `Ended`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EndReason {
    /// Recusei.
    Rejected,
    /// Ninguém atendeu, ou quem ligou desistiu.
    Missed,
    /// Encerrei eu.
    Hangup,
    /// O outro lado encerrou.
    RemoteHangup,
    /// Atendida ou recusada em outro aparelho da conta.
    Elsewhere,
    /// Recusada sozinha: já havia uma chamada em andamento (ou o outro lado estava ocupado).
    Busy,
    /// Falha de rede, de relay ou de áudio.
    Failed,
}

/// A própria câmera na chamada.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OwnCamera {
    #[default]
    Off,
    /// Abrindo: ainda não sai imagem.
    Starting,
    On,
    /// Não abriu ou parou; o motivo está em `Call::camera_reason`. A chamada segue só recebendo.
    Unavailable,
}

impl OwnCamera {
    fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// A chamada como a tela vê (camelCase; campos vazios vão como `null`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    /// Id da chamada no WhatsApp.
    pub id: String,
    /// Quem está do outro lado (JID de quem ligou ou de quem foi chamado).
    pub peer: String,
    /// Conversa onde a chamada se registra (número, não LID, quando conhecido).
    pub chat_jid: String,
    pub name: Option<String>,
    pub direction: CallDirection,
    pub state: CallPhase,
    pub muted: bool,
    /// Epoch em ms de quando ficou `Active`.
    pub started_at: Option<i64>,
    pub end_reason: Option<EndReason>,
    /// Chamada de vídeo: há imagem do outro lado para mostrar. Só vai no JSON quando é.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    /// O outro lado desligou ou pausou a câmera (só em chamada de vídeo). Só vai no JSON quando desligada.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub peer_camera_off: bool,
    /// Só vai no JSON quando não está desligada.
    #[serde(skip_serializing_if = "OwnCamera::is_off")]
    pub camera: OwnCamera,
    /// Por que a própria câmera está indisponível, pronto para a tela.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera_reason: Option<String>,
    /// Pedido de vídeo esperando resposta: `In` do outro lado, `Out` meu. Só vai no JSON quando há.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_request: Option<CallDirection>,
}

/// Falhas esperadas das ações de chamada; o servidor as traduz em 409, 400, 404 e 501.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFailure {
    /// Este cliente não faz chamadas (Node, `WA_DISABLED`, build sem áudio).
    Unsupported,
    /// Já há uma chamada em andamento.
    Busy,
    /// Chamadas em grupo ficam fora do 1º corte.
    Group,
    /// Não há chamada com esse id.
    NotFound,
    /// O JID da conversa não é válido para ligar.
    InvalidJid,
    /// A chamada ainda não foi atendida.
    NotAnswered,
    /// Câmera pedida numa chamada de voz: o caminho é o pedido de vídeo.
    NoVideo,
    /// O pedido de vídeo do outro lado expirou ou foi retirado.
    RequestGone,
}

impl std::fmt::Display for CallFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "Chamadas de voz não são suportadas neste app.",
            Self::Busy => "Já existe uma chamada em andamento.",
            Self::Group => "Chamadas em grupo não são suportadas.",
            Self::NotFound => "Chamada não encontrada.",
            Self::InvalidJid => "Conversa inválida para ligar.",
            Self::NotAnswered => "A chamada ainda não foi atendida.",
            Self::NoVideo => "Esta chamada não tem vídeo.",
            Self::RequestGone => "O pedido de vídeo não vale mais.",
        })
    }
}

impl std::error::Error for CallFailure {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_serializa_como_o_contrato() {
        let call = Call {
            id: "ABC123".into(),
            peer: "5521999999999@s.whatsapp.net".into(),
            chat_jid: "5521999999999@s.whatsapp.net".into(),
            name: Some("Ana Souza".into()),
            direction: CallDirection::In,
            state: CallPhase::Ringing,
            muted: false,
            started_at: None,
            end_reason: None,
            video: false,
            peer_camera_off: false,
            camera: OwnCamera::Off,
            camera_reason: None,
            video_request: None,
        };
        let esperado = serde_json::json!({
            "id": "ABC123",
            "peer": "5521999999999@s.whatsapp.net",
            "chatJid": "5521999999999@s.whatsapp.net",
            "name": "Ana Souza",
            "direction": "in",
            "state": "ringing",
            "muted": false,
            "startedAt": null,
            "endReason": null
        });
        assert_eq!(serde_json::to_value(&call).unwrap(), esperado);
        let fim = Call { state: CallPhase::Ended, end_reason: Some(EndReason::RemoteHangup), started_at: Some(5), direction: CallDirection::Out, ..call };
        let v = serde_json::to_value(&fim).unwrap();
        assert_eq!((v["state"].as_str(), v["endReason"].as_str(), v["direction"].as_str(), v["startedAt"].as_i64()), (Some("ended"), Some("remoteHangup"), Some("out"), Some(5)));
        let de_video = Call { video: true, peer_camera_off: true, camera: OwnCamera::Unavailable, camera_reason: Some("Sem câmera.".into()), video_request: Some(CallDirection::In), ..fim };
        let v = serde_json::to_value(&de_video).unwrap();
        assert_eq!((v["video"].as_bool(), v["peerCameraOff"].as_bool()), (Some(true), Some(true)));
        assert_eq!((v["camera"].as_str(), v["cameraReason"].as_str(), v["videoRequest"].as_str()), (Some("unavailable"), Some("Sem câmera."), Some("in")));
        for (camera, nome) in [(OwnCamera::Starting, "starting"), (OwnCamera::On, "on")] {
            assert_eq!(serde_json::to_value(Call { camera, ..de_video.clone() }).unwrap()["camera"], nome);
        }
    }

    #[test]
    fn motivos_do_contrato() {
        let nomes: Vec<String> = [EndReason::Rejected, EndReason::Missed, EndReason::Hangup, EndReason::RemoteHangup, EndReason::Elsewhere, EndReason::Busy, EndReason::Failed]
            .iter()
            .map(|r| serde_json::to_value(r).unwrap().as_str().unwrap().to_owned())
            .collect();
        assert_eq!(nomes, ["rejected", "missed", "hangup", "remoteHangup", "elsewhere", "busy", "failed"]);
        let fases: Vec<String> = [CallPhase::Ringing, CallPhase::Calling, CallPhase::Connecting, CallPhase::Active, CallPhase::Ended]
            .iter()
            .map(|r| serde_json::to_value(r).unwrap().as_str().unwrap().to_owned())
            .collect();
        assert_eq!(fases, ["ringing", "calling", "connecting", "active", "ended"]);
    }
}
