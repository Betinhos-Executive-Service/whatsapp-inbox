//! Contrato da camada WhatsApp (porte de `server/whatsapp.ts`): tipos públicos, eventos e o trait `WaClient`.
//! A implementação real (whatsapp-rust) e o servidor (rotas de escrita) dependem só deste módulo.

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::inputs::{ChatHead, MessageAndChat, MessageKeyRef, ReadKey, js_opt_f64};
use crate::types::{Chat, Message, QuickReply};

/// Erro do estado com WA_DISABLED=1 (igual ao `publicState` do app.ts).
pub const WA_DISABLED_ERROR: &str = "WhatsApp desligado (WA_DISABLED=1).";
/// Ação antes de existir o cliente (`connected()` do app.ts); é o que o Node responde com WA_DISABLED=1.
pub const WA_STARTING_ERROR: &str = "O WhatsApp ainda está iniciando. Tente de novo em instantes.";
/// Ação com o cliente existente mas sem conexão (`ready()` do whatsapp.ts).
pub const WA_NOT_CONNECTED_ERROR: &str = "O WhatsApp não está conectado.";
/// Folga do canal de eventos; quem atrasar mais que isso recebe `Lagged` e deve pedir "reload" à tela.
pub const EVENT_CAPACITY: usize = 4096;
/// Motivo padrão do `wake` (volta da suspensão).
pub const WAKE_REASON: &str = "O computador voltou da suspensão.";

// ---- conexão

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionStatus {
    Iniciando,
    Qr,
    Conectado,
    Reconectando,
    Desconectado,
}

/// Estado da conexão como a tela recebe. `syncing`/`received`: fila offline ainda chegando e quantas vieram.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ConnectionState {
    pub status: ConnectionStatus,
    pub qr: Option<String>,
    pub me: Option<String>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syncing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<u64>,
    /// O pareamento por número falhou depois do código entregue (ou o WhatsApp pediu outro).
    #[serde(rename = "pairError", default, skip_serializing_if = "Option::is_none")]
    pub pair_error: Option<String>,
}

impl ConnectionState {
    /// Antes do primeiro `start` (o `bootingState` do app.ts).
    pub fn booting() -> Self {
        Self { status: ConnectionStatus::Iniciando, qr: None, me: None, error: None, syncing: None, received: None, pair_error: None }
    }
    /// Estado fixo com WA_DISABLED=1.
    pub fn disabled() -> Self {
        Self { status: ConnectionStatus::Desconectado, qr: None, me: None, error: Some(WA_DISABLED_ERROR.into()), syncing: None, received: None, pair_error: None }
    }
    pub fn is_connected(&self) -> bool {
        self.status == ConnectionStatus::Conectado
    }
}

// ---- envio

/// Citação, menções e selo "Encaminhada"; `id` fixo faz o "Reenviar" não duplicar.
#[derive(Clone, Debug, Default)]
pub struct SendOptions {
    pub quoted: Option<MessageKeyRef>,
    pub mentions: Vec<String>,
    pub mention_all: bool,
    pub forwarding_score: Option<u32>,
    pub id: Option<String>,
    /// Cartão do primeiro link do texto (só em texto).
    pub link_preview: Option<LinkPreview>,
}

/// Prévia de link enviada junto com o texto, como o `linkPreview` do Baileys.
#[derive(Clone, Debug, Default)]
pub struct LinkPreview {
    pub canonical_url: String,
    pub matched_text: String,
    pub title: String,
    pub description: Option<String>,
    pub jpeg_thumbnail: Option<Vec<u8>>,
}

