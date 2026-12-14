//! Contrato entre as chamadas de voz (`inbox-wa`) e o áudio do aparelho
//! (`inbox-audio`). O `inbox-wa` não sabe de microfone nem de alto-falante:
//! recebe um `CallAudio` e troca quadros PCM com ele.
//!
//! Formato fixo do WhatsApp: PCM i16 mono, 16 kHz, quadros de 960 amostras
//! (60 ms).

/// Taxa de amostragem dos quadros trocados com a chamada.
pub const SAMPLE_RATE: u32 = 16_000;
/// Amostras por quadro (60 ms a 16 kHz).
pub const FRAME_SAMPLES: usize = 960;

/// Som que o app toca enquanto a chamada não conecta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Chamada recebida tocando.
    Incoming,
    /// Chamando o outro lado (sinal de chamada).
    Ringback,
}

/// Um dispositivo de áudio que a interface pode escolher.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
}

/// Os dois sentidos do áudio de uma chamada aberta. Soltar o `CallAudioPorts`
/// fecha o microfone e o alto-falante.
pub struct CallAudioPorts {
    /// Quadros capturados do microfone (já com cancelamento de eco).
    pub mic: async_channel::Receiver<Vec<i16>>,
    /// Quadros a tocar no alto-falante.
    pub speaker: async_channel::Sender<Vec<i16>>,
    /// Mantém os fluxos do aparelho vivos enquanto a chamada dura.
    pub guard: Box<dyn Send>,
}

/// Áudio do aparelho para as chamadas. Uma chamada por vez.
pub trait CallAudio: Send + Sync + 'static {
    /// Abre microfone e alto-falante para uma chamada que conectou.
    fn open(&self) -> anyhow::Result<CallAudioPorts>;
    /// Toca um som de espera, ou para com `None`.
    fn ring(&self, tone: Option<Tone>);
    /// Dispositivos de saída disponíveis.
    fn devices(&self) -> Vec<AudioDevice>;
    /// Troca o dispositivo de saída (`None` = padrão do sistema) sem fechar
    /// as portas de uma chamada aberta.
    fn set_device(&self, id: Option<&str>) -> anyhow::Result<()>;
    /// Dispositivo de saída escolhido (`None` = padrão do sistema).
    fn device(&self) -> Option<String>;
}

/// Para o `async_channel` das portas de áudio sem precisar de outra dependência.
pub use async_channel;

impl std::fmt::Debug for dyn CallAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("dyn CallAudio")
    }
}

/// Áudio mudo: usado nos testes e quando o aparelho não tem áudio.
pub struct NullAudio;

impl CallAudio for NullAudio {
    fn open(&self) -> anyhow::Result<CallAudioPorts> {
        let (mic_tx, mic) = async_channel::bounded(8);
        let (speaker, speaker_rx) = async_channel::bounded::<Vec<i16>>(8);
        Ok(CallAudioPorts { mic, speaker, guard: Box::new((mic_tx, speaker_rx)) })
    }
    fn ring(&self, _tone: Option<Tone>) {}
    fn devices(&self) -> Vec<AudioDevice> {
        Vec::new()
    }
    fn set_device(&self, _id: Option<&str>) -> anyhow::Result<()> {
        Ok(())
    }
    fn device(&self) -> Option<String> {
        None
    }
}
