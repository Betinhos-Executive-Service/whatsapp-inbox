//! `WhatsApp`: o `WaClient` real sobre o whatsapp-rust (porte da classe de `server/whatsapp.ts`).
//!
//! Eventos da biblioteca chegam num handler síncrono e seguem, em ordem, para uma thread dedicada
//! (como a fila `ordered` do Node). Envios só valem depois do ack do servidor; sem ack, a mensagem sai da tela.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use base64::Engine as _;
use inbox_core::Store;
use inbox_core::call_camera::SharedCamera;
use inbox_core::inputs::{ChatInit, ChatPatch, MessageAndChat, MessageKeyRef, NamesIn, ReadKey, ReceiptIn, WaLabelIn};
use inbox_core::js::js_trim;
use inbox_core::types::{Chat, Message, QuickReply};
use inbox_core::wa::{
    ConnectionState, ConnectionStatus, ContactCard, DeliveryEntry, GroupInfo, GroupPermissions, GroupProfile, GroupSetting, GroupWho, LabelsFound, MediaRef, OutgoingFile,
    Participant, ParticipantAction, ParticipantResult, Place, PresenceEvent, PresenceState, Profile, RemoveEvent, ReuploadedMedia,
    SendOptions, TypingState, PairCode, PairFailure, WA_NOT_CONNECTED_ERROR, WAKE_REASON, WaClient, WaEvent, event_channel,
};
use tokio::runtime::Handle;
use tokio::sync::{Notify, broadcast, oneshot};
use whatsapp_rust::bot::Bot;
use whatsapp_rust::pair_code::{PairCodeError, PairCodeOptions, PairCodeRejection, PairError};
use whatsapp_rust::wacore::pair_code::PairCodeUtils;
use whatsapp_rust::store::SqliteStore;
use whatsapp_rust::wacore::iq::contacts::SetProfilePictureSpec;
use whatsapp_rust::wacore::iq::groups::GroupParticipantOptions;
use whatsapp_rust::wacore::net::DisconnectReason;
use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction as G;
use whatsapp_rust::wacore::types::events::{BatchOrigin, Event, EventHandler};
use whatsapp_rust::wacore::types::message::AddressingMode;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{
    AppStateError, AppStateResyncMode, Client, EditOptions, GroupCreateOptions, GroupDescription, GroupError, GroupMetadata, GroupSubject, IqError, Jid,
    JoinGroupResult, MediaReuploadError, MediaReuploadRequest, MediaRetryResult, MemberAddMode, MembershipApprovalMode, MessageId, MessageRef, PresencePolicy, PreviousDescription,
    ProfilePictureLookup, ProfilePictureRequest, ProfilePictureTarget, ProfilePictureType, RevokeType, SendRequest, UploadOptions,
    WAPatchName, message_range,
};
use whatsapp_rust::protobuf::MessageField;

mod voice;

use crate::errors::{OFFLINE_TIMEOUT, VERSION_REJECTED, ack_error, connect_failure_text, connection_error_text, participant_error, send_error_text, temp_ban_text};
use crate::events::{self, Receipt, s};
use crate::history::arrival_at;
use crate::ingest::{CallEv, CallStatus, Core, GROUP_TTL_MS, PENDING, SERVER_ACK, WaMsg, muted_until_of, now_ms};
use crate::jid::{is_conversation, is_group, is_lid, is_pn, normalized, user};
use crate::outgoing::{
    self, FileSpec, Mute, Uploaded, album_counts, associate_album, context_for, contacts_message, key_of, kind_label, location_message,
    media_message, mute_of, pin_duration, poll_message, qr_data_url, text_message, wrap_view_once,
};
use crate::presence::{RawPresence, presence_of};
use crate::text::{Change, sent_change_error};

const ACK_TIMEOUT: Duration = Duration::from_secs(20);
const RECONNECT_WAIT: Duration = Duration::from_secs(60);
const ABANDONED_TTL: Duration = Duration::from_secs(10 * 60);
const SYNC_TICK: Duration = Duration::from_secs(1);
const SYNC_IDLE_MS: i64 = 5_000;
const SYNC_MAX_MS: i64 = 90_000;
const CONTACTS_EVERY_MS: i64 = 6 * 3_600_000;
const REUPLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const DROPPED: &str = "A conexão com o WhatsApp caiu antes da confirmação.";
pub const MISSING_KEY: &str = "Falta a chave de sincronização do celular. Abra o WhatsApp no celular e tente de novo em instantes.";

/// Espera antes da próxima tentativa: 1 s, 2 s, 4 s... até 30 s.
pub fn retry_wait_ms(retries: u32) -> u64 {
    30_000.min(1000 * 2u64.pow(retries.saturating_sub(1).min(5)))
}

/// Teto da espera por uma suspensão (prazo absurdo ou ausente): 1 h com prazo, 10 min sem.
const BAN_MAX_WAIT_MS: u64 = 3_600_000;
const BAN_NO_DEADLINE_MAX_MS: u64 = 600_000;

/// Espera antes de tentar de novo durante uma suspensão temporária. Com prazo (`remaining_secs`), espera
/// até o fim dele (no máximo 1 h, mínimo a espera comum); sem prazo, backoff de 15 s até 10 min.
pub fn ban_wait_ms(retries: u32, remaining_secs: Option<u64>) -> u64 {
    match remaining_secs {
        Some(s) if s > 0 => s.saturating_mul(1000).clamp(retry_wait_ms(retries), BAN_MAX_WAIT_MS),
        _ => BAN_NO_DEADLINE_MAX_MS.min(15_000 * 2u64.pow(retries.saturating_sub(1).min(6))),
    }
}

/// URL de download a partir do caminho que o celular devolveu.
pub fn media_url(direct_path: &str) -> String {
    format!("https://mmg.whatsapp.net{direct_path}")
}

/// Resultado de entrar/sair/promover, no formato da tela.
pub fn participant_result(jid: String, status: Option<&str>, error: Option<&str>) -> ParticipantResult {
    if status == Some("200") {
        return ParticipantResult { jid, ok: true, reason: None };
    }
    let code = status.or(error).unwrap_or("-");
    let reason = participant_error(code).map(str::to_owned).unwrap_or_else(|| format!("recusado pelo WhatsApp ({code})"));
    ParticipantResult { jid, ok: false, reason: Some(reason) }
}

/// Eu primeiro, depois admins, depois por nome (sem diferenciar maiúsculas).
pub fn sort_participants(list: &mut [Participant]) {
    list.sort_by(|a, b| b.me.cmp(&a.me).then(b.admin.cmp(&a.admin)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
}

/// Respostas rápidas válidas: sem apagadas nem vazias; o atalho perde a "/" do começo.
pub fn quick_replies<'a>(found: impl IntoIterator<Item = &'a QuickReplySync>) -> Vec<QuickReply> {
    found
        .into_iter()
        .filter(|q| !q.deleted && !js_trim(&q.shortcut).is_empty() && !js_trim(&q.text).is_empty())
        .map(|q| {
            let short = js_trim(&q.shortcut);
            QuickReply { shortcut: short.strip_prefix('/').unwrap_or(short).to_owned(), text: q.text.clone() }
        })
        .collect()
}

/// Relatório da releitura do estado do app: o que não sincronizou quase sempre é chave que falta.
pub fn resync_error(all_synced: bool) -> Option<&'static str> {
    (!all_synced).then_some(MISSING_KEY)
}