/// Anexo a enviar; o tipo da mensagem sai do mimetype. `waveform`: 64 amostras 0..100 da voz.
#[derive(Clone, Debug, Default)]
pub struct OutgoingFile {
    pub body: Vec<u8>,
    pub mimetype: String,
    pub file_name: String,
    pub caption: Option<String>,
    pub ptt: bool,
    pub seconds: Option<u32>,
    pub sticker: bool,
    pub view_once: bool,
    pub waveform: Option<Vec<u8>>,
    /// Foto e vídeo: tamanho em pixels e miniatura JPEG, gerados pela tela; sem eles o celular
    /// de quem recebe mostra a bolha cinza e sem proporção até baixar o arquivo.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub thumbnail: Option<Vec<u8>>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Place {
    pub lat: f64,
    pub lng: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// Cartão de contato a enviar (vCard): nome e número.
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct ContactCard {
    pub name: String,
    pub phone: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TypingState {
    Composing,
    Paused,
}

// ---- mídia

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Image,
    Video,
    Audio,
    Document,
    Sticker,
}

/// Referência da mídia no servidor do WhatsApp (JSON guardado pelo `Store::get_media_ref`, `MediaRef` do text.ts).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MediaRef {
    #[serde(rename = "type")]
    pub kind: MediaType,
    /// base64
    pub media_key: String,
    pub direct_path: Option<String>,
    pub url: Option<String>,
    pub mimetype: String,
    pub file_name: Option<String>,
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "js_opt_f64")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ptt: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
}

/// Caminho novo da mídia depois do reenvio pelo celular.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReuploadedMedia {
    pub direct_path: String,
    pub url: String,
}

// ---- grupos e perfil

#[derive(Serialize, Clone, Debug)]
pub struct Participant {
    pub jid: String,
    pub name: String,
    pub phone: Option<String>,
    pub admin: bool,
    pub me: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GroupProfile {
    pub subject: String,
    pub description: Option<String>,
    pub created_at: Option<i64>,
    pub size: u32,
    pub participants: Vec<Participant>,
    /// Sou admin: posso adicionar, remover e promover.
    pub me_admin: bool,
    /// Só admins mudam nome e descrição.
    pub restrict: bool,
    pub permissions: GroupPermissions,
}

/// Quem pode fazer algo no grupo.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GroupWho {
    All,
    Admins,
}

impl GroupWho {
    pub fn admins_if(admins: bool) -> Self {
        if admins { Self::Admins } else { Self::All }
    }
}

/// Permissões atuais do grupo.
#[derive(Serialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GroupPermissions {
    pub edit_info: GroupWho,
    pub send_messages: GroupWho,
    pub add_members: GroupWho,
    /// Quem entra precisa da aprovação de um admin.
    pub approval: bool,
}

/// Uma permissão a mudar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupSetting {
    EditInfo(GroupWho),
    SendMessages(GroupWho),
    AddMembers(GroupWho),
    Approval(bool),
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub about: Option<String>,
    pub about_at: Option<i64>,
    pub blocked: bool,
    pub group: Option<GroupProfile>,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ParticipantAction {
    Add,
    Remove,
    Promote,
    Demote,
}

/// Resultado por participante; `reason` em português (PARTICIPANT_ERRORS do whatsapp.ts).
#[derive(Serialize, Clone, Debug)]
pub struct ParticipantResult {
    pub jid: String,
    pub ok: bool,
    pub reason: Option<String>,
}

/// Nome e/ou descrição do grupo; ausente não muda.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct GroupInfo {
    pub subject: Option<String>,
    pub description: Option<String>,
}

/// Retorno do `businessLabels`: etiquetas ativas depois da ressincronização.
#[derive(Serialize, Clone, Copy, Debug)]
pub struct LabelsFound {
    pub found: u32,
}

// ---- eventos

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PresenceState {
    Composing,
    Recording,
    Available,
    Unavailable,
}

/// Evento "presence" para a tela: `state` null = parou; `lastSeen` em ms, só quando o contato deixa ver.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PresenceEvent {
    pub jid: String,
    pub state: Option<PresenceState>,
    pub last_seen: Option<i64>,
}

/// Mensagem que o WhatsApp não confirmou saiu da conversa (evento "remove" da tela).
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoveEvent {
    pub chat_jid: String,
    pub id: String,
    pub chat: Chat,
}

/// Uma tentativa de envio para o log de entregas (`DeliveryEntry` do delivery-log.ts).
#[derive(Serialize, Clone, Debug)]
pub struct DeliveryEntry {
    pub kind: String,
    pub jid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub ok: bool,
    pub ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Mensagem nova. `offline`: veio da fila acumulada (não notifica); `filled`: reenvio que trocou o aviso
/// (a tela já recebeu o "update"); `before`: a conversa antes desta mensagem (None = não existia).
#[derive(Clone, Debug)]
pub struct MessageEvent {
    pub message: Message,
    pub chat: Chat,
    pub live: bool,
    pub offline: bool,
    pub filled: bool,
    pub before: Option<ChatHead>,
}

/// Eventos do EventEmitter da classe WhatsApp, na mesma granularidade.
#[derive(Clone, Debug)]
pub enum WaEvent {
    Connection(ConnectionState),
    Message(Box<MessageEvent>),
    /// Mensagem existente mudou: apagada, editada, reação ou status de entrega.
    Update(Box<MessageAndChat>),
    Chat(Box<Chat>),
    /// Conversa lida em outro aparelho: a tela zera o contador e o app tira a notificação.
    Read(Box<Chat>),
    Presence(PresenceEvent),
    Remove(Box<RemoveEvent>),
    Delivery(DeliveryEntry),
    /// Linha do log de conexão.
    Diag(String),
    /// A chamada de voz mudou de fase (o objeto inteiro, como no evento SSE `call`).
    Call(Box<crate::calls::Call>),
    /// A tela deve recarregar tudo (troca de conta, histórico, etiquetas).
    Reload,
}

/// Canal de eventos com a folga padrão; cada `subscribe` é um `sender.subscribe()`.
pub fn event_channel() -> broadcast::Sender<WaEvent> {
    broadcast::channel(EVENT_CAPACITY).0
}

// ---- cliente

/// Código de pareamento por número: 8 caracteres e quantos segundos ainda vale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PairCode {
    pub code: String,
    #[serde(rename = "expiresIn")]
    pub expires_in: u64,
}

/// Falhas esperadas do pareamento por número; o servidor as traduz em 409, 502 e 503.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairFailure {
    /// Este cliente não faz pareamento por número.
    Unsupported,
    /// Ainda não há conexão esperando leitura (abrindo ou reconectando).
    NotReady,
    AlreadyConnected,
    /// Outro pedido de código ainda está em andamento.
    Busy,
    /// O pedido foi retirado por "Voltar ao QR".
    Cancelled,
    /// O WhatsApp recusou: número errado ou pedidos demais (ele responde igual nos dois casos).
    Refused,
    /// A conta não tem conexão por número liberada: repetir não muda nada.
    NotAllowed,
    NoAnswer,
}

impl std::fmt::Display for PairFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "Este app não conecta por número.",
            Self::NotReady => WA_STARTING_ERROR,
            Self::AlreadyConnected => "Este WhatsApp já está conectado.",
            Self::Busy => "Já estou gerando um código. Aguarde.",
            Self::Cancelled => "Pedido de código cancelado.",
            Self::Refused => "O WhatsApp não aceitou o pedido. Confira o número; se estiver certo, espere alguns minutos e tente de novo.",
            Self::NotAllowed => "O WhatsApp não liberou a conexão por número para esta conta. Use o QR.",
            Self::NoAnswer => "O WhatsApp não respondeu. Confira a internet e tente de novo.",
        })
    }
}

impl std::error::Error for PairFailure {}

/// Métodos públicos da classe WhatsApp usados por app.ts, mesmas semânticas.
/// Erros em português, prontos para a tela (sem conexão: `WA_NOT_CONNECTED_ERROR`).
#[async_trait]
pub trait WaClient: Send + Sync {
    /// Estado atual da conexão (cópia).
    fn state(&self) -> ConnectionState;
    /// Novo receptor dos eventos a partir de agora.
    fn subscribe(&self) -> broadcast::Receiver<WaEvent>;
    /// Existe cliente de verdade (o `!!wa` do app.ts); false só com WA_DISABLED=1.
    fn enabled(&self) -> bool {
        true
    }

    /// Abre a conexão (QR ou sessão salva) e reconecta sozinho até `stop`.
    async fn start(&self) -> Result<()>;
    /// Encerra a conexão e grava o que estiver pendente; não reconecta.
    async fn stop(&self) -> Result<()>;
    /// Desconecta este aparelho, apaga a sessão e volta a mostrar o QR.
    async fn logout(&self) -> Result<()>;
    /// Pede o código de 8 caracteres para conectar digitando-o no celular; `phone` só dígitos, com DDI.
    async fn pair_with_phone(&self, _phone: &str) -> Result<PairCode> {
        Err(PairFailure::Unsupported.into())
    }
    /// Desiste do código pedido e volta a valer só o QR.
    async fn cancel_pairing(&self) {}
    /// Força reconexão já (volta da suspensão ou "Reconectar agora"); `None` usa `WAKE_REASON`.
    fn wake(&self, reason: Option<&str>);