/// Fim do silêncio no formato do Baileys (`muteEndTime`): desligado = 0.
pub fn mute_end_of(muted: bool, end: Option<i64>) -> i64 {
    if muted { end.unwrap_or(-1) } else { 0 }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickReplySync {
    pub shortcut: String,
    pub text: String,
    pub deleted: bool,
}

fn err<E: std::fmt::Display>(e: E) -> anyhow::Error {
    anyhow!("{e}")
}

/// A recusa por permissão vem como texto técnico da biblioteca; o resto passa como veio.
fn group_err(e: GroupError) -> anyhow::Error {
    match e {
        GroupError::Iq(IqError::ServerError { code: 401 | 403, .. }) => anyhow!("O WhatsApp recusou: só admins do grupo podem fazer isso."),
        e => err(e),
    }
}

/// Intervalo mínimo entre dois diagnósticos de recusa do mesmo grupo.
const PROBE_INTERVAL: Duration = Duration::from_secs(600);
/// Teto de consultas individuais num diagnóstico (participantes ou aparelhos).
const PROBE_MAX: usize = 300;
/// Pausa antes de repetir um envio a grupo recusado com 400 (o reenvio manual 6 s depois saía).
const GROUP_RETRY_DELAY: Duration = Duration::from_secs(2);

/// Recusa 400 do servidor num envio a grupo: passageira (o mesmo envio sai na tentativa seguinte),
/// então vale repetir uma vez antes de devolver o texto ao rascunho.
fn retryable_group_refusal(jid: &str, error: &str) -> bool {
    is_group(jid) && error.contains("server error response") && error.contains("code=400")
}

/// Lista do diagnóstico: os recusados um a um, ou o aviso de que um a um todos passaram.
fn probe_list(refused: &[String]) -> String {
    if refused.is_empty() { "todos passaram sozinhos".into() } else { refused.join("; ") }
}

fn jid_of(raw: &str) -> Result<Jid> {
    raw.parse::<Jid>().map_err(|e| anyhow!("JID inválido {raw}: {e}"))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn secret() -> [u8; 32] {
    rand::random()
}

/// Respostas rápidas coletadas durante a releitura, com o índice por id.
type QuickCollector = (Vec<QuickReplySync>, HashMap<String, usize>);

type AckResult = std::result::Result<Option<i64>, String>;

struct Waiter {
    tx: oneshot::Sender<AckResult>,
}

/// Envio que perdeu o prazo do ack: se o ack chegar depois, a mensagem volta para a tela.
struct Abandoned {
    since: Instant,
    remote: String,
    message: Arc<wa::Message>,
    secs: i64,
}

/// Mudança de conversa vinda do celular (`chats.update` do Baileys).
enum ChatChange {
    Archived(bool),
    Pinned(bool),
    MuteEnd(i64),
    MarkedUnread,
    ReadUpTo(Option<i64>),
}

/// Motivo do fim da fila offline.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SyncEnd {
    Notice,
    Idle,
    Ceiling,
}

pub struct WhatsApp(Arc<Inner>);

struct Inner {
    core: Core,
    /// Chamadas de voz: uma por vez, com o áudio do aparelho.
    calls: crate::calls::Calls,
    /// Há áudio de verdade (`with_audio`): só então as chamadas aparecem na tela.
    voice: bool,
    dir: PathBuf,
    state: RwLock<ConnectionState>,
    client: RwLock<Option<Arc<Client>>>,
    rt: OnceLock<Handle>,
    running: AtomicBool,
    stopped: AtomicBool,
    stops: AtomicU64,
    retries: AtomicU32,
    rejections: AtomicU32,
    logged_out: AtomicBool,
    /// Suspensão temporária em curso: o texto fica na tela entre as tentativas e a espera segue o prazo.
    banned: AtomicBool,
    /// Fim da suspensão (ms desde a época); 0 quando o WhatsApp não informou prazo.
    ban_until_ms: AtomicI64,
    /// Muda a cada conexão aberta: tarefas agendadas de uma conexão velha não rodam.
    conn: AtomicU64,
    opened_at: AtomicI64,
    last_offline_at: AtomicI64,
    offline_count: AtomicU64,
    queued: AtomicUsize,
    blocked: Mutex<HashSet<String>>,
    pending_archive: Mutex<HashMap<String, bool>>,
    pending_mute: Mutex<HashMap<String, Option<i64>>>,
    pending_pin: Mutex<HashMap<String, bool>>,
    pending_labels: Mutex<HashMap<String, HashMap<String, bool>>>,
    quick: Mutex<Option<QuickCollector>>,
    acks: Mutex<HashMap<String, Waiter>>,
    abandoned: Mutex<HashMap<String, Abandoned>>,
    /// Grupos já diagnosticados depois de uma recusa do servidor: no máximo um diagnóstico a cada 10 min por grupo.
    probed: Mutex<HashMap<String, Instant>>,
    /// Um pedido de código por vez.
    pairing: tokio::sync::Mutex<()>,
    /// Até quando (ms) o último código pode ser digitado; 0 sem código.
    pair_until: AtomicI64,
    /// Os QRs acabaram e a biblioteca manteve a conexão por causa do código: reconectar é por nossa conta.
    qr_exhausted: AtomicBool,
    wake: Notify,
}

/// Handler da biblioteca: conta a fila offline na hora e repassa o resto, em ordem, à thread de eventos.
struct Forward {
    inner: Arc<Inner>,
    conn: u64,
    tx: Mutex<mpsc::Sender<Arc<Event>>>,
}

impl EventHandler for Forward {
    fn handle_event(&self, event: Arc<Event>) {
        if let Event::Messages(batch) = &*event
            && batch.origin == BatchOrigin::OfflineDrain
        {
            self.inner.count_offline(self.conn, batch.messages.len() as u64);
        }
        self.inner.queued.fetch_add(1, Ordering::SeqCst);
        if lock(&self.tx).send(event).is_err() {
            self.inner.queued.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl WhatsApp {
    /// `data_dir`: pasta de dados do app; a sessão fica em `data_dir/wa-rust/`.
    pub fn new(store: Arc<Store>, data_dir: impl Into<PathBuf>) -> Self {
        Self::build(store, data_dir, Arc::new(inbox_core::call_audio::NullAudio), None, false)
    }

    /// Como `new`, com o áudio do aparelho para as chamadas (os testes passam `NullAudio`) e a câmera; sem ela, a
    /// chamada de vídeo só recebe.
    pub fn with_audio(store: Arc<Store>, data_dir: impl Into<PathBuf>, audio: Arc<dyn inbox_core::call_audio::CallAudio>, camera: Option<Arc<SharedCamera>>) -> Self {
        Self::build(store, data_dir, audio, camera, true)
    }

    fn build(store: Arc<Store>, data_dir: impl Into<PathBuf>, audio: Arc<dyn inbox_core::call_audio::CallAudio>, camera: Option<Arc<SharedCamera>>, voice: bool) -> Self {
        let inner = Inner {
            core: Core::new(store, event_channel()),
            calls: crate::calls::Calls::new(audio, camera),
            voice,
            dir: data_dir.into().join("wa-rust"),
            state: RwLock::new(ConnectionState::booting()),
            client: RwLock::new(None),
            rt: OnceLock::new(),
            running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            stops: AtomicU64::new(0),
            retries: AtomicU32::new(0),
            rejections: AtomicU32::new(0),
            logged_out: AtomicBool::new(false),
            banned: AtomicBool::new(false),
            ban_until_ms: AtomicI64::new(0),
            conn: AtomicU64::new(0),
            opened_at: AtomicI64::new(0),
            last_offline_at: AtomicI64::new(0),
            offline_count: AtomicU64::new(0),
            queued: AtomicUsize::new(0),
            blocked: Mutex::default(),
            pending_archive: Mutex::default(),
            pending_mute: Mutex::default(),
            pending_pin: Mutex::default(),
            pending_labels: Mutex::default(),
            quick: Mutex::new(None),
            acks: Mutex::default(),
            abandoned: Mutex::default(),
            probed: Mutex::default(),
            pairing: tokio::sync::Mutex::new(()),
            pair_until: AtomicI64::new(0),
            qr_exhausted: AtomicBool::new(false),
            wake: Notify::new(),
        };
        WhatsApp(Arc::new(inner))
    }
}

// ---- conexão
impl Inner {
    fn store(&self) -> &Store {
        &self.core.store
    }

    fn state(&self) -> ConnectionState {
        self.state.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_state(&self, patch: impl FnOnce(&mut ConnectionState)) {
        let next = {
            let mut w = self.state.write().unwrap_or_else(|e| e.into_inner());
            patch(&mut w);
            w.clone()
        };
        self.core.emit(WaEvent::Connection(next));
    }

    fn client(&self) -> Option<Arc<Client>> {
        self.client.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_client(&self, c: Option<Arc<Client>>) {
        *self.client.write().unwrap_or_else(|e| e.into_inner()) = c;
    }

    /// Cliente pronto para uso, ou o erro "não conectado".
    fn ready(&self) -> Result<Arc<Client>> {
        match self.client() {
            Some(c) if self.state().is_connected() => Ok(c),
            _ => bail!(WA_NOT_CONNECTED_ERROR),
        }
    }

    fn spawn<F: Future<Output = ()> + Send + 'static>(&self, f: F) {
        if let Some(rt) = self.rt.get() {
            rt.spawn(f);
        }
    }

    fn same_conn(&self, conn: u64) -> bool {
        self.conn.load(Ordering::SeqCst) == conn && self.client().is_some()
    }

    /// Laço da conexão: abre, roda até cair de vez e tenta de novo com espera crescente, até `stop`.
    async fn supervise(self: Arc<Self>) {
        loop {
            if self.stopped.load(Ordering::SeqCst) {
                break;
            }
            let retries = self.retries.load(Ordering::SeqCst);
            let banned = self.banned.load(Ordering::SeqCst);
            self.set_state(|s| {
                s.status = if retries > 0 { ConnectionStatus::Reconectando } else { ConnectionStatus::Iniciando };
                s.qr = None;
                s.pair_error = None;
                if !banned {
                    s.error = None;
                }
            });
            self.core.diag(if retries > 0 { format!("reconectando (tentativa {retries})") } else { "iniciando conexão".into() });
            if let Err(e) = self.clone().run_once().await {
                self.core.diag(format!("falha ao abrir a conexão: {e:#}"));
                if self.stopped.load(Ordering::SeqCst) {
                    break;
                }
                self.retry_later(Some(format!("Não foi possível abrir a conexão com o WhatsApp ({e}). O app tenta de novo sozinho."))).await;
                continue;
            }
            if self.logged_out.swap(false, Ordering::SeqCst) {
                // Aparelho desconectado no celular: apaga a sessão e mostra QR novo.
                self.remove_session();
                if self.stopped.load(Ordering::SeqCst) {
                    break;
                }
                // Sessão nova: a suspensão era da sessão apagada e não pode segurar o erro nem a espera.
                self.banned.store(false, Ordering::SeqCst);
                self.retries.store(0, Ordering::SeqCst);
                self.set_state(|s| {
                    s.status = ConnectionStatus::Desconectado;
                    s.me = None;
                    s.error = Some("O aparelho foi desconectado no celular.".into());
                });
                continue;
            }
            if self.stopped.load(Ordering::SeqCst) {
                break;
            }
            let error = self.state().error;
            self.retry_later(error).await;
        }
        self.running.store(false, Ordering::SeqCst);
    }

    /// Uma sessão do whatsapp-rust: a própria biblioteca reconecta quedas comuns; volta quando ela desiste.
    async fn run_once(self: Arc<Self>) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let db = self.dir.join("whatsapp.db");
        let store = SqliteStore::open(&db.to_string_lossy()).await.map_err(err)?;
        let conn = self.conn.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = mpsc::channel::<Arc<Event>>();
        let worker = self.clone();
        std::thread::Builder::new().name("wa-eventos".into()).spawn(move || {
            for ev in rx {
                worker.on_event(&ev, conn);
                worker.queued.fetch_sub(1, Ordering::SeqCst);
            }
        })?;
        let bot = Bot::builder()
            .with_backend(store)
            .with_presence_policy(PresencePolicy::Manual)
            .with_event_handler(Forward { inner: self.clone(), conn, tx: Mutex::new(tx) })
            .build()
            .await
            .map_err(err)?;
        let client = bot.client();
        self.set_client(Some(client.clone()));
        if self.stopped.load(Ordering::SeqCst) {
            let _ = client.shutdown().await;
        }
        let reason = bot.run().await;
        self.set_client(None);
        self.conn.fetch_add(1, Ordering::SeqCst);
        self.fail_pending(DROPPED);
        if !self.stopped.load(Ordering::SeqCst) && !self.logged_out.load(Ordering::SeqCst) {
            self.core.diag(format!("sessão do WhatsApp terminou: {reason:?}"));
        }
        Ok(())
    }

    /// Espera o código vencer (com folga de 1 min para a confirmação a caminho) e reconecta para ter QR novo.
    async fn renew_qr_after_code(self: Arc<Self>, conn: u64) {
        loop {
            let wait = self.pair_until.load(Ordering::SeqCst) + 60_000 - now_ms();
            if wait <= 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(wait as u64)).await;
        }
        self.renew_qr(conn).await;
    }

    async fn renew_qr(&self, conn: u64) {
        let waiting = self.same_conn(conn) && self.state().status == ConnectionStatus::Qr;
        if waiting
            && self.qr_exhausted.swap(false, Ordering::SeqCst)
            && let Some(c) = self.client()
        {
            // Sem a janela fora do ar do `reconnect`: a pessoa está esperando o QR.
            c.reconnect_immediately().await;
        }
    }

    /// Próxima tentativa em 1 s, 2 s, 4 s... (até 30 s); "Reconectar agora" corta a espera.
    async fn retry_later(&self, error: Option<String>) {
        let retries = self.retries.fetch_add(1, Ordering::SeqCst) + 1;
        let mut banned = self.banned.load(Ordering::SeqCst);
        // Prazo da suspensão vencido: volta a valer o erro real e a espera comum (até 30 s), não a de até 10 min.
        let until = self.ban_until_ms.load(Ordering::SeqCst);
        if banned && until > 0 && until <= now_ms() {
            self.banned.store(false, Ordering::SeqCst);
            banned = false;
        }
        self.set_state(|s| {
            s.status = ConnectionStatus::Reconectando;
            if !banned || s.error.is_none() {
                s.error = error;
            }
            s.syncing = Some(false);
        });
        let wait = if banned {
            let remaining = (until > 0).then(|| (until - now_ms()).max(0) as u64 / 1000);
            ban_wait_ms(retries, remaining)
        } else {
            retry_wait_ms(retries)
        };
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(wait)) => {}
            _ = self.wake.notified() => {}
        }
    }

    /// Apaga a sessão; no Windows o banco pode ainda estar aberto: então só renomeia a pasta.
    fn remove_session(&self) {
        if !self.dir.exists() {
            return;
        }
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            let old = self.dir.with_file_name(format!("wa-rust-antiga-{}", now_ms()));
            if let Err(e2) = std::fs::rename(&self.dir, &old) {
                self.core.diag(format!("não deu para apagar a sessão ({e}) nem renomear ({e2})"));
            }
        }
    }

    fn fail_pending(&self, reason: &str) {
        for (_, w) in lock(&self.acks).drain() {
            let _ = w.tx.send(Err(reason.to_owned()));
        }
    }

    // ---- fila offline
    fn begin_sync(&self, me: Option<String>) {
        let now = now_ms();
        self.offline_count.store(0, Ordering::SeqCst);
        self.opened_at.store(now, Ordering::SeqCst);
        self.banned.store(false, Ordering::SeqCst);
        self.last_offline_at.store(now, Ordering::SeqCst);
        self.set_state(|s| {
            s.status = ConnectionStatus::Conectado;
            s.qr = None;
            s.pair_error = None;
            s.error = None;
            s.me = me;
            s.syncing = Some(true);
            s.received = Some(0);
        });
    }

    fn syncing(&self) -> bool {
        self.state().syncing == Some(true)
    }

    fn count_offline(&self, conn: u64, count: u64) {
        if self.conn.load(Ordering::SeqCst) != conn || count == 0 {
            return;
        }
        if !self.syncing() {
            return self.core.diag(format!("{count} mensagem(ns) atrasada(s) depois da fila offline"));
        }
        self.offline_count.fetch_add(count, Ordering::SeqCst);
        self.last_offline_at.store(now_ms(), Ordering::SeqCst);
    }

    /// Tique de 1 s: atualiza "Recebendo N" e decide o fim por inatividade ou teto.
    fn sync_tick(self: &Arc<Self>, conn: u64) -> bool {
        if !self.same_conn(conn) || !self.syncing() {
            return false;
        }
        let now = now_ms();
        if now - self.opened_at.load(Ordering::SeqCst) >= SYNC_MAX_MS {
            self.end_sync(conn, SyncEnd::Ceiling);
            return false;
        }
        // Lote ainda esperando a vez na thread de eventos também é atividade.
        if self.queued.load(Ordering::SeqCst) > 0 {
            self.last_offline_at.store(now, Ordering::SeqCst);
        }
        if now - self.last_offline_at.load(Ordering::SeqCst) >= SYNC_IDLE_MS {
            self.end_sync(conn, SyncEnd::Idle);
            return false;
        }
        let count = self.offline_count.load(Ordering::SeqCst);
        if self.state().received != Some(count) {
            self.set_state(|s| s.received = Some(count));
        }
        true
    }

    fn end_sync(self: &Arc<Self>, conn: u64, reason: SyncEnd) {
        if self.conn.load(Ordering::SeqCst) != conn || !self.syncing() {
            return;
        }
        // Aviso ou inatividade com lote na fila: termina quando ela esvaziar. O teto não espera.
        if reason != SyncEnd::Ceiling && self.queued.load(Ordering::SeqCst) > 0 {
            let me = self.clone();
            self.spawn(async move {
                while me.queued.load(Ordering::SeqCst) > 0 && me.conn.load(Ordering::SeqCst) == conn {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                me.end_sync(conn, reason);
            });
            return;
        }
        let why = match reason {
            SyncEnd::Notice => "aviso do WhatsApp".to_owned(),
            SyncEnd::Idle => format!("inatividade: {} s sem mensagem nova", SYNC_IDLE_MS / 1000),
            SyncEnd::Ceiling => format!("teto de {} s, sem aviso de fim", SYNC_MAX_MS / 1000),
        };
        let count = self.offline_count.load(Ordering::SeqCst);
        let secs = ((now_ms() - self.opened_at.load(Ordering::SeqCst)) as f64 / 1000.0).round() as i64;
        self.core.diag(format!("fila offline terminou em {secs}s ({why}): {count} mensagem(ns)"));
        self.set_state(|s| {
            s.syncing = Some(false);
            s.received = Some(count);
        });
    }

    /// Envio feito enquanto a conexão volta espera ela reabrir (até 1 min) em vez de falhar na hora.
    async fn wait_connected(&self) -> Result<()> {
        let mut rx = self.core.events.subscribe();
        let check = |s: &ConnectionState| -> Option<bool> {
            match s.status {
                ConnectionStatus::Conectado if self.client().is_some() => Some(true),
                ConnectionStatus::Qr | ConnectionStatus::Desconectado => Some(false),
                _ => None,
            }
        };
        let now = self.state();
        if self.client().is_some() && now.is_connected() {
            return Ok(());
        }
        if self.stopped.load(Ordering::SeqCst) || matches!(now.status, ConnectionStatus::Qr | ConnectionStatus::Desconectado) {
            bail!(WA_NOT_CONNECTED_ERROR);
        }
        let wait = async {
            loop {
                match rx.recv().await {
                    Ok(WaEvent::Connection(s)) => {
                        if let Some(ok) = check(&s) {
                            return ok;
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if let Some(ok) = check(&self.state()) {
                            return ok;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return false,
                }
            }
        };
        match tokio::time::timeout(RECONNECT_WAIT, wait).await {
            Ok(true) => Ok(()),
            _ => bail!(OFFLINE_TIMEOUT),
        }
    }

    /// Conexão aberta: estado, fila offline e as tarefas de depois (agenda, arquivadas, grupos, bloqueados).
    fn on_connected(self: &Arc<Self>, conn: u64) {
        let Some(client) = self.client() else { return };
        self.retries.store(0, Ordering::SeqCst);
        self.rejections.store(0, Ordering::SeqCst);
        self.core.diag("conectado; recebendo a fila offline");
        let pn = client.pn().map(|j| normalized(&s(&j)));
        let lid = client.lid().map(|j| normalized(&s(&j)));
        self.core.set_me(pn.clone(), lid);
        if let Err(e) = self.core.check_account(pn.as_deref()) {
            self.core.diag(format!("troca de conta não foi aplicada: {e:#}"));
        }
        self.begin_sync(pn);
        let me = self.clone();
        self.spawn(async move {
            let mut tick = tokio::time::interval(SYNC_TICK);
            tick.tick().await;
            loop {
                tick.tick().await;
                if !me.sync_tick(conn) {
                    break;
                }
            }
        });
        let me = self.clone();
        self.spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            if me.same_conn(conn) {
                me.backfill_contacts().await;
            }
        });
        let me = self.clone();
        self.spawn(async move {
            tokio::time::sleep(Duration::from_secs(25)).await;
            if me.same_conn(conn) {
                me.sync_archives().await;
            }
            // Enquanto esta conexão durar, confere a cada hora se a agenda já venceu.
            loop {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                if !me.same_conn(conn) {
                    break;
                }
                me.backfill_contacts().await;
            }
        });
        let me = self.clone();
        self.spawn(async move {
            match client.groups().list_participating().await {
                Ok(list) => {
                    for g in list {
                        if let Err(e) = me.core.set_group_name(&s(&g.id), g.subject.as_deref()) {
                            eprintln!("[whatsapp] grupo {} não foi gravado: {e:#}", g.id);
                        }
                    }
                }
                Err(e) => eprintln!("[whatsapp] grupos não carregaram: {e}"),
            }
            if let Ok(list) = client.blocking().get_blocklist().await {
                let set = list.iter().filter_map(|b| me.core.canonical(&s(&b.jid), None).ok()).collect();
                *lock(&me.blocked) = set;
            }
        });
    }

    fn on_disconnected(self: &Arc<Self>, reason: &DisconnectReason) {
        self.fail_pending(DROPPED);
        self.voice_connection_lost();
        let (code, text) = match reason {
            DisconnectReason::ServerClose { code, reason } => (*code, reason.clone()),
            other => (None, other.to_string()),
        };
        self.core.diag(format!("conexão caiu (código {}): {}", code.map_or("-".into(), |c| c.to_string()), if text.is_empty() { "sem motivo" } else { &text }));
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let rejections = if code == Some(405) { self.rejections.fetch_add(1, Ordering::SeqCst) + 1 } else { 0 };
        if code != Some(405) {
            self.rejections.store(0, Ordering::SeqCst);
        }
        let error = if rejections >= 3 { Some(VERSION_REJECTED.to_owned()) } else { connection_error_text(code, Some(&text)) };
        self.set_state(|s| {
            s.status = ConnectionStatus::Reconectando;
            s.error = error;
            s.syncing = Some(false);
        });
    }
}

/// Recusa do WhatsApp ao pedido de código, no texto que a tela mostra.
fn refusal(r: PairCodeRejection) -> PairFailure {
    match r {
        PairCodeRejection::FeatureNotAvailable => PairFailure::NotAllowed,
        _ => PairFailure::Refused,
    }
}

// ---- eventos
impl Inner {
    fn on_event(self: &Arc<Self>, ev: &Event, conn: u64) {
        if let Err(e) = self.handle(ev, conn) {
            self.core.diag(format!("erro ao tratar evento: {e:#}"));
        }
    }

    fn handle(self: &Arc<Self>, ev: &Event, conn: u64) -> Result<()> {
        match ev {
            Event::Connected(_) => self.on_connected(conn),
            Event::Disconnected(d) => self.on_disconnected(&d.reason),
            Event::PairingQrCode(q) => {
                self.qr_exhausted.store(false, Ordering::SeqCst);
                let qr = qr_data_url(&q.code)?;
                self.set_state(|s| {
                    s.status = ConnectionStatus::Qr;
                    s.qr = Some(qr);
                });
            }
            Event::PairSuccess(_) => self.core.diag("aparelho pareado; abrindo a sessão"),
            // Sem o código nem o número no log.
            Event::PairingCodeError(e) => {
                self.core.diag(format!("pareamento por número falhou: {:?}", e.rejection));
                let text = e.rejection.map_or(PairFailure::NoAnswer, refusal).to_string();
                self.set_state(|s| s.pair_error = Some(text));
            }
            Event::PairingCodeRefresh(_) => self.set_state(|s| s.pair_error = Some("O WhatsApp pediu um código novo.".into())),
            Event::PairingQrCodesExhausted(x) if !x.disconnected => {
                self.core.diag("os QRs expiraram; a conexão fica aberta por causa do código por número");
                self.qr_exhausted.store(true, Ordering::SeqCst);
                self.set_state(|s| s.qr = None);
                let me = self.clone();
                self.spawn(async move { me.renew_qr_after_code(conn).await });
            }
            Event::PairingQrCodesExhausted(_) => {
                self.core.diag("os QRs expiraram sem leitura; gerando novos");
                if let Some(c) = self.client() {
                    self.spawn(async move { c.reconnect().await });
                }
            }
            Event::LoggedOut(l) => {
                self.core.diag(format!("sessão encerrada pelo WhatsApp: {:?}", l.reason));
                self.logged_out.store(true, Ordering::SeqCst);
                self.voice_connection_lost();
                if let Some(c) = self.client() {
                    self.spawn(async move {
                        let _ = c.shutdown().await;
                    });
                }
            }
            Event::ClientOutdated(_) => {
                self.rejections.fetch_add(1, Ordering::SeqCst);
                self.set_state(|s| s.error = Some(VERSION_REJECTED.into()));
            }
            Event::StreamReplaced(_) => {
                self.core.diag("conexão substituída por outra sessão (440)");
                self.set_state(|s| s.error = connection_error_text(Some(440), None));
            }
            // Suspensão e recusa iam só para o log. 500/503 a biblioteca reconecta sozinha; nos demais ela desiste,
            // o `bot.run()` volta e o `supervise` tenta de novo com espera crescente, mantendo este texto na tela.
            Event::TemporaryBan(b) => {
                self.core.diag(format!("conta suspensa temporariamente pelo WhatsApp: {b:?}"));
                let secs = b.expire.as_secs();
                let text = temp_ban_text(b.code.code(), secs);
                self.ban_until_ms.store(if secs > 0 { now_ms() + secs as i64 * 1000 } else { 0 }, Ordering::SeqCst);
                self.banned.store(true, Ordering::SeqCst);
                self.set_state(|s| s.error = Some(text));
            }
            Event::ConnectFailure(f) => {
                self.core.diag(format!("o WhatsApp recusou a conexão: {f:?}"));
                let text = connect_failure_text(f.reason.code());
                self.set_state(|s| s.error = Some(text));
            }
            Event::OfflineSyncCompleted(_) => self.end_sync(conn, SyncEnd::Notice),
            Event::Messages(batch) => {
                let offline = batch.origin == BatchOrigin::OfflineDrain;
                let list: Vec<WaMsg> = batch.messages.iter().map(|m| events::inbound(&m.info, &m.message)).collect();
                self.core.ingest_all(&list, true, false, offline);
            }
            Event::UndecryptableMessage(u) => self.core.ingest(&events::undecryptable(&u.info), true, false)?,
            Event::ServerAck(a) => {
                if a.class.as_deref().is_none_or(|c| c == "message") {
                    self.apply_ack(&a.id, a.error.as_deref(), a.timestamp.map(|t| t.as_secs()))?;
                }
            }
            Event::Receipt(r) => self.on_receipt(r)?,
            Event::ChatPresence(p) => {
                let chat = s(&p.source.chat);
                if is_conversation(&chat) {
                    let raw = RawPresence { state: events::activity_state(&p.state), last_seen: None };
                    let (state, last_seen) = presence_of([&raw], p.source.is_group);
                    let jid = self.core.canonical(&chat, None)?;
                    self.core.emit(WaEvent::Presence(PresenceEvent { jid, state, last_seen }));
                }
            }
            Event::Presence(p) => {
                let from = s(&p.from);
                if is_conversation(&from) && !is_group(&from) {
                    let state = match p.status {
                        whatsapp_rust::wacore::types::presence::PresenceStatus::Available => PresenceState::Available,
                        _ => PresenceState::Unavailable,
                    };
                    let raw = RawPresence { state: Some(state), last_seen: p.last_seen.map(|t| t.as_secs()) };
                    let (state, last_seen) = presence_of([&raw], false);
                    let jid = self.core.canonical(&from, None)?;
                    self.core.emit(WaEvent::Presence(PresenceEvent { jid, state, last_seen }));
                }
            }
            Event::PictureUpdate(p) => {
                let jid = s(&p.jid);
                if is_group(&jid) {
                    // Grupo: o `apply_contact` ignora grupos; o aviso apaga a foto guardada e entra na conversa.
                    let mut m = events::picture_stub(&jid, p.author.as_ref().map(s), p.picture_id.as_deref(), p.timestamp.as_secs());
                    m.from_me = self.core.is_me(m.participant.as_deref());
                    self.core.ingest(&m, true, false)?;
                } else {
                    self.core.apply_contact(&jid, None, None, None, None, true)?;
                }
            }
            Event::ContactUpdate(c) => {
                let a = &c.action;
                let name = [&a.full_name, &a.first_name, &a.username].into_iter().find_map(|n| n.clone().filter(|n| !n.is_empty()));
                self.core.apply_contact(&s(&c.jid), a.lid_jid.as_deref(), a.pn_jid.as_deref(), name, None, false)?;
            }
            Event::ContactNumberChanged(c) => {
                self.core.number_changed(&normalized(&s(&c.old_jid)), &normalized(&s(&c.new_jid)), c.new_lid.as_ref().map(|lid| normalized(&s(lid))).as_deref())?;
            }
            Event::GroupUpdate(g) => self.on_group_update(g)?,
            Event::IncomingCall(c) => {
                if self.voice_swallow(c) {
                    return Ok(());
                }
                if let Some(call) = events::call_of(c) {
                    self.record_call(&call);
                }
                self.voice_signal(c);
            }
            Event::MissedCall(m) => {
                let call = CallEv {
                    id: m.call_id.clone(),
                    from: s(&m.from),
                    caller_pn: None,
                    group_jid: None,
                    is_group: false,
                    is_video: false,
                    offline: false,
                    at_secs: Some(m.timestamp.as_secs()),
                    status: CallStatus::Timeout,
                };
                self.record_call(&call);
                self.voice_missed(&m.call_id);
            }
            Event::CallEndedElsewhere(e) => self.voice_elsewhere(&e.call_id),
            Event::ArchiveUpdate(u) => {
                if let Some(a) = u.action.archived {
                    self.chat_change(&u.jid, ChatChange::Archived(a))?;
                }
            }
            Event::PinUpdate(u) => {
                if let Some(p) = u.action.pinned {
                    self.chat_change(&u.jid, ChatChange::Pinned(p))?;
                }
            }
            Event::MuteUpdate(u) => {
                let end = mute_end_of(u.action.muted.unwrap_or(false), u.action.mute_end_timestamp);
                self.chat_change(&u.jid, ChatChange::MuteEnd(end))?;
            }
            Event::MarkChatAsReadUpdate(u) => match u.action.read {
                Some(false) => self.chat_change(&u.jid, ChatChange::MarkedUnread)?,
                Some(true) => {
                    let up_to = u.action.message_range.as_option().and_then(|r| r.last_message_timestamp).filter(|t| *t > 0);
                    self.chat_change(&u.jid, ChatChange::ReadUpTo(up_to))?;
                }
                None => {}
            },
            Event::StarUpdate(u) => {
                if let Some(starred) = u.action.starred {
                    let chat = s(&u.chat_jid);
                    if is_conversation(&chat) {
                        let jid = self.core.canonical(&chat, None)?;
                        if let Some(message) = self.store().set_starred(&jid, &u.message_id, starred)? {
                            self.emit_update(&jid, message)?;
                        }
                    }
                }
            }
            Event::LabelEditUpdate(l) => {
                let a = &l.action;
                let label = WaLabelIn {
                    id: l.label_id.clone(),
                    name: a.name.clone().unwrap_or_default(),
                    color: a.color.map(f64::from),
                    deleted: a.deleted,
                    predefined_id: a.predefined_id.filter(|p| *p != 0).map(serde_json::Value::from),
                };
                if self.store().apply_wa_label(&label, None)? {
                    self.core.emit(WaEvent::Reload);
                }
            }
            Event::LabelAssociationUpdate(l) => {
                let chat = s(&l.chat_jid);
                if is_conversation(&chat) {
                    let jid = self.core.canonical(&chat, None)?;
                    if let Some(c) = self.store().apply_wa_association(&jid, &l.label_id, l.action.labeled.unwrap_or(false))? {
                        self.core.emit(WaEvent::Chat(Box::new(c)));
                    }
                }
            }
            Event::QuickReplyUpdate(q) => {
                if let Some((list, index)) = lock(&self.quick).as_mut() {
                    let item = QuickReplySync {
                        shortcut: q.action.shortcut.clone().unwrap_or_default(),
                        text: q.action.message.clone().unwrap_or_default(),
                        deleted: q.action.deleted.unwrap_or(false),
                    };
                    match index.get(&q.id) {
                        Some(&i) => list[i] = item,
                        None => {
                            index.insert(q.id.clone(), list.len());
                            list.push(item);
                        }
                    }
                }
            }
            Event::UnarchiveChatsSettingUpdate(u) => self.store().set_keep_archived(!u.unarchive_chats),
            Event::HistorySync(h) => {
                if let Some(sync) = h.get() {
                    self.core.apply_history(sync, h.sync_type());
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn emit_update(&self, chat_jid: &str, message: Message) -> Result<()> {
        if let Some(chat) = self.store().get_chat(chat_jid)? {
            self.core.emit(WaEvent::Update(Box::new(MessageAndChat { message, chat })));
        }
        Ok(())
    }

    fn emit_chat(&self, chat: Option<Chat>) {
        if let Some(c) = chat {
            self.core.emit(WaEvent::Chat(Box::new(c)));
        }
    }

    /// Ack do servidor: sem erro a mensagem chegou ao WhatsApp (um tique); com erro, foi recusada.
    fn apply_ack(&self, id: &str, error: Option<&str>, t: Option<i64>) -> Result<()> {
        let waiting = lock(&self.acks).remove(id);
        if let Some(code) = error.filter(|e| !e.is_empty()) {
            if let Some(w) = waiting {
                let _ = w.tx.send(Err(ack_error(code)));
            }
            return Ok(());
        }
        if let Some(w) = waiting {
            // Quem enviou grava o tique depois de gravar a mensagem.
            let _ = w.tx.send(Ok(t));
            return Ok(());
        }
        let late = lock(&self.abandoned).remove(id);
        if let Some(a) = late {
            // Confirmação atrasada de algo que já tinha saído da tela: a mensagem chegou, então volta.
            let m = sent_msg(&a.remote, id, &a.message, a.secs);
            self.core.ingest(&m, true, false)?;
            let chat = self.core.canonical(&a.remote, None)?;
            self.mark_server_ack(&chat, id, t)?;
        }
        Ok(())
    }

    /// `t` é o horário do servidor: passa a valer no lugar do relógio deste computador.
    fn mark_server_ack(&self, chat: &str, id: &str, t: Option<i64>) -> Result<()> {
        let moved = match t.filter(|t| *t > 0) {
            Some(t) => self.store().set_sent_at(chat, id, arrival_at(t, now_ms()))?,
            None => false,
        };
        let message = match self.store().set_ack(chat, id, SERVER_ACK)? {
            Some(m) => Some(m),
            None if moved => self.store().get_message(chat, id)?,
            None => None,
        };
        if let Some(m) = message {
            self.emit_update(chat, m)?;
        }
        Ok(())
    }

    fn on_receipt(self: &Arc<Self>, r: &whatsapp_rust::wacore::types::events::Receipt) -> Result<()> {
        let Some(kind) = events::receipt_of(&r.r#type) else { return Ok(()) };
        let src = &r.source;
        let chat_raw = s(&src.chat);
        if !is_conversation(&chat_raw) {
            return Ok(());
        }
        let sender = s(&src.sender);
        let sender_is_me = self.core.is_me(Some(&sender));
        let alt = if src.is_group {
            None
        } else if sender_is_me {
            src.recipient_alt.as_ref().map(s)
        } else {
            src.sender_alt.as_ref().map(s).filter(|a| !self.core.is_me(Some(a)))
        };
        let chat = self.core.canonical(&chat_raw, alt.as_deref())?;
        let ids: Vec<String> = r.message_ids.iter().map(|i| i.as_str().to_owned()).collect();
        match kind {
            // Outro aparelho meu (o celular) leu a conversa.
            Receipt::ReadHere => self.core.read_elsewhere(&chat, &ids, None)?,
            // Em grupo, a leitura feita no celular chega com o meu próprio número.
            Receipt::Mine(4 | 5) if src.is_group && sender_is_me => self.core.read_elsewhere(&chat, &ids, None)?,
            Receipt::Mine(_) if sender_is_me => {}
            Receipt::Mine(status) if !src.is_group => {
                for id in &ids {
                    if let Some(m) = self.store().set_ack(&chat, id, status)? {
                        self.emit_update(&chat, m)?;
                    }
                }
            }
            Receipt::Mine(status) => {
                let who = self.core.canonical(&sender, src.sender_alt.as_ref().map(s).as_deref())?;
                let at = Some(r.timestamp.as_millis());
                let receipt = ReceiptIn {
                    delivered_at: if status == 3 { at } else { None },
                    read_at: if status == 4 { at } else { None },
                    played_at: if status == 5 { at } else { None },
                };
                for id in ids {
                    let Some(result) = self.store().record_receipt(&chat, &id, &who, &receipt)? else { continue };
                    self.emit_update(&chat, result.message)?;
                    // Lida por todos (menos eu): tique azul, como o celular.
                    let me = self.clone();
                    let chat = chat.clone();
                    let read_count = result.read_count;
                    self.spawn(async move {
                        let Ok(people) = me.participants_of(&chat).await else { return };
                        let others = people.iter().filter(|p| !p.me).count() as i64;
                        if others == 0 || read_count < others {
                            return;
                        }
                        if let Ok(Some(read)) = me.store().set_ack(&chat, &id, 4) {
                            let _ = me.emit_update(&chat, read);
                        }
                    });
                }
            }
        }
        Ok(())
    }

    /// Arquivar, fixar, silenciar e lida/não lida feitos no celular.
    fn chat_change(&self, raw: &Jid, change: ChatChange) -> Result<()> {
        let raw = s(raw);
        if !is_conversation(&raw) {
            return Ok(());
        }
        let jid = self.core.canonical(&raw, None)?;
        let Some(current) = self.store().get_chat(&jid)? else { return Ok(()) };
        let patch = match change {
            ChatChange::Archived(a) if current.archived != a => ChatPatch { archived: Some(a), ..Default::default() },
            ChatChange::Pinned(p) if p != current.pinned_at.is_some() => ChatPatch { pinned: Some(p), ..Default::default() },
            ChatChange::MuteEnd(end) if muted_until_of(end) != current.muted_until => {
                ChatPatch { muted_until: Some(muted_until_of(end)), ..Default::default() }
            }
            ChatChange::MarkedUnread if !current.marked_unread => ChatPatch { marked_unread: Some(true), ..Default::default() },
            ChatChange::ReadUpTo(up_to) => {
                // A releitura do estado traz ações antigas: sem horário só sai a marca (0).
                return self.core.read_elsewhere(&jid, &[], Some(up_to.map_or(0, |t| t * 1000 + 999)));
            }
            _ => return Ok(()),
        };
        self.store().update_chat(&jid, &patch, None)?;
        if let Some(chat) = self.store().get_chat(&jid)?
            && chat.last_at > 0
        {
            self.core.emit(WaEvent::Chat(Box::new(chat)));
        }
        Ok(())
    }

    /// Aviso de grupo: vira mensagem de sistema na conversa e atualiza nome e lista guardada.
    fn on_group_update(&self, g: &whatsapp_rust::wacore::types::events::GroupUpdate) -> Result<()> {
        let group = s(&g.group_jid);
        match &*g.action {
            G::Subject { subject, .. } => {
                self.core.forget_group(&group);
                self.core.set_group_name(&group, Some(subject.as_str()))?;
            }
            _ => self.core.forget_group(&group),
        }
        let actor = g.participant.as_ref().map(s);
        let Some((stub, params)) = events::group_stub(&g.action, actor.as_deref()) else { return Ok(()) };
        let at = g.timestamp.as_secs();
        let m = WaMsg {
            remote_jid: group.clone(),
            from_me: self.core.is_me(actor.as_deref()),
            id: events::stub_id(g.notification_id.as_deref(), g.action_index, &group, at),
            participant: actor,
            participant_alt: g.participant_pn.as_ref().map(s),
            timestamp: at,
            stub_type: Some(stub),
            stub_params: params,
            ..Default::default()
        };
        self.core.ingest(&m, g.offline.is_none(), false)
    }
}

/// Eco de uma mensagem enviada daqui, como o Baileys devolvia no `sendMessage`.
fn sent_msg<'a>(remote: &str, id: &str, message: &'a wa::Message, secs: i64) -> WaMsg<'a> {
    WaMsg {
        remote_jid: remote.to_owned(),
        from_me: true,
        id: id.to_owned(),
        message: Some(message),
        timestamp: secs,
        status: Some(PENDING),
        ..Default::default()
    }
}

// ---- envio
impl Inner {
    /// Mede e registra a tentativa no evento `delivery`; o erro sobe em português.
    async fn tracked<T, F>(&self, kind: &str, jid: &str, run: F, id_of: impl Fn(&T) -> Option<String>) -> Result<T>
    where
        F: Future<Output = Result<T>>,
    {
        let started = Instant::now();
        let result = async {
            self.wait_connected().await?;
            run.await
        }
        .await;
        let ms = started.elapsed().as_millis() as u64;
        match result {
            Ok(v) => {
                self.core.emit(WaEvent::Delivery(DeliveryEntry { kind: kind.into(), jid: jid.into(), id: id_of(&v), ok: true, ms, error: None }));
                Ok(v)
            }
            Err(e) => {
                let message = e.to_string();
                self.core.emit(WaEvent::Delivery(DeliveryEntry { kind: kind.into(), jid: jid.into(), id: None, ok: false, ms, error: Some(message.clone()) }));
                Err(anyhow!(send_error_text(&message)))
            }
        }
    }

    /// Prazo das mensagens temporárias da conversa, se ligadas.
    fn ephemeral_of(&self, jid: &str) -> Option<u32> {
        self.store().get_chat(jid).ok().flatten().and_then(|c| c.ephemeral).filter(|e| *e > 0).map(|e| e as u32)
    }

    /// Envia e só devolve depois do ack do servidor; sem ack a tempo, a mensagem sai da conversa.
    async fn send_confirmed(&self, jid: &str, message: wa::Message, id: Option<String>) -> Result<String> {
        let client = self.ready()?;
        let to = jid_of(jid)?;
        let id = id.unwrap_or_else(|| client.generate_message_id().to_string());
        let mut opts = whatsapp_rust::SendOptions::default().with_message_id(MessageId::new(&id).map_err(err)?);
        if let Some(e) = self.ephemeral_of(jid) {
            opts = opts.with_ephemeral_expiration(e);
        }
        // O ack pode chegar antes do `send` voltar: a espera fica registrada antes de enviar.
        let (tx, rx) = oneshot::channel();
        lock(&self.acks).insert(id.clone(), Waiter { tx });
        let mut retried = false;
        let sent = loop {
            match client.send(SendRequest::new(&to, message.clone()).with_options(opts.clone())).await {
                Ok(s) => break s,
                Err(e) => {
                    let e = err(e);
                    let text = e.to_string();
                    self.diagnose_group_refusal(jid, &text).await;
                    // A recusa vem antes de a mensagem sair (pedido de preparo), então repetir com o mesmo id não duplica.
                    if !retried && retryable_group_refusal(jid, &text) {
                        retried = true;
                        let who = jid.split('@').next().unwrap_or(jid);
                        self.core.diag(format!("envio ao grupo {who} recusado com 400; tentando de novo"));
                        tokio::time::sleep(GROUP_RETRY_DELAY).await;
                        continue;
                    }
                    lock(&self.acks).remove(&id);
                    return Err(e);
                }
            }
        };
        let remote = jid.to_owned();
        let chat = self.core.canonical(&remote, None)?;
        let secs = now_ms() / 1000;
        self.core.ingest(&sent_msg(&remote, &id, &sent.message, secs), true, false)?;
        let outcome = match tokio::time::timeout(ACK_TIMEOUT, rx).await {
            Ok(Ok(Ok(t))) => Ok(t),
            Ok(Ok(Err(e))) => Err(anyhow!(e)),
            Ok(Err(_)) => Err(anyhow!(DROPPED)),
            Err(_) => {
                lock(&self.acks).remove(&id);
                Err(anyhow!("O WhatsApp não confirmou o recebimento em {} s. Confira a conexão e tente de novo.", ACK_TIMEOUT.as_secs()))
            }
        };
        match outcome {
            Ok(t) => {
                self.mark_server_ack(&chat, &id, t)?;
                Ok(id)
            }
            Err(e) => {
                let mut abandoned = lock(&self.abandoned);
                abandoned.retain(|_, a| a.since.elapsed() < ABANDONED_TTL);
                abandoned.insert(id.clone(), Abandoned { since: Instant::now(), remote, message: sent.message.clone(), secs });
                drop(abandoned);
                if self.store().delete_message(&chat, &id)?
                    && let Some(c) = self.store().get_chat(&chat)?
                {
                    self.core.emit(WaEvent::Remove(Box::new(RemoveEvent { chat_jid: chat, id, chat: c })));
                }
                Err(e)
            }
        }
    }

    /// Envio para grupo recusado pelo servidor antes de sair (ex.: `code=400, text=bad-request`): o erro
    /// não diz qual consulta falhou. Refaz uma a uma as consultas do envio (dados do grupo, aparelhos dos
    /// participantes, chaves dos aparelhos) e grava no conexao.log qual foi recusada e para quem.
    async fn diagnose_group_refusal(&self, jid: &str, error: &str) {
        if !is_group(jid) || !error.contains("server error response") {
            return;
        }
        {
            let mut probed = lock(&self.probed);
            probed.retain(|_, at| at.elapsed() < PROBE_INTERVAL);
            if probed.insert(jid.to_owned(), Instant::now()).is_some() {
                return;
            }
        }
        let (Ok(client), Ok(group)) = (self.ready(), jid_of(jid)) else {
            return;
        };
        let who = jid.split('@').next().unwrap_or(jid);
        let diag = |line: String| self.core.diag(format!("diagnóstico do envio ao grupo {who}: {line}"));
        let meta = match client.groups().fetch_metadata(&group).await {
            Ok(m) => m,
            Err(e) => return diag(format!("dados do grupo recusados ({e})")),
        };
        let people: Vec<Jid> = meta.participants.iter().map(|p| p.jid.clone()).collect();
        diag(format!("dados do grupo ok ({} participantes, endereçamento {:?})", people.len(), meta.addressing_mode));
        let devices = match client.signal().get_user_devices(&people).await {
            Ok(d) => d,
            Err(e) => {
                let mut refused = Vec::new();
                for p in people.iter().take(PROBE_MAX) {
                    if let Err(e) = client.signal().get_user_devices(std::slice::from_ref(p)).await {
                        refused.push(format!("{p} ({e})"));
                    }
                }
                return diag(format!("aparelhos dos participantes recusados ({e}); um a um: {}", probe_list(&refused)));
            }
        };
        diag(format!("aparelhos ok ({} aparelhos)", devices.len()));
        if let Err(e) = client.signal().assert_sessions(&devices).await {
            let mut refused = Vec::new();
            for d in devices.iter().take(PROBE_MAX) {
                if let Err(e) = client.signal().assert_sessions(std::slice::from_ref(d)).await {
                    refused.push(format!("{d} ({e})"));
                }
            }
            return diag(format!("chaves dos aparelhos recusadas ({e}); um a um: {}", probe_list(&refused)));
        }
        diag("dados do grupo, aparelhos e chaves passaram; a recusa veio de outra etapa do envio".into());
    }

    /// Metadados do grupo, guardados por 5 min.
    async fn group_meta(&self, jid: &str) -> Result<Arc<GroupMetadata>> {
        if let Some((at, meta)) = lock(&self.core.groups).get(jid)
            && at.elapsed().as_millis() < GROUP_TTL_MS
        {
            return Ok(meta.clone());
        }
        let client = self.ready()?;
        let meta = Arc::new(client.groups().fetch_metadata(&jid_of(jid)?).await.map_err(err)?);
        lock(&self.core.groups).insert(jid.to_owned(), (Instant::now(), meta.clone()));
        self.core.set_group_name(jid, meta.subject.as_deref())?;
        Ok(meta)
    }

    async fn send_text(&self, jid: &str, text: &str, opts: &SendOptions) -> Result<Option<String>> {
        self.ready()?;
        // "Reenviar" de algo que o WhatsApp confirmou depois de a tela dar como falha: já saiu.
        if let Some(id) = &opts.id
            && self.store().get_message(jid, id)?.and_then(|m| m.ack).unwrap_or(0) >= SERVER_ACK
        {
            return Ok(Some(id.clone()));
        }
        let all = opts.mention_all && is_group(jid);
        // "@todos": marca o grupo e menciona cada participante.
        let everyone: Vec<String> = if all {
            self.group_meta(jid).await?.participants.iter().map(|p| s(&p.jid)).filter(|p| !self.core.is_me(Some(p))).collect()
        } else {
            Vec::new()
        };
        let mut seen = HashSet::new();
        let list: Vec<String> = opts.mentions.iter().cloned().chain(everyone).filter(|m| seen.insert(m.clone())).collect();
        let ctx = context_for(jid, opts.quoted.as_ref(), opts, list, all);
        let id = self.send_confirmed(jid, text_message(text, ctx, opts.link_preview.as_ref()), opts.id.clone()).await?;
        Ok(Some(id))
    }

    async fn upload(&self, spec: &FileSpec, body: Vec<u8>) -> Result<Uploaded> {
        let client = self.ready()?;
        let up = client.upload(body, spec.upload_kind(), UploadOptions::default()).await.map_err(err)?;
        Ok(Uploaded {
            url: up.url,
            direct_path: up.direct_path,
            media_key: up.media_key.to_vec(),
            file_enc_sha256: up.file_enc_sha256.to_vec(),
            file_sha256: up.file_sha256.to_vec(),
            file_length: up.file_length,
            media_key_timestamp: up.media_key_timestamp,
            streaming_sidecar: up.streaming_sidecar,
        })
    }

    /// Arquivo, foto, vídeo, áudio, voz ou figurinha; `album`: chave do cabeçalho do álbum.
    async fn send_file(&self, jid: &str, mut file: OutgoingFile, quoted: Option<&MessageKeyRef>, opts: &SendOptions, album: Option<(&str, &str)>) -> Result<String> {
        let spec = FileSpec::of(&file);
        if file.view_once && !spec.allows_view_once() {
            bail!("Visualização única só vale para foto, vídeo e mensagem de voz.");
        }
        let up = self.upload(&spec, std::mem::take(&mut file.body)).await?;
        let mut message = if file.view_once {
            let ctx = context_for(jid, quoted, &SendOptions::default(), Vec::new(), false);
            wrap_view_once(media_message(&spec, &file, up, ctx, true), spec.field == outgoing::Field::Voice)
        } else {
            let ctx = context_for(jid, quoted, opts, Vec::new(), false);
            media_message(&spec, &file, up, ctx, false)
        };
        if let Some((remote, id)) = album {
            associate_album(&mut message, remote, id, secret());
        }
        self.send_confirmed(jid, message, None).await
    }

    async fn send_album(&self, jid: &str, files: Vec<OutgoingFile>, opts: &SendOptions, ids: &Mutex<Vec<String>>) -> Result<String> {
        let client = self.ready()?;
        let (images, videos) = album_counts(files.iter().map(|f| f.mimetype.as_str()))?;
        let to = jid_of(jid)?;
        let mut header_opts = whatsapp_rust::SendOptions::default();
        if let Some(e) = self.ephemeral_of(jid) {
            header_opts = header_opts.with_ephemeral_expiration(e);
        }
        let header = client
            .send(SendRequest::new(&to, outgoing::album_header(images, videos, secret())).with_options(header_opts))
            .await
            .map_err(|e| anyhow!("O WhatsApp não devolveu o cabeçalho do álbum. ({e})"))?;
        let parent_id = header.message_id.to_string();
        let parent_remote = s(&header.to);
        for (i, file) in files.into_iter().enumerate() {
            let quoted = if i == 0 { opts.quoted.as_ref() } else { None };
            let id = self.send_file(jid, file, quoted, opts, Some((&parent_remote, &parent_id))).await?;
            lock(ids).push(id);
        }
        Ok(parent_id)
    }

    /// A conversa endereça enquetes pelo LID? Guardado por conversa, depois o grupo, depois o padrão.
    async fn poll_uses_lid(&self, jid: &str, raw: &str) -> Result<bool> {
        if let Some(v) = self.store().get_setting(&format!("poll_lid:{jid}"))? {
            return Ok(v == "1");
        }
        if is_group(raw) {
            return Ok(matches!(self.group_meta(jid).await?.addressing_mode, AddressingMode::Lid));
        }
        if is_lid(raw) || self.store().last_incoming_is_lid(jid)? {
            return Ok(true);
        }
        Ok(self.store().get_setting("poll_lid")?.as_deref() == Some("1"))
    }

    async fn vote(&self, jid: &str, poll_id: &str, options: &[String]) -> Result<Option<Message>> {
        let client = self.ready()?;
        let Some(r) = self.store().poll_ref(jid, poll_id)? else { bail!("Enquete não encontrada.") };
        let Some(secret) = r.poll.get("secret").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) else {
            bail!("Esta enquete chegou antes desta versão do app; vote pelo celular.")
        };
        let known: Vec<&str> = r.poll.get("options").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|o| o.as_str()).collect()).unwrap_or_default();
        let valid: Vec<String> = options.iter().filter(|o| known.contains(&o.as_str())).cloned().collect();
        if r.poll.get("selectable").and_then(|v| v.as_i64()) == Some(1) && valid.len() > 1 {
            bail!("Esta enquete aceita só uma opção.");
        }
        let key = &r.key;
        // A cifra usa os JIDs como a conversa endereça: LID ou número.
        let lid_mode = self.poll_uses_lid(jid, &key.raw_jid).await?;
        let (my_pn, my_lid) = self.core.me.read().unwrap_or_else(|e| e.into_inner()).clone();
        let my_jid = match (lid_mode, my_lid) {
            (true, Some(l)) => l,
            _ => my_pn.ok_or_else(|| anyhow!(WA_NOT_CONNECTED_ERROR))?,
        };
        let author = normalized(key.participant.as_deref().unwrap_or(&key.raw_jid));
        let author_alt = if is_lid(&author) { self.store().pn_for_lid(&author)? } else { self.store().lid_for_pn(&author)? };
        let creator = if key.from_me {
            my_jid.clone()
        } else if is_lid(&author) == lid_mode {
            author.clone()
        } else {
            author_alt.unwrap_or_else(|| author.clone())
        };
        let secret = base64::engine::general_purpose::STANDARD.decode(secret)?;
        let (payload, iv) = crate::poll::encrypt_vote(&valid, &secret, poll_id, &creator, &my_jid)?;
        // Conversa 1:1 em LID: o voto segue para o LID do contato, como o WhatsApp Web.
        let group = is_group(&key.raw_jid);
        let peer_lid = if group {
            None
        } else if is_lid(&key.raw_jid) {
            Some(key.raw_jid.clone())
        } else {
            self.store().lid_for_pn(&normalized(&key.raw_jid))?
        };
        let destination = match peer_lid {
            Some(l) if !group && lid_mode => l,
            _ => key.raw_jid.clone(),
        };
        eprintln!("Voto da enquete {poll_id}: criador {creator}, votante {my_jid}, destino {destination}.");
        let mut ck = wa::MessageKey::default();
        ck.remote_jid = Some(destination.clone());
        ck.id = Some(poll_id.to_owned());
        ck.from_me = Some(key.from_me);
        if group {
            ck.participant = Some(creator.clone());
        }
        let mut enc = wa::message::PollEncValue::default();
        enc.enc_payload = Some(payload);
        enc.enc_iv = Some(iv);
        let mut up = wa::message::PollUpdateMessage::default();
        up.poll_creation_message_key = MessageField::some(ck);
        up.vote = MessageField::some(enc);
        up.sender_timestamp_ms = Some(now_ms());
        let mut m = wa::Message::default();
        m.poll_update_message = MessageField::some(up);
        // A biblioteca marca o voto como de enquete (`polltype=vote`), senão o servidor não entrega aos outros aparelhos.
        client.send(SendRequest::new(&jid_of(&destination)?, m)).await.map_err(err)?;
        let message = self.store().record_vote(jid, poll_id, "me", &valid, None)?;
        if let Some(m) = &message {
            self.emit_update(jid, m.clone())?;
        }
        Ok(message)
    }

    fn key_ref(&self, jid: &str, id: &str) -> Result<MessageKeyRef> {
        self.store().message_key(jid, id)?.ok_or_else(|| anyhow!("Mensagem não encontrada."))
    }

    async fn participants_of(&self, jid: &str) -> Result<Vec<Participant>> {
        if !is_group(jid) {
            return Ok(Vec::new());
        }
        let meta = self.group_meta(jid).await?;
        let mut list = Vec::with_capacity(meta.participants.len());
        for p in &meta.participants {
            let raw = s(&p.jid);
            let alt = p.phone_number.as_ref().map(s);
            let canonical = self.core.canonical(&raw, alt.as_deref())?;
            list.push(Participant {
                name: self.core.name_of(&raw, alt.as_deref())?.unwrap_or_else(|| "Participante".into()),
                phone: is_pn(&canonical).then(|| user(&canonical).to_owned()),
                admin: p.is_admin(),
                me: self.core.is_me(Some(&raw)),
                jid: raw,
            });
        }
        sort_participants(&mut list);
        Ok(list)
    }
}

// ---- estado do app (arquivar, silenciar, fixar, etiquetas)
impl Inner {
    /// Jid cru da conversa e o intervalo da última mensagem, que as ações de conversa (arquivar, ler, apagar) enviam.
    fn last_range(&self, jid: &str) -> Result<Option<(Jid, wa::sync_action_value::SyncActionMessageRange)>> {
        let Some(last) = self.store().last_message_key(jid)? else { return Ok(None) };
        let raw = jid_of(&last.raw_jid)?;
        let participant = last.participant.as_deref().map(jid_of).transpose()?;
        let msg = MessageRef::new(&raw, MessageId::new(&last.id).map_err(err)?, participant.as_ref(), last.from_me).map_err(err)?;
        let range = message_range(last.at / 1000, None, [(msg, last.at / 1000)]);
        Ok(Some((raw, range)))
    }

    /// Jid cru da conversa (o da última mensagem, que pode ser o LID), ou o próprio jid.
    fn raw_jid_of(&self, jid: &str) -> Result<Jid> {
        jid_of(&self.store().last_message_key(jid)?.map_or_else(|| jid.to_owned(), |k| k.raw_jid))
    }

    async fn push_archives(&self, client: &Client) -> Result<()> {
        let list: Vec<(String, bool)> = lock(&self.pending_archive).iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (jid, archived) in list {
            if let Some((raw, range)) = self.last_range(&jid)? {
                let actions = client.chat_actions();
                if archived { actions.archive_chat(&raw, Some(range)).await } else { actions.unarchive_chat(&raw, Some(range)).await }.map_err(err)?;
            }
            let mut p = lock(&self.pending_archive);
            if p.get(&jid) == Some(&archived) {
                p.remove(&jid);
            }
        }
        Ok(())
    }

    async fn push_mutes(&self, client: &Client) -> Result<()> {
        let list: Vec<(String, Option<i64>)> = lock(&self.pending_mute).iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (jid, until) in list {
            let raw = self.raw_jid_of(&jid)?;
            let actions = client.chat_actions();
            match mute_of(until) {
                Mute::Off => actions.unmute_chat(&raw).await,
                Mute::Forever => actions.mute_chat(&raw).await,
                Mute::Until(ms) => actions.mute_chat_until(&raw, ms).await,
            }
            .map_err(err)?;
            let mut p = lock(&self.pending_mute);
            if p.get(&jid) == Some(&until) {
                p.remove(&jid);
            }
        }
        Ok(())
    }

    async fn push_pins(&self, client: &Client) -> Result<()> {
        let list: Vec<(String, bool)> = lock(&self.pending_pin).iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (jid, pinned) in list {
            let raw = self.raw_jid_of(&jid)?;
            let actions = client.chat_actions();
            if pinned { actions.pin_chat(&raw).await } else { actions.unpin_chat(&raw).await }.map_err(err)?;
            let mut p = lock(&self.pending_pin);
            if p.get(&jid) == Some(&pinned) {
                p.remove(&jid);
            }
        }
        Ok(())
    }

    async fn push_labels(&self, client: &Client) -> Result<()> {
        let list: Vec<(String, Vec<(String, bool)>)> =
            lock(&self.pending_labels).iter().map(|(k, v)| (k.clone(), v.iter().map(|(l, a)| (l.clone(), *a)).collect())).collect();
        for (jid, labels) in list {
            let raw = self.raw_jid_of(&jid)?;
            for (label, add) in labels {
                let l = client.labels();
                if add { l.add_chat_label(&label, &raw).await } else { l.remove_chat_label(&label, &raw).await }.map_err(err)?;
                let mut p = lock(&self.pending_labels);
                if let Some(m) = p.get_mut(&jid) {
                    if m.get(&label) == Some(&add) {
                        m.remove(&label);
                    }
                    if m.is_empty() {
                        p.remove(&jid);
                    }
                }
            }
        }
        Ok(())
    }

    async fn resync(&self, client: &Client, names: impl IntoIterator<Item = WAPatchName>, mode: AppStateResyncMode) -> Result<()> {
        match client.resync_app_state(names, mode).await {
            Ok(report) => match resync_error(report.all_synced()) {
                Some(e) => bail!(e),
                None => Ok(()),
            },
            Err(AppStateError::NotConnected) => bail!(WA_NOT_CONNECTED_ERROR),
            Err(AppStateError::InvalidRequest(e)) => bail!("{e}"),
            Err(_) => bail!(MISSING_KEY),
        }
    }

    /// Envia o que ficou pendente e relê o arquivamento do celular (o histórico inicial não traz isso direito).
    async fn sync_archives(&self) {
        let Some(client) = self.client() else { return };
        let run = async {
            self.push_archives(&client).await?;
            self.push_mutes(&client).await?;
            self.push_pins(&client).await?;
            // Sem evento de "chave nova" do celular, as etiquetas pendentes também vão aqui.
            self.push_labels(&client).await?;
            self.resync(&client, [WAPatchName::RegularLow], AppStateResyncMode::Incremental).await
        };
        if let Err(e) = run.await {
            eprintln!("Sincronizar arquivadas com o celular falhou: {e}");
        }
    }

    /// Agenda do celular relida a cada 6 h.
    async fn backfill_contacts(&self) {
        let Some(client) = self.client() else { return };
        let last = self.store().get_setting("contacts_backfill").ok().flatten().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        if now_ms() - last < CONTACTS_EVERY_MS {
            return;
        }
        let run = async {
            self.resync(&client, [WAPatchName::CriticalUnblockLow], AppStateResyncMode::Snapshot).await?;
            self.store().set_setting("contacts_backfill", Some(&now_ms().to_string()))?;
            self.core.emit(WaEvent::Reload);
            Ok::<_, anyhow::Error>(())
        };
        if let Err(e) = run.await {
            eprintln!("[whatsapp] agenda não sincronizou: {e}");
        }
    }

    /// Espera a thread de eventos esvaziar (eventos da releitura chegam depois de ela voltar).
    async fn drain_events(&self) {
        let until = Instant::now() + Duration::from_secs(3);
        tokio::time::sleep(Duration::from_millis(50)).await;
        while self.queued.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[async_trait]
impl WaClient for WhatsApp {
    fn state(&self) -> ConnectionState {
        self.0.state()
    }

    fn calls_supported(&self) -> bool {
        self.0.voice
    }
    fn current_call(&self) -> Option<inbox_core::calls::Call> {
        self.0.calls.current()
    }
    fn call_video(&self) -> Option<inbox_core::call_video::Frames> {
        self.0.calls.video()
    }
    fn call_devices(&self) -> (Vec<inbox_core::call_audio::AudioDevice>, Option<String>) {
        let audio = self.0.calls.audio();
        (audio.devices(), audio.device())
    }
    fn set_call_device(&self, id: Option<&str>) -> Result<Option<String>> {
        let audio = self.0.calls.audio();
        audio.set_device(id)?;
        Ok(audio.device())
    }
    fn own_video(&self) -> Option<inbox_core::call_video::Frames> {
        self.0.calls.own_video()
    }
    fn release_camera(&self) {
        self.0.camera_release();
    }
    async fn call_camera(&self, id: &str, on: bool, device: Option<&str>) -> Result<inbox_core::calls::Call> {
        self.0.voice_camera(id, on, device).await
    }
    async fn call_video_request(&self, id: &str, accept: bool) -> Result<inbox_core::calls::Call> {
        self.0.voice_video(id, accept).await
    }
    async fn start_call(&self, jid: &str, video: bool) -> Result<inbox_core::calls::Call> {
        self.0.voice_dial(jid, video).await
    }
    async fn accept_call(&self, id: &str, camera: bool) -> Result<inbox_core::calls::Call> {
        self.0.voice_accept(id, camera).await
    }
    async fn reject_call(&self, id: &str) -> Result<inbox_core::calls::Call> {
        self.0.voice_reject(id).await
    }
    async fn hangup_call(&self, id: &str) -> Result<inbox_core::calls::Call> {
        self.0.voice_hangup(id).await
    }
    async fn mute_call(&self, id: &str, muted: bool) -> Result<inbox_core::calls::Call> {
        self.0.voice_mute(id, muted).await
    }

    fn subscribe(&self) -> broadcast::Receiver<WaEvent> {
        self.0.core.events.subscribe()
    }

    async fn start(&self) -> Result<()> {
        let _ = self.0.rt.set(Handle::current());
        self.0.stopped.store(false, Ordering::SeqCst);
        if self.0.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        tokio::spawn(self.0.clone().supervise());
        Ok(())
    }

    async fn stop(&self) -> Result<()> {
        self.0.stopped.store(true, Ordering::SeqCst);
        self.0.stops.fetch_add(1, Ordering::SeqCst);
        self.0.wake.notify_one();
        self.0.camera_release();
        if let Some(c) = self.0.client() {
            let _ = c.shutdown().await;
        }
        Ok(())
    }

    async fn pair_with_phone(&self, phone: &str) -> Result<PairCode> {
        let inner = &self.0;
        let _one = inner.pairing.try_lock().map_err(|_| PairFailure::Busy)?;
        match inner.state().status {
            ConnectionStatus::Conectado => return Err(PairFailure::AlreadyConnected.into()),
            ConnectionStatus::Qr => {}
            _ => return Err(PairFailure::NotReady.into()),
        }
        let client = inner.client().ok_or(PairFailure::NotReady)?;
        // A biblioteca só aceita um código vivo por vez: "Gerar outro" retira o anterior.
        client.cancel_pair_code().await;
        inner.set_state(|s| s.pair_error = None);
        let validity = PairCodeUtils::code_validity();
        let started = Instant::now();
        inner.pair_until.store(now_ms() + validity.as_millis() as i64, Ordering::SeqCst);
        let options = PairCodeOptions { phone_number: phone.to_owned(), ..Default::default() };
        let code = client.pair_with_code(options).await.map_err(|e| {
            inner.pair_until.store(0, Ordering::SeqCst);
            match &e {
                PairError::PairCode(PairCodeError::Cancelled) => PairFailure::Cancelled,
                _ => e.rejection().map_or(PairFailure::NoAnswer, refusal),
            }
        })?;
        Ok(PairCode { code, expires_in: validity.saturating_sub(started.elapsed()).as_secs() })
    }

    async fn cancel_pairing(&self) {
        let inner = &self.0;
        let Some(client) = inner.client() else { return };
        client.cancel_pair_code().await;
        inner.pair_until.store(0, Ordering::SeqCst);
        inner.set_state(|s| s.pair_error = None);
        inner.renew_qr(inner.conn.load(Ordering::SeqCst)).await;
    }

    async fn logout(&self) -> Result<()> {
        let inner = &self.0;
        inner.stopped.store(true, Ordering::SeqCst);
        let stops = inner.stops.load(Ordering::SeqCst);
        inner.wake.notify_one();
        if let Some(c) = inner.client() {
            let _ = c.logout().await;
            let _ = c.shutdown().await;
        }
        // O banco da sessão fica aberto até o laço terminar.
        let until = Instant::now() + Duration::from_secs(10);
        while inner.running.load(Ordering::SeqCst) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        inner.logged_out.store(false, Ordering::SeqCst);
        inner.remove_session();
        if inner.stops.load(Ordering::SeqCst) != stops {
            return Ok(());
        }
        inner.retries.store(0, Ordering::SeqCst);
        inner.set_state(|s| {
            s.status = ConnectionStatus::Desconectado;
            s.me = None;
            s.qr = None;
            s.error = None;
        });
        self.start().await
    }

    fn wake(&self, reason: Option<&str>) {
        let inner = &self.0;
        if inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        inner.core.diag(reason.unwrap_or(WAKE_REASON));
        match inner.client() {
            Some(c) => {
                // Reconectar descarta o código sem aviso da biblioteca: a tela precisa tirá-lo.
                if inner.pair_until.swap(0, Ordering::SeqCst) > now_ms() && inner.state().status == ConnectionStatus::Qr {
                    inner.set_state(|s| s.pair_error = Some("A conexão foi reaberta e o código deixou de valer.".into()));
                }
                inner.spawn(async move { c.reconnect_immediately().await });
            }
            None => inner.wake.notify_one(),
        }
    }

    async fn send(&self, jid: &str, text: &str, opts: SendOptions) -> Result<Option<String>> {
        self.0.tracked("texto", jid, self.0.send_text(jid, text, &opts), Clone::clone).await
    }

    async fn send_media(&self, jid: &str, file: OutgoingFile, opts: SendOptions) -> Result<Option<String>> {
        let kind = kind_label(&file);
        let run = async { self.0.send_file(jid, file, opts.quoted.as_ref(), &opts, None).await.map(Some) };
        self.0.tracked(kind, jid, run, Clone::clone).await
    }

    async fn send_album(&self, jid: &str, files: Vec<OutgoingFile>, opts: SendOptions) -> Result<Vec<String>> {
        let ids = Mutex::new(Vec::new());
        self.0.tracked("álbum", jid, self.0.send_album(jid, files, &opts, &ids), |p: &String| Some(p.clone())).await?;
        Ok(ids.into_inner().unwrap_or_else(|e| e.into_inner()))
    }

    async fn send_poll(&self, jid: &str, question: &str, options: &[String], multiple: bool) -> Result<Option<String>> {
        let run = async { self.0.send_confirmed(jid, poll_message(question, options, multiple, secret()), None).await.map(Some) };
        self.0.tracked("enquete", jid, run, Clone::clone).await
    }

    async fn vote_poll(&self, jid: &str, poll_id: &str, options: &[String]) -> Result<Option<Message>> {
        self.0.vote(jid, poll_id, options).await
    }

    async fn send_location(&self, jid: &str, place: Place) -> Result<Option<String>> {
        let m = location_message(place.lat, place.lng, place.name.as_deref().filter(|n| !n.is_empty()), place.address.as_deref().filter(|a| !a.is_empty()));
        let run = async { self.0.send_confirmed(jid, m, None).await.map(Some) };
        self.0.tracked("local", jid, run, Clone::clone).await
    }

    async fn send_contacts(&self, jid: &str, contacts: &[ContactCard]) -> Result<Option<String>> {
        let cards: Vec<(String, String)> = contacts.iter().map(|c| (c.name.clone(), crate::contacts::build_vcard(&c.name, &c.phone))).collect();
        let run = async { self.0.send_confirmed(jid, contacts_message(&cards), None).await.map(Some) };
        self.0.tracked("contato", jid, run, Clone::clone).await
    }

    async fn edit_sent(&self, jid: &str, id: &str, text: &str) -> Result<()> {
        let inner = &self.0;
        let client = inner.ready()?;
        let Some(msg) = inner.store().get_message(jid, id)? else { bail!("Mensagem não encontrada.") };
        let key = inner.key_ref(jid, id)?;
        if let Some(e) = sent_change_error(msg.from_me, &msg.kind, msg.at, msg.deleted.then_some(1), Change::Edit, now_ms()) {
            bail!(e);
        }
        client.edit_message_raw(jid_of(&key.raw_jid)?, id, text_message(text, None, None), EditOptions::default()).await.map_err(err)?;
        if let Some(r) = inner.store().edit_message(jid, id, text, None)? {
            inner.core.emit(WaEvent::Update(Box::new(r)));
        }
        Ok(())
    }

    async fn react(&self, jid: &str, id: &str, emoji: &str) -> Result<()> {
        let inner = &self.0;
        let client = inner.ready()?;
        let key = inner.key_ref(jid, id)?;
        client.send_reaction_raw(jid_of(&key.raw_jid)?, key_of(&key), emoji).await.map_err(err)?;
        if let Some(m) = inner.store().set_reaction(jid, id, "me", emoji, None)? {
            inner.emit_update(jid, m)?;
        }
        Ok(())
    }

    async fn delete_for_everyone(&self, key: &MessageKeyRef) -> Result<()> {
        let client = self.0.ready()?;
        client.revoke_message_raw(jid_of(&key.raw_jid)?, key.id.clone(), RevokeType::Sender).await.map_err(err)?;
        Ok(())
    }

    async fn delete_for_me(&self, key: &MessageKeyRef) -> Result<()> {
        let client = self.0.ready()?;
        let chat = jid_of(&key.raw_jid)?;
        let sender = key.participant.as_deref().map(jid_of).transpose()?;
        let target = MessageRef::new(&chat, MessageId::new(&key.id).map_err(err)?, sender.as_ref(), key.from_me).map_err(err)?;
        client.chat_actions().delete_message_for_me(&target, false, Some(key.at / 1000)).await.map_err(err)?;
        Ok(())
    }

    async fn star(&self, jid: &str, id: &str, starred: bool) -> Result<bool> {
        let inner = &self.0;
        let key = inner.key_ref(jid, id)?;
        let synced = match inner.client() {
            Some(client) => {
                let chat = jid_of(&key.raw_jid)?;
                let sender = key.participant.as_deref().map(jid_of).transpose()?;
                match MessageRef::new(&chat, MessageId::new(&key.id).map_err(err)?, sender.as_ref(), key.from_me) {
                    Ok(target) => {
                        let actions = client.chat_actions();
                        let r = if starred { actions.star_message(&target).await } else { actions.unstar_message(&target).await };
                        r.is_ok()
                    }
                    Err(_) => false,
                }
            }
            None => false,
        };
        if let Some(m) = inner.store().set_starred(jid, id, starred)? {
            inner.emit_update(jid, m)?;
        }
        Ok(synced)
    }

    async fn pin_message(&self, jid: &str, id: &str, seconds: Option<i64>) -> Result<()> {
        let inner = &self.0;
        let client = inner.ready()?;
        let key = inner.key_ref(jid, id)?;
        let chat = jid_of(&key.raw_jid)?;
        match seconds {
            Some(secs) => client.pin_message_raw(chat, key_of(&key), pin_duration(secs)).await,
            None => client.unpin_message_raw(chat, key_of(&key)).await,
        }
        .map_err(err)?;
        let until = seconds.map(|secs| now_ms() + secs * 1000);
        inner.emit_chat(inner.store().set_pin(jid, id, until, None)?);
        Ok(())
    }

    async fn reupload_media(&self, jid: &str, id: &str, media: &MediaRef) -> Result<ReuploadedMedia> {
        let inner = &self.0;
        let client = inner.ready()?;
        let key = inner.key_ref(jid, id)?;
        let media_key: [u8; 32] = base64::engine::general_purpose::STANDARD
            .decode(&media.media_key)?
            .try_into()
            .map_err(|_| anyhow!("Chave da mídia inválida."))?;
        let chat = jid_of(&key.raw_jid)?;
        let sender = key.participant.as_deref().map(jid_of).transpose()?;
        let target = MessageRef::new(&chat, MessageId::new(&key.id).map_err(err)?, sender.as_ref(), key.from_me).map_err(err)?;
        let no_answer = "O celular não respondeu. Deixe-o online com o WhatsApp aberto e tente de novo.";
        let req = MediaReuploadRequest { target, media_key: &media_key };
        let result = match tokio::time::timeout(REUPLOAD_TIMEOUT, client.media_reupload().request(&req)).await {
            Err(_) => bail!(no_answer),
            Ok(Err(MediaReuploadError::Timeout { .. })) => bail!(no_answer),
            Ok(Err(MediaReuploadError::Rejected { code: Some(404), .. })) => {
                bail!("O celular não tem mais esta mídia.")
            }
            Ok(Err(e)) => return Err(err(e)),
            Ok(Ok(r)) => r,
        };
        let direct_path = match result {
            MediaRetryResult::Success { direct_path, .. } if !direct_path.is_empty() => direct_path,
            MediaRetryResult::NotFound => bail!("O celular não tem mais esta mídia."),
            _ => bail!("O celular não devolveu a mídia."),
        };
        let url = media_url(&direct_path);
        inner.store().update_media_path(jid, id, &direct_path, &url)?;
        Ok(ReuploadedMedia { direct_path, url })
    }

    async fn fetch_older(&self, jid: &str, count: Option<u32>) -> Result<bool> {
        let inner = &self.0;
        let client = inner.ready()?;
        let Some(oldest) = inner.store().oldest_message_key(jid)? else { return Ok(false) };
        let chat = jid_of(&oldest.raw_jid)?;
        client.fetch_message_history(&chat, &oldest.id, oldest.from_me, oldest.at, count.unwrap_or(50) as i32).await.map_err(err)?;
        Ok(true)
    }

    async fn mark_read(&self, keys: &[ReadKey]) -> Result<()> {
        let Some(client) = self.0.client() else { return Ok(()) };
        if keys.is_empty() {
            return Ok(());
        }
        let mut groups: Vec<((&str, Option<&str>), Vec<&str>)> = Vec::new();
        for k in keys {
            let g = (k.raw_jid.as_str(), k.participant.as_deref());
            match groups.iter_mut().find(|(x, _)| *x == g) {
                Some((_, ids)) => ids.push(k.id.as_str()),
                None => groups.push((g, vec![k.id.as_str()])),
            }
        }
        for ((raw, participant), ids) in groups {
            let chat = jid_of(raw)?;
            let sender = participant.map(jid_of).transpose()?;
            client.mark_as_read(&chat, sender.as_ref(), &ids).await.map_err(err)?;
        }
        Ok(())
    }

    async fn sync_unread(&self, jid: &str, unread: bool) -> Result<()> {
        let inner = &self.0;
        let Some(client) = inner.client() else { return Ok(()) };
        let Some((raw, range)) = inner.last_range(jid)? else { return Ok(()) };
        client.chat_actions().mark_chat_as_read(&raw, !unread, Some(range)).await.map_err(err)?;
        Ok(())
    }

    async fn set_archived(&self, jid: &str, archived: bool) -> Result<()> {
        lock(&self.0.pending_archive).insert(jid.to_owned(), archived);
        match self.0.client() {
            Some(c) => self.0.push_archives(&c).await,
            None => Ok(()),
        }
    }

    async fn set_muted(&self, jid: &str, until: Option<i64>) -> Result<()> {
        lock(&self.0.pending_mute).insert(jid.to_owned(), until);
        match self.0.client() {
            Some(c) => self.0.push_mutes(&c).await,
            None => Ok(()),
        }
    }

    async fn set_chat_pinned(&self, jid: &str, pinned: bool) -> Result<()> {
        lock(&self.0.pending_pin).insert(jid.to_owned(), pinned);
        match self.0.client() {
            Some(c) => self.0.push_pins(&c).await,
            None => Ok(()),
        }
    }

    async fn set_chat_labels(&self, jid: &str, add: &[String], remove: &[String]) -> Result<()> {
        {
            let mut all = lock(&self.0.pending_labels);
            let pending = all.entry(jid.to_owned()).or_default();
            for id in add {
                pending.insert(id.clone(), true);
            }
            for id in remove {
                pending.insert(id.clone(), false);
            }
        }
        match self.0.client() {
            Some(c) => self.0.push_labels(&c).await,
            None => Ok(()),
        }
    }

    async fn sync_delete_chat(&self, jid: &str) -> Result<()> {
        let inner = &self.0;
        let Some(client) = inner.client() else { return Ok(()) };
        let Some((raw, range)) = inner.last_range(jid)? else { return Ok(()) };
        client.chat_actions().delete_chat(&raw, false, Some(range)).await.map_err(err)?;
        Ok(())
    }

    async fn set_ephemeral(&self, jid: &str, seconds: i64) -> Result<()> {
        let inner = &self.0;
        let client = inner.ready()?;
        let target = jid_of(jid)?;
        let secs = seconds.max(0) as u32;
        if is_group(jid) {
            client.groups().set_ephemeral(target, secs).await.map_err(err)?;
        } else {
            client.set_chat_disappearing_timer(target, secs).await.map_err(err)?;
        }
        inner.emit_chat(inner.store().set_ephemeral(jid, (seconds > 0).then_some(seconds))?);
        Ok(())
    }

    async fn set_blocked(&self, jid: &str, blocked: bool) -> Result<()> {
        if is_group(jid) {
            bail!("Grupos não podem ser bloqueados.");
        }
        let inner = &self.0;
        let client = inner.ready()?;
        let target = jid_of(jid)?;
        let b = client.blocking();
        if blocked { b.block(&target).await } else { b.unblock(&target).await }.map_err(err)?;
        let canonical = inner.core.canonical(jid, None)?;
        let mut set = lock(&inner.blocked);
        if blocked {
            set.insert(canonical);
        } else {
            set.remove(&canonical);
        }
        Ok(())
    }

    async fn watch_presence(&self, jid: &str) -> Result<()> {
        if let (Some(c), Ok(j)) = (self.0.client(), jid_of(jid)) {
            let _ = c.presence().subscribe(j).await;
        }
        Ok(())
    }

    async fn typing(&self, jid: &str, state: TypingState) -> Result<()> {
        if let (Some(c), Ok(j)) = (self.0.client(), jid_of(jid)) {
            let cs = c.chatstate();
            let _ = match state {
                TypingState::Composing => cs.send_composing(&j).await,
                TypingState::Paused => cs.send_paused(&j).await,
            };
        }
        Ok(())
    }

    async fn check_number(&self, digits: &str) -> Result<Option<String>> {
        let client = self.0.ready()?;
        let found = client.contacts().is_on_whatsapp(&[jid_of(&format!("{digits}@s.whatsapp.net"))?]).await.map_err(err)?;
        Ok(found.into_iter().find(|r| r.is_registered).map(|r| normalized(&s(&r.jid))))
    }

    async fn sync_contact(&self, jid: &str, full_name: &str, first_name: &str) -> Result<()> {
        let client = self.0.ready()?;
        client.chat_actions().save_contact(&jid_of(jid)?, Some(full_name.to_owned()), Some(first_name.to_owned()), true).await.map_err(err)?;
        Ok(())
    }

    async fn remove_contact(&self, jid: &str) -> Result<()> {
        let client = self.0.ready()?;
        client.chat_actions().remove_contact(&jid_of(jid)?).await.map_err(err)?;
        Ok(())
    }

    fn conversation_of(&self, jid: &str) -> String {
        self.0.core.canonical(jid, None).unwrap_or_else(|_| normalized(jid))
    }

    async fn photo_url(&self, jid: &str, full: bool) -> Result<Option<String>> {
        let client = self.0.ready()?;
        let j = jid_of(jid)?;
        let target = if is_group(jid) { ProfilePictureTarget::Group(&j) } else { ProfilePictureTarget::Contact(&j) };
        let kind = if full { ProfilePictureType::Full } else { ProfilePictureType::Preview };
        Ok(match client.pictures().lookup(ProfilePictureRequest::new(target, kind)).await.map_err(err)? {
            ProfilePictureLookup::Found(p) => Some(p.url).filter(|u| !u.is_empty()),
            _ => None,
        })
    }

    async fn profile(&self, jid: &str) -> Result<Profile> {
        let inner = &self.0;
        if is_group(jid) {
            let meta = inner.group_meta(jid).await?;
            let participants = inner.participants_of(jid).await?;
            let me_admin = participants.iter().any(|p| p.me && p.admin);
            let group = GroupProfile {
                subject: meta.subject.clone().unwrap_or_default(),
                description: meta.description.as_deref().map(js_trim).filter(|d| !d.is_empty()).map(str::to_owned),
                created_at: meta.creation_time.map(|t| t as i64 * 1000),
                size: meta.participants.len() as u32,
                participants,
                me_admin,
                restrict: meta.is_locked,
                permissions: GroupPermissions {
                    edit_info: GroupWho::admins_if(meta.is_locked),
                    send_messages: GroupWho::admins_if(meta.is_announcement),
                    // Sem o campo o WhatsApp trata como "só admins".
                    add_members: GroupWho::admins_if(meta.member_add_mode != Some(MemberAddMode::AllMemberAdd)),
                    approval: meta.membership_approval,
                },
            };
            return Ok(Profile { about: None, about_at: None, blocked: false, group: Some(group) });
        }
        let client = inner.ready()?;
        let j = jid_of(jid)?;
        let about = match client.contacts().get_user_info(std::slice::from_ref(&j)).await {
            Ok(map) => map.get(&j).and_then(|u| u.status.as_deref()).map(js_trim).filter(|a| !a.is_empty()).map(str::to_owned),
            Err(_) => None,
        };
        let blocked = lock(&inner.blocked).contains(&inner.core.canonical(jid, None)?);
        Ok(Profile { about, about_at: None, blocked, group: None })
    }

    async fn participants(&self, jid: &str) -> Result<Vec<Participant>> {
        self.0.participants_of(jid).await
    }

    async fn create_group(&self, subject: &str, participants: &[String]) -> Result<String> {
        let inner = &self.0;
        let client = inner.ready()?;
        let mut opts = GroupCreateOptions::new(subject);
        opts.participants = participants.iter().map(|p| jid_of(p).map(GroupParticipantOptions::new)).collect::<Result<_>>()?;
        let created = client.groups().create_group(opts).await.map_err(err)?;
        let jid = s(&created.metadata.id);
        inner.store().ensure_chat(&jid, &ChatInit { status: Some("aberta".into()), ..Default::default() })?;
        let name = created.metadata.subject.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| subject.to_owned());
        inner.store().set_names(&jid, &NamesIn { saved: Some(name), push: None })?;
        Ok(jid)
    }

    async fn update_participants(&self, jid: &str, participants: &[String], action: ParticipantAction) -> Result<Vec<ParticipantResult>> {
        let inner = &self.0;
        let client = inner.ready()?;
        let list = participants.iter().map(|p| jid_of(p)).collect::<Result<Vec<_>>>()?;
        let target = jid_of(jid)?;
        let g = client.groups();
        let results = match action {
            ParticipantAction::Add => g.add_participants(target, &list).await,
            ParticipantAction::Remove => g.remove_participants(target, &list).await,
            ParticipantAction::Promote => g.promote_participants(target, &list).await,
            ParticipantAction::Demote => g.demote_participants(target, &list).await,
        }
        .map_err(err)?;
        inner.core.forget_group(jid);
        Ok(results.into_iter().map(|r| participant_result(s(&r.jid), r.status.as_deref(), r.error.as_deref())).collect())
    }

    async fn update_group_info(&self, jid: &str, info: GroupInfo) -> Result<()> {
        let inner = &self.0;
        let client = inner.ready()?;
        let target = jid_of(jid)?;
        if let Some(subject) = &info.subject {
            client.groups().set_subject(target.clone(), GroupSubject::new(subject).map_err(err)?).await.map_err(err)?;
            inner.core.set_group_name(jid, Some(subject))?;
        }
        if let Some(d) = &info.description {
            let description = if d.is_empty() { None } else { Some(GroupDescription::new(d).map_err(err)?) };
            client.groups().set_description(target, description, PreviousDescription::Resolve).await.map_err(err)?;
        }
        inner.core.forget_group(jid);
        Ok(())
    }

    async fn set_group_photo(&self, jid: &str, jpeg: Option<Vec<u8>>) -> Result<()> {
        if !is_group(jid) {
            bail!("Só grupos têm foto editável aqui.");
        }
        let inner = &self.0;
        let client = inner.ready()?;
        client.execute(SetProfilePictureSpec::for_group(&jid_of(jid)?, jpeg.unwrap_or_default())).await.map_err(err)?;
        inner.store().forget_photo(jid)?;
        inner.core.forget_group(jid);
        Ok(())
    }

    async fn leave_group(&self, jid: &str) -> Result<()> {
        if !is_group(jid) {
            bail!("Só dá para sair de grupos.");
        }
        let client = self.0.ready()?;
        client.groups().leave(jid_of(jid)?).await.map_err(err)?;
        self.0.core.forget_group(jid);
        Ok(())
    }

    async fn accept_invite(&self, jid: &str, id: &str) -> Result<String> {
        let inner = &self.0;
        let extra = inner.store().message_extra(jid, id)?;
        let extra = extra.filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("invite"));
        let Some(extra) = extra else { bail!("Esta mensagem não é um convite de grupo.") };
        let expiration = extra.get("expiration").and_then(|v| v.as_i64()).filter(|e| *e > 0);
        if expiration.is_some_and(|e| e < now_ms()) {
            bail!("O convite venceu. Peça um novo a quem enviou.");
        }
        let group = extra.get("groupJid").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
        let code = extra.get("code").and_then(|v| v.as_str()).unwrap_or_default();
        let name = extra.get("groupName").and_then(|v| v.as_str()).filter(|n| !n.is_empty()).map(str::to_owned);
        let key = inner.key_ref(jid, id)?;
        let client = inner.ready()?;
        let admin = jid_of(key.participant.as_deref().unwrap_or(&key.raw_jid))?;
        let exp = expiration.unwrap_or_else(|| now_ms() + 86_400_000) / 1000;
        match client.groups().join_with_invite_v4(jid_of(&group)?, code, exp, admin).await.map_err(err)? {
            JoinGroupResult::Joined(_) | JoinGroupResult::PendingApproval(_) => {}
        }
        inner.store().ensure_chat(&group, &ChatInit { status: Some("aberta".into()), ..Default::default() })?;
        if let Some(n) = name {
            inner.store().set_names(&group, &NamesIn { saved: Some(n), push: None })?;
        }
        Ok(group)
    }

    async fn invite_link(&self, jid: &str, reset: bool) -> Result<String> {
        let client = self.0.ready()?;
        client.groups().get_invite_link(jid_of(jid)?, reset).await.map_err(group_err)
    }

    async fn set_group_setting(&self, jid: &str, setting: GroupSetting) -> Result<()> {
        let client = self.0.ready()?;
        let target = jid_of(jid)?;
        let g = client.groups();
        match setting {
            GroupSetting::EditInfo(who) => g.set_locked(target, who == GroupWho::Admins).await,
            GroupSetting::SendMessages(who) => g.set_announce(target, who == GroupWho::Admins).await,
            GroupSetting::AddMembers(who) => {
                let mode = if who == GroupWho::Admins { MemberAddMode::AdminAdd } else { MemberAddMode::AllMemberAdd };
                g.set_member_add_mode(target, mode).await
            }
            GroupSetting::Approval(on) => {
                let mode = if on { MembershipApprovalMode::On } else { MembershipApprovalMode::Off };
                g.set_membership_approval(target, mode).await
            }
        }
        .map_err(group_err)?;
        self.0.core.forget_group(jid);
        Ok(())
    }

    async fn business_labels(&self) -> Result<LabelsFound> {
        let inner = &self.0;
        let client = inner.ready()?;
        inner.resync(&client, [WAPatchName::Regular], AppStateResyncMode::Snapshot).await?;
        inner.drain_events().await;
        let found = inner.store().list_wa_labels()?.iter().filter(|l| !l.deleted).count() as u32;
        Ok(LabelsFound { found })
    }

    async fn business_quick_replies(&self) -> Result<Vec<QuickReply>> {
        let inner = &self.0;
        let client = inner.ready()?;
        *lock(&inner.quick) = Some((Vec::new(), HashMap::new()));
        let names = [WAPatchName::Regular, WAPatchName::RegularLow, WAPatchName::RegularHigh];
        let result = inner.resync(&client, names, AppStateResyncMode::Snapshot).await;
        if result.is_ok() {
            inner.drain_events().await;
        }
        let found = lock(&inner.quick).take();
        result?;
        Ok(found.map(|(list, _)| quick_replies(&list)).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repete_so_recusa_400_em_grupo() {
        let e400 = "received a server error response: code=400, text=bad-request, class=None, backoff=None";
        assert!(retryable_group_refusal("120363343540985051@g.us", e400));
        assert!(!retryable_group_refusal("5512996282101@s.whatsapp.net", e400));
        let e429 = "received a server error response: code=429, text=rate-overlimit, class=None, backoff=Some(5)";
        assert!(!retryable_group_refusal("120363343540985051@g.us", e429));
        assert!(!retryable_group_refusal("120363343540985051@g.us", "Timed Out"));
    }

    fn p(name: &str, admin: bool, me: bool) -> Participant {
        Participant { jid: format!("{name}@lid"), name: name.into(), phone: None, admin, me }
    }

    #[test]
    fn espera_cresce_ate_30s() {
        let waits: Vec<u64> = (1..=8).map(retry_wait_ms).collect();
        assert_eq!(waits, vec![1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]);
        assert_eq!(retry_wait_ms(0), 1000);
    }

    #[test]
    fn espera_da_suspensao() {
        // Com prazo: espera o prazo, sem tentar a cada 30 s.
        assert_eq!(ban_wait_ms(1, Some(7200 * 24)), 3_600_000);
        assert_eq!(ban_wait_ms(5, Some(1800)), 1_800_000);
        // Prazo curto nunca fica abaixo da espera comum.
        assert_eq!(ban_wait_ms(6, Some(5)), 30_000);
        // Sem prazo (ou zero): backoff de 15 s até 10 min.
        let waits: Vec<u64> = (1..=9).map(|n| ban_wait_ms(n, None)).collect();
        assert_eq!(waits, vec![15_000, 30_000, 60_000, 120_000, 240_000, 480_000, 600_000, 600_000, 600_000]);
        assert_eq!(ban_wait_ms(1, Some(0)), 15_000);
    }

    #[test]
    fn participantes_em_ordem() {
        let mut list = vec![p("carla", false, false), p("Bruno", true, false), p("ana", false, false), p("Eu", false, true)];
        sort_participants(&mut list);
        let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["Eu", "Bruno", "ana", "carla"]);
    }

    #[test]
    fn respostas_rapidas_filtradas() {
        let q = |s: &str, t: &str, d: bool| QuickReplySync { shortcut: s.into(), text: t.into(), deleted: d };
        let list = [q(" /oi ", "Olá!", false), q("x", "apagada", true), q("  ", "sem atalho", false), q("vazio", " ", false), q("tchau", " até ", false)];
        let out = quick_replies(&list);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].shortcut.as_str(), out[0].text.as_str()), ("oi", "Olá!"));
        assert_eq!((out[1].shortcut.as_str(), out[1].text.as_str()), ("tchau", " até "));
    }

    #[test]
    fn resultado_de_participante() {
        let ok = participant_result("1@s.whatsapp.net".into(), Some("200"), None);
        assert!(ok.ok && ok.reason.is_none());
        let unknown = participant_result("2@s.whatsapp.net".into(), Some("999"), None);
        assert_eq!(unknown.reason.as_deref(), Some("recusado pelo WhatsApp (999)"));
        let known = participant_result("3@s.whatsapp.net".into(), Some("403"), None);
        assert!(!known.ok && known.reason.is_some());
        let only_error = participant_result("4@s.whatsapp.net".into(), None, Some("408"));
        assert!(!only_error.ok);
    }

    #[test]
    fn url_da_midia_e_chave_que_falta() {
        assert_eq!(media_url("/v/t62/abc?x=1"), "https://mmg.whatsapp.net/v/t62/abc?x=1");
        assert_eq!(resync_error(true), None);
        assert_eq!(resync_error(false), Some(MISSING_KEY));
    }

    #[test]
    fn fim_do_silencio_como_o_baileys() {
        assert_eq!(mute_end_of(false, Some(123)), 0);
        assert_eq!(mute_end_of(true, Some(-1)), -1);
        assert_eq!(mute_end_of(true, None), -1);
        assert_eq!(mute_end_of(true, Some(1_700_000_000_000)), 1_700_000_000_000);
        assert_eq!(muted_until_of(mute_end_of(false, None)), None);
    }

    #[test]
    fn eco_do_envio() {
        let m = wa::Message::default();
        let w = sent_msg("5511@s.whatsapp.net", "ID1", &m, 10);
        assert_eq!((w.from_me, w.status, w.timestamp, w.participant), (true, Some(PENDING), 10, None));
    }
}