    /// Texto. Só resolve depois do ack do servidor; devolve o id enviado.
    async fn send(&self, jid: &str, text: &str, opts: SendOptions) -> Result<Option<String>>;
    /// Anexo; devolve o id enviado.
    async fn send_media(&self, jid: &str, file: OutgoingFile, opts: SendOptions) -> Result<Option<String>>;
    /// Álbum (cabeçalho + mídias); a citação vai só na primeira. Devolve os ids das mídias.
    async fn send_album(&self, jid: &str, files: Vec<OutgoingFile>, opts: SendOptions) -> Result<Vec<String>>;
    /// Enquete; `multiple` deixa marcar mais de uma opção.
    async fn send_poll(&self, jid: &str, question: &str, options: &[String], multiple: bool) -> Result<Option<String>>;
    /// Meu voto (lista vazia tira o voto); devolve a enquete atualizada.
    async fn vote_poll(&self, jid: &str, poll_id: &str, options: &[String]) -> Result<Option<Message>>;
    /// Localização fixa.
    async fn send_location(&self, jid: &str, place: Place) -> Result<Option<String>>;
    /// Um ou mais cartões de contato.
    async fn send_contacts(&self, jid: &str, contacts: &[ContactCard]) -> Result<Option<String>>;
    /// Edita texto enviado por mim (emite "update").
    async fn edit_sent(&self, jid: &str, id: &str, text: &str) -> Result<()>;
    /// Reação; emoji vazio tira.
    async fn react(&self, jid: &str, id: &str, emoji: &str) -> Result<()>;
    /// Apaga para todos (só mensagens minhas).
    async fn delete_for_everyone(&self, key: &MessageKeyRef) -> Result<()>;
    /// Apaga para mim também no celular e nos outros aparelhos.
    async fn delete_for_me(&self, key: &MessageKeyRef) -> Result<()>;
    /// Estrela; devolve se sincronizou com o celular.
    async fn star(&self, jid: &str, id: &str, starred: bool) -> Result<bool>;
    /// Fixa a mensagem para todos por `seconds` ou desafixa (None).
    async fn pin_message(&self, jid: &str, id: &str, seconds: Option<i64>) -> Result<()>;

    /// Mídia expirada: pede ao celular para reenviar e grava o caminho novo.
    async fn reupload_media(&self, jid: &str, id: &str, media: &MediaRef) -> Result<ReuploadedMedia>;
    /// Pede mensagens mais antigas ao celular (`None` = página padrão); false sem ponto de partida.
    async fn fetch_older(&self, jid: &str, count: Option<u32>) -> Result<bool>;
    /// Recibos de leitura.
    async fn mark_read(&self, keys: &[ReadKey]) -> Result<()>;
    /// Lida/não lida também no celular (cortesia).
    async fn sync_unread(&self, jid: &str, unread: bool) -> Result<()>;
    /// Arquiva no celular; sem conexão ou chave, fica pendente.
    async fn set_archived(&self, jid: &str, archived: bool) -> Result<()>;
    /// Silencia até `until` (ms) ou reativa (None) no celular; sem conexão, fica pendente.
    async fn set_muted(&self, jid: &str, until: Option<i64>) -> Result<()>;
    /// Fixa a conversa no celular; sem conexão, fica pendente.
    async fn set_chat_pinned(&self, jid: &str, pinned: bool) -> Result<()>;
    /// Etiquetas do WhatsApp Business na conversa; sem conexão, fica pendente.
    async fn set_chat_labels(&self, jid: &str, add: &[String], remove: &[String]) -> Result<()>;
    /// Apaga a conversa também no celular (cortesia).
    async fn sync_delete_chat(&self, jid: &str) -> Result<()>;
    /// Mensagens temporárias: segundos ou 0 para desligar.
    async fn set_ephemeral(&self, jid: &str, seconds: i64) -> Result<()>;
    /// Bloqueia ou desbloqueia o contato.
    async fn set_blocked(&self, jid: &str, blocked: bool) -> Result<()>;
    /// Passa a receber "digitando" deste contato (cortesia).
    async fn watch_presence(&self, jid: &str) -> Result<()>;
    /// Meu "digitando"/parou.
    async fn typing(&self, jid: &str, state: TypingState) -> Result<()>;

    /// Número tem WhatsApp? JID da conversa ou None.
    async fn check_number(&self, digits: &str) -> Result<Option<String>>;
    /// Grava o contato na conta e na agenda do celular.
    async fn sync_contact(&self, jid: &str, full_name: &str, first_name: &str) -> Result<()>;
    /// Tira o contato da conta e da agenda do celular.
    async fn remove_contact(&self, jid: &str) -> Result<()>;
    /// Conversa de um participante (pode ser LID): o número quando conhecido.
    fn conversation_of(&self, jid: &str) -> String;
    /// URL temporária da foto de perfil; None = sem foto ou privada. Erro de rede sobe.
    async fn photo_url(&self, jid: &str, full: bool) -> Result<Option<String>>;
    /// Recado do contato e, em grupo, descrição e participantes.
    async fn profile(&self, jid: &str) -> Result<Profile>;
    /// Participantes do grupo (para o "@").
    async fn participants(&self, jid: &str) -> Result<Vec<Participant>>;

    /// Cria o grupo e devolve o JID.
    async fn create_group(&self, subject: &str, participants: &[String]) -> Result<String>;
    /// Adiciona, remove, promove ou rebaixa; o WhatsApp pode recusar alguns.
    async fn update_participants(&self, jid: &str, participants: &[String], action: ParticipantAction) -> Result<Vec<ParticipantResult>>;
    /// Nome e/ou descrição do grupo.
    async fn update_group_info(&self, jid: &str, info: GroupInfo) -> Result<()>;
    /// Troca (JPEG já redimensionado) ou remove (None) a foto do grupo.
    async fn set_group_photo(&self, jid: &str, jpeg: Option<Vec<u8>>) -> Result<()>;
    /// Sai do grupo; a conversa fica aqui, só leitura.
    async fn leave_group(&self, jid: &str) -> Result<()>;
    /// Aceita o convite recebido na mensagem `id`; devolve o JID do grupo.
    async fn accept_invite(&self, jid: &str, id: &str) -> Result<String>;
    /// Link de convite do grupo; `reset` cria outro e o anterior deixa de valer.
    async fn invite_link(&self, jid: &str, reset: bool) -> Result<String>;
    /// Muda uma permissão do grupo (só admins).
    async fn set_group_setting(&self, jid: &str, setting: GroupSetting) -> Result<()>;

    /// Ressincroniza as etiquetas do WhatsApp Business.
    async fn business_labels(&self) -> Result<LabelsFound>;
    /// Respostas rápidas do WhatsApp Business.
    async fn business_quick_replies(&self) -> Result<Vec<QuickReply>>;

    // ---- chamadas de voz (só o cliente real com áudio; o padrão é "sem suporte")

    /// Este cliente faz e recebe chamadas de voz?
    fn calls_supported(&self) -> bool {
        false
    }
    /// Chamada em andamento (ou que acabou de terminar e a tela ainda mostra).
    fn current_call(&self) -> Option<crate::calls::Call> {
        None
    }
    /// Imagens da chamada de vídeo atual (só depois de atendida).
    fn call_video(&self) -> Option<crate::call_video::Frames> {
        None
    }
    /// Dispositivos de saída de áudio e o escolhido (`None` = padrão do sistema).
    fn call_devices(&self) -> (Vec<crate::call_audio::AudioDevice>, Option<String>) {
        (Vec::new(), None)
    }
    /// Troca o dispositivo de saída; devolve o escolhido.
    fn set_call_device(&self, _id: Option<&str>) -> Result<Option<String>> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Imagens da própria câmera, enquanto ela está ligada na chamada.
    fn own_video(&self) -> Option<crate::call_video::Frames> {
        None
    }
    /// Desliga a câmera da chamada, se houver; a chamada segue com áudio e nada a religa sozinho.
    fn release_camera(&self) {}
    /// Liga ou desliga a câmera numa chamada de vídeo. `device`: câmera só desta chamada (`None` = a de
    /// Configurações); outra com a câmera já ligada troca de uma para a outra.
    async fn call_camera(&self, _id: &str, _on: bool, _device: Option<&str>) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Voz → vídeo: `accept` aceita o pedido do outro lado; senão pede. Os dois ligam a câmera.
    async fn call_video_request(&self, _id: &str, _accept: bool) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Liga para uma conversa individual (`Calling`), com vídeo ou só voz. `CallFailure::Busy` se já há chamada.
    async fn start_call(&self, _jid: &str, _video: bool) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Atende a chamada recebida; `camera` liga a câmera se for de vídeo.
    async fn accept_call(&self, _id: &str, _camera: bool) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Recusa a chamada recebida (devolve-a já `Ended`).
    async fn reject_call(&self, _id: &str) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Encerra a chamada (cancela se ainda chama; devolve-a já `Ended`).
    async fn hangup_call(&self, _id: &str) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
    /// Liga ou desliga o microfone da chamada.
    async fn mute_call(&self, _id: &str, _muted: bool) -> Result<crate::calls::Call> {
        Err(crate::calls::CallFailure::Unsupported.into())
    }
}

/// Cliente com WA_DISABLED=1: o Node não cria o `WhatsApp`, então ações exigidas (`connected()`) falham com
/// `WA_STARTING_ERROR` e as de cortesia (`wa?.`) não fazem nada.
pub struct DisabledWa {
    events: broadcast::Sender<WaEvent>,
}

impl DisabledWa {
    pub fn new() -> Self {
        Self { events: broadcast::channel(1).0 }
    }
}

impl Default for DisabledWa {
    fn default() -> Self {
        Self::new()
    }
}

fn starting<T>() -> Result<T> {
    bail!(WA_STARTING_ERROR)
}

#[async_trait]
impl WaClient for DisabledWa {
    fn state(&self) -> ConnectionState {
        ConnectionState::disabled()
    }
    fn subscribe(&self) -> broadcast::Receiver<WaEvent> {
        self.events.subscribe()
    }
    fn enabled(&self) -> bool {
        false
    }

    async fn start(&self) -> Result<()> {
        Ok(())
    }
    async fn stop(&self) -> Result<()> {
        Ok(())
    }
    async fn logout(&self) -> Result<()> {
        starting()
    }
    fn wake(&self, _reason: Option<&str>) {}

    async fn send(&self, _: &str, _: &str, _: SendOptions) -> Result<Option<String>> {
        starting()
    }
    async fn send_media(&self, _: &str, _: OutgoingFile, _: SendOptions) -> Result<Option<String>> {
        starting()
    }
    async fn send_album(&self, _: &str, _: Vec<OutgoingFile>, _: SendOptions) -> Result<Vec<String>> {
        starting()
    }
    async fn send_poll(&self, _: &str, _: &str, _: &[String], _: bool) -> Result<Option<String>> {
        starting()
    }
    async fn vote_poll(&self, _: &str, _: &str, _: &[String]) -> Result<Option<Message>> {
        starting()
    }
    async fn send_location(&self, _: &str, _: Place) -> Result<Option<String>> {
        starting()
    }
    async fn send_contacts(&self, _: &str, _: &[ContactCard]) -> Result<Option<String>> {
        starting()
    }
    async fn edit_sent(&self, _: &str, _: &str, _: &str) -> Result<()> {
        starting()
    }
    async fn react(&self, _: &str, _: &str, _: &str) -> Result<()> {
        starting()
    }
    async fn delete_for_everyone(&self, _: &MessageKeyRef) -> Result<()> {
        starting()
    }
    async fn delete_for_me(&self, _: &MessageKeyRef) -> Result<()> {
        starting()
    }
    async fn star(&self, _: &str, _: &str, _: bool) -> Result<bool> {
        starting()
    }
    async fn pin_message(&self, _: &str, _: &str, _: Option<i64>) -> Result<()> {
        starting()
    }

    async fn reupload_media(&self, _: &str, _: &str, _: &MediaRef) -> Result<ReuploadedMedia> {
        starting()
    }
    async fn fetch_older(&self, _: &str, _: Option<u32>) -> Result<bool> {
        starting()
    }
    async fn mark_read(&self, _: &[ReadKey]) -> Result<()> {
        Ok(())
    }
    async fn sync_unread(&self, _: &str, _: bool) -> Result<()> {
        Ok(())
    }
    async fn set_archived(&self, _: &str, _: bool) -> Result<()> {
        Ok(())
    }
    async fn set_muted(&self, _: &str, _: Option<i64>) -> Result<()> {
        Ok(())
    }
    async fn set_chat_pinned(&self, _: &str, _: bool) -> Result<()> {
        Ok(())
    }
    async fn set_chat_labels(&self, _: &str, _: &[String], _: &[String]) -> Result<()> {
        Ok(())
    }
    // No Node a chamada nem acontece (`synced = !!wa` dá false): o erro faz o servidor responder `synced: false`.
    async fn sync_delete_chat(&self, _: &str) -> Result<()> {
        starting()
    }
    async fn set_ephemeral(&self, _: &str, _: i64) -> Result<()> {
        starting()
    }
    async fn set_blocked(&self, _: &str, _: bool) -> Result<()> {
        starting()
    }
    async fn watch_presence(&self, _: &str) -> Result<()> {
        Ok(())
    }
    async fn typing(&self, _: &str, _: TypingState) -> Result<()> {
        Ok(())
    }

    async fn check_number(&self, _: &str) -> Result<Option<String>> {
        starting()
    }
    async fn sync_contact(&self, _: &str, _: &str, _: &str) -> Result<()> {
        starting()
    }
    async fn remove_contact(&self, _: &str) -> Result<()> {
        starting()
    }
    fn conversation_of(&self, jid: &str) -> String {
        jid.to_string()
    }
    // O app.ts só pede a foto conectado; aqui nunca está.
    async fn photo_url(&self, _: &str, _: bool) -> Result<Option<String>> {
        Ok(None)
    }
    async fn profile(&self, _: &str) -> Result<Profile> {
        starting()
    }
    async fn participants(&self, _: &str) -> Result<Vec<Participant>> {
        starting()
    }

    async fn create_group(&self, _: &str, _: &[String]) -> Result<String> {
        starting()
    }
    async fn update_participants(&self, _: &str, _: &[String], _: ParticipantAction) -> Result<Vec<ParticipantResult>> {
        starting()
    }
    async fn update_group_info(&self, _: &str, _: GroupInfo) -> Result<()> {
        starting()
    }
    async fn set_group_photo(&self, _: &str, _: Option<Vec<u8>>) -> Result<()> {
        starting()
    }
    async fn leave_group(&self, _: &str) -> Result<()> {
        starting()
    }
    async fn accept_invite(&self, _: &str, _: &str) -> Result<String> {
        starting()
    }
    async fn invite_link(&self, _: &str, _: bool) -> Result<String> {
        starting()
    }
    async fn set_group_setting(&self, _: &str, _: GroupSetting) -> Result<()> {
        starting()
    }

    async fn business_labels(&self) -> Result<LabelsFound> {
        starting()
    }
    async fn business_quick_replies(&self) -> Result<Vec<QuickReply>> {
        starting()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn estado_desligado_igual_ao_node() {
        let json = serde_json::to_string(&ConnectionState::disabled()).unwrap();
        assert_eq!(json, r#"{"status":"desconectado","qr":null,"me":null,"error":"WhatsApp desligado (WA_DISABLED=1)."}"#);
        let mut s = ConnectionState::booting();
        s.syncing = Some(true);
        s.received = Some(3);
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"status":"iniciando","qr":null,"me":null,"error":null,"syncing":true,"received":3}"#);
    }

    #[test]
    fn media_ref_ida_e_volta() {
        let raw = r#"{"type":"audio","mediaKey":"a2V5","directPath":"/v/t62","url":null,"mimetype":"audio/ogg","fileName":null,"size":1234,"seconds":7,"ptt":true,"waveform":[0,50,100]}"#;
        let r: MediaRef = serde_json::from_str(raw).unwrap();
        assert_eq!(r.kind, MediaType::Audio);
        assert_eq!(serde_json::to_string(&r).unwrap(), raw);
    }

    #[tokio::test]
    async fn desligado_recusa_acoes_e_ignora_cortesias() {
        let wa: Arc<dyn WaClient> = Arc::new(DisabledWa::new());
        assert!(!wa.enabled());
        let err = wa.send("5511@s.whatsapp.net", "oi", SendOptions::default()).await.unwrap_err();
        assert_eq!(err.to_string(), WA_STARTING_ERROR);
        assert!(wa.set_archived("x", true).await.is_ok());
        assert_eq!(wa.photo_url("x", false).await.unwrap(), None);
        assert_eq!(wa.conversation_of("123@lid"), "123@lid");
        let _rx = wa.subscribe();
    }
}
