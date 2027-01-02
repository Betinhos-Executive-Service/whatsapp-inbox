//! App desktop do WhatsApp Inbox em Tauri 2 (substitui o Electron de `desktop/`). O servidor roda
//! no mesmo processo (`inbox-server` como biblioteca), uma instância por conta; a janela mostra o
//! trilho de contas e a página da conta ativa. Sem janela de console no Windows.
#![windows_subsystem = "windows"]

mod accounts;
mod clipboard;
mod files;
mod float;
mod float_rule;
mod opening;
mod platform;
mod policy;
mod splash;
mod texts;
mod toast;
mod updates;
mod walink;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use accounts::{Account, MAX_ACCOUNTS, Registry};
use inbox_core::trava::{self, FalhaDeTrava, TravaDePasta};
use inbox_server::chat_lock::{self, ChatLock};
use inbox_server::evento::Evento;
use inbox_server::lock::{self, AppLock};
use inbox_server::{Config, Running, app::Shared};
use serde_json::{Value, json};
use tauri::image::Image;
use tauri::menu::{ContextMenu, Menu, MenuBuilder, MenuItemBuilder, CheckMenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::window::{Color, WindowBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};
use texts::UnreadCounter;
use toast::Action;
use walink::WaLink;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const PRODUCT: &str = "WhatsApp Inbox";
const RAIL_WIDTH: f64 = 72.0;
const BRIDGE: &str = include_str!("bridge.js");
const ICON: &[u8] = include_bytes!("../icons/icon.png");
const VERSION: &str = env!("INBOX_VERSION");
/// Limite de arquivos numa cópia só.
const MAX_COPY_FILES: usize = 100;

pub fn now_ms() -> u64 {
    inbox_core::js::now_ms() as u64
}

struct Inst {
    account: Account,
    running: Option<Running>,
    state: Option<Shared>,
    origin: Option<String>,
    status: Option<String>,
    me: Option<String>,
    syncing: bool,
    error: Option<String>,
    unread: u32,
}

struct Ctx {
    user_data: PathBuf,
    dist: PathBuf,
    hidden: bool,
    wa_disabled: bool,
    /// Trava da pasta de dados, solta quando o processo termina.
    _pasta: Option<TravaDePasta>,
    registry: Mutex<Registry>,
    /// Bloqueio por senha: um só para a janela inteira, com o arquivo na pasta do app (fora das contas).
    lock: Arc<AppLock>,
    /// Código das conversas trancadas, ao lado do arquivo do bloqueio.
    chat_lock: Arc<ChatLock>,
    /// Uma gravação do `mcp.json` por vez: as contas sobem em paralelo.
    mcp_write: Mutex<()>,
    /// Uma prévia de câmera por vez no app inteiro, não uma por conta.
    camera: Arc<inbox_server::camera::Preview>,
    insts: Mutex<HashMap<String, Inst>>,
    counter: Mutex<UnreadCounter>,
    /// Linux: id do toast vivo de cada conversa (chave conta:jid), para a mensagem seguinte substituí-lo.
    toasts: Mutex<HashMap<String, u32>>,
    /// Toast de chamada recebida por id da chamada (Linux: id para fechar quando ela sai de `ringing`).
    call_toasts: Mutex<HashMap<String, u32>>,
    /// Link esperando a página da conta buscar: ela pode estar carregando, e com o app aberto pelo
    /// próprio link o WhatsApp ainda não conectou (sem conexão não dá para achar o número).
    pending_link: Mutex<Option<(String, WaLink)>>,
    /// Link que chegou (outra instância) antes de as contas subirem: abre quando elas sobem.
    /// O mesmo lock guarda a decisão "guardar ou abrir", para o link não cair entre os dois.
    early_link: Mutex<Option<WaLink>>,
    /// Contas já subiram (fim da partida): links abrem direto. Só muda com `early_link` travado.
    links_ready: AtomicBool,
    quitting: AtomicBool,
    tray_hint: AtomicBool,
    badge_draw: AtomicU64,
    updates: OnceLock<Arc<updates::Updates>>,
    float: float::FloatWindow,
}

fn ctx(app: &AppHandle) -> Arc<Ctx> {
    app.state::<Arc<Ctx>>().inner().clone()
}

fn label(id: &str) -> String {
    format!("acct-{id}")
}

// ---- envio de eventos para as páginas

fn emit(app: &AppHandle, id: &str, channel: &str, payload: &Value) {
    if let Some(wv) = app.get_webview(&label(id)) {
        let _ = wv.eval(format!("window.__desktopEmit&&window.__desktopEmit({},{})", json!(channel), payload));
    }
}

fn emit_all(app: &AppHandle, channel: &str, payload: &Value) {
    let ids: Vec<String> = ctx(app).insts.lock().unwrap().keys().cloned().collect();
    for id in ids {
        emit(app, &id, channel, payload);
    }
}

// ---- janela, trilho e troca de conta

fn multiple(c: &Ctx) -> bool {
    c.registry.lock().unwrap().accounts.len() > 1
}

fn active_id(c: &Ctx) -> String {
    c.registry.lock().unwrap().active.clone()
}

/// Conta na tela: a ativa. Bloqueado e com a ativa em falha ao iniciar, a primeira sem falha: só a página dela
/// mostra a tela de bloqueio, e sem o trilho não haveria como sair da página de erro.
fn shown_id(c: &Ctx) -> String {
    let reg = c.registry.lock().unwrap().clone();
    if !c.lock.locked() {
        return reg.active;
    }
    let insts = c.insts.lock().unwrap();
    let failed = |id: &str| insts.get(id).is_some_and(|i| i.error.is_some());
    if !failed(&reg.active) {
        return reg.active;
    }
    reg.accounts.iter().find(|a| !failed(&a.id)).map_or(reg.active, |a| a.id.clone())
}

fn show_window(app: &AppHandle) {
    let Some(w) = app.get_window("main") else { return };
    // Voltar ao app conta como "entrar": o aviso de versão nova aparece de novo.
    if !w.is_visible().unwrap_or(true) {
        if let Some(u) = ctx(app).updates.get().cloned() {
            std::thread::spawn(move || {
                u.check(false);
            });
        }
        emit_all(app, "update:remind", &Value::Null);
    }
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
    layout(app);
}

/// Janela minimizada ou na bandeja já estava assim no último `layout`.
static IN_BACKGROUND: AtomicBool = AtomicBool::new(false);

/// Nível de memória do WebView2 (Low ao ir para segundo plano, Normal ao voltar).
#[cfg(windows)]
fn set_memory_low(v: &tauri::Webview, low: bool) {
    let _ = v.with_webview(move |pv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, ICoreWebView2_19};
        use windows::core::Interface;
        // Runtime anterior à 114 não tem a interface: fica como está.
        if let Ok(core) = pv.controller().CoreWebView2() {
            if let Ok(core) = core.cast::<ICoreWebView2_19>() {
                let _ = core.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL(if low { 1 } else { 0 }));
            }
        }
    });
}

#[cfg(not(windows))]
fn set_memory_low(_: &tauri::Webview, _: bool) {}

/// Trilho só com duas ou mais contas: com uma, a janela é igual à de antes.
/// Janela minimizada ou na bandeja: todas as páginas ficam invisíveis para o WebView2 e com memória
/// baixa. O Tauri só esconde a janela e o WebView2 seguia como se estivesse na tela (v0.0.200 minimizada:
/// gpu-process com 176 MB e as páginas sem liberar nada).
fn layout(app: &AppHandle) {
    let Some(w) = app.get_window("main") else { return };
    let c = ctx(app);
    let background = !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false);
    let was_background = IN_BACKGROUND.swap(background, Ordering::SeqCst);
    if background != was_background {
        float::sync_soon(app, float::SETTLE);
    }
    let views: Vec<tauri::Webview> = {
        let ids: Vec<String> = c.insts.lock().unwrap().keys().cloned().collect();
        ids.iter().filter_map(|id| app.get_webview(&label(id))).chain(app.get_webview("rail")).collect()
    };
    if background {
        for v in &views {
            let _ = v.hide();
            if !was_background {
                set_memory_low(v, true);
            }
        }
        return;
    }
    if was_background {
        for v in &views {
            set_memory_low(v, false);
        }
    }
    let (Ok(size), Ok(scale)) = (w.inner_size(), w.scale_factor()) else { return };
    let (width, height) = (size.width as f64 / scale, size.height as f64 / scale);
    // Bloqueado: só a tela de bloqueio na janela, sem os nomes das contas ao lado.
    let rail = if multiple(&c) && !c.lock.locked() { RAIL_WIDTH } else { 0.0 };
    if let Some(r) = app.get_webview("rail") {
        if rail > 0.0 {
            let _ = r.set_position(LogicalPosition::new(0.0, 0.0));
            let _ = r.set_size(LogicalSize::new(rail, height));
            let _ = r.show();
        } else {
            let _ = r.hide();
        }
    }
    let active = shown_id(&c);
    let ids: Vec<String> = c.insts.lock().unwrap().keys().cloned().collect();
    for id in ids {
        let Some(v) = app.get_webview(&label(&id)) else { continue };
        let _ = v.set_position(LogicalPosition::new(rail, 0.0));
        let _ = v.set_size(LogicalSize::new((width - rail).max(0.0), height));
        if id == active {
            let _ = v.show();
            // Voltando da bandeja ou de minimizada: a página tinha sido escondida e perdeu o foco do teclado.
            if was_background {
                let _ = v.set_focus();
            }
        } else {
            let _ = v.hide();
        }
    }
    // Enquanto o app abre, o aviso "Abrindo…" fica por cima das páginas que acabaram de mudar de lugar.
    opening::fit(app);
}

fn status_of(i: &Inst) -> (&'static str, String) {
    if i.error.is_some() {
        return ("error", "Falha ao iniciar".into());
    }
    match i.status.as_deref() {
        Some("conectado") => ("ok", i.me.as_ref().map_or("Conectado".into(), |m| format!("Conectado · +{}", m.split('@').next().unwrap_or("")))),
        Some("qr") => ("qr", "Aguardando leitura do QR".into()),
        Some("desconectado") => ("error", "Desconectado".into()),
        Some("reconectando") => ("wait", "Reconectando".into()),
        _ => ("wait", "Iniciando".into()),
    }
}

fn push_rail(app: &AppHandle) {
    let c = ctx(app);
    let reg = c.registry.lock().unwrap().clone();
    let list: Vec<Value> = {
        let insts = c.insts.lock().unwrap();
        reg.accounts
            .iter()
            .filter_map(|a| insts.get(&a.id).map(|i| (a, i)))
            .map(|(a, i)| {
                let (status, text) = status_of(i);
                json!({"id": a.id, "name": a.name, "active": a.id == reg.active, "unread": i.unread, "status": status, "statusText": text})
            })
            .collect()
    };
    if let Some(r) = app.get_webview("rail") {
        let _ = r.eval(format!("window.__railState&&window.__railState({})", Value::Array(list)));
    }
    build_tray_menu(app);
}

fn account_info(c: &Ctx, id: &str) -> Value {
    let reg = c.registry.lock().unwrap();
    let Some(a) = reg.accounts.iter().find(|a| a.id == id) else { return Value::Null };
    json!({"id": a.id, "name": a.name, "count": reg.accounts.len(), "max": MAX_ACCOUNTS, "removable": accounts::is_removable_dir(&c.user_data, a)})
}

/// Contas mudaram (nome, quantidade): avisa a página de cada uma.
fn push_accounts(app: &AppHandle) {
    let c = ctx(app);
    let ids: Vec<String> = c.insts.lock().unwrap().keys().cloned().collect();
    for id in ids {
        emit(app, &id, "app:account", &account_info(&c, &id));
    }
}

fn persist(c: &Ctx, next: Registry) {
    let _ = accounts::save(&c.user_data, &next);
    *c.registry.lock().unwrap() = next;
    write_mcp(c);
}

/// Diz ao servidor MCP do Claude Code onde está cada conta nesta execução. Refeito quando uma conta sobe
/// e quando o registro muda (nome, conta ativa, conta nova ou removida).
fn write_mcp(c: &Ctx) {
    let _guard = c.mcp_write.lock().unwrap();
    let reg = c.registry.lock().unwrap().clone();
    let insts = c.insts.lock().unwrap();
    let accounts = reg
        .accounts
        .iter()
        .map(|a| {
            let (port, token) = insts.get(&a.id).and_then(|i| i.running.as_ref()).map(|r| (r.port, r.token.clone())).unwrap_or_default();
            inbox_server::mcp::McpAccount { id: a.id.clone(), name: a.name.clone(), active: a.id == reg.active, port, token }
        })
        .collect();
    drop(insts);
    let file = c.user_data.join("mcp.json");
    match inbox_server::mcp::McpInfo::for_accounts(accounts).filter(|_| !c.quitting.load(Ordering::SeqCst)) {
        None => inbox_server::mcp::remove_file(&file),
        Some(info) => {
            if let Err(e) = inbox_server::mcp::write_file(&file, &info) {
                eprintln!("[mcp] não consegui gravar o mcp.json: {e}");
            }
        }
    }
}

fn activate(app: &AppHandle, id: &str) {
    if !select(app, id) {
        return;
    }
    if let Some(v) = app.get_webview(&label(id)) {
        let _ = v.set_focus();
    }
}

/// Troca a conta mostrada sem mexer no foco do teclado. Devolve se a conta existe.
fn select(app: &AppHandle, id: &str) -> bool {
    let c = ctx(app);
    if !c.insts.lock().unwrap().contains_key(id) {
        return false;
    }
    let cur = c.registry.lock().unwrap().clone();
    if cur.active != id {
        persist(&c, accounts::set_active(&cur, id));
        // Trocou de conta enquanto o app abria: a página dela pode já ter carregado e não avisaria de novo.
        opening::uncover(app);
    }
    layout(app);
    push_rail(app);
    true
}

fn open_external(app: &AppHandle, url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") {
        let _ = app.opener().open_url(url, None::<&str>);
    }
}

/// Cada área só mostra o app local da sua conta; qualquer outro endereço abre no navegador padrão.
fn nav_allowed(url: &url::Url, port: Option<u16>) -> bool {
    let local = port.is_some() && url.host_str() == Some("127.0.0.1") && url.port() == port;
    let own = matches!(url.host_str(), Some("tauri.localhost") | Some("localhost")) || url.scheme() == "tauri";
    // `about:` sempre: a página em branco adiantada pode começar a carregar com o servidor já de pé.
    local || url.scheme() == "about" || (own && port.is_none())
}

/// Só para o teste do CI: com INBOX_DEVTOOLS_PORT, abre o DevTools do WebView2 nessa porta.
/// O wry passa os próprios argumentos ao navegador, e a variável WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
/// é ignorada; por isso os padrões do wry são repetidos aqui. Todas as páginas da janela precisam dos mesmos.
fn with_devtools_port<R: tauri::Runtime>(b: WebviewBuilder<R>) -> WebviewBuilder<R> {
    match devtools_args() {
        Some(args) => b.additional_browser_args(&args),
        None => b,
    }
}

fn devtools_args() -> Option<String> {
    let port = std::env::var("INBOX_DEVTOOLS_PORT").ok().and_then(|p| p.parse::<u16>().ok())?;
    // Microfone falso: o teste de permissão de mídia precisa de um aparelho para o pedido chegar ao app.
    Some(format!("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --use-fake-device-for-media-stream --remote-debugging-port={port}"))
}

/// Porta do servidor da conta; `None` antes de ele subir ou se falhou.
fn inst_port(app: &AppHandle, id: &str) -> Option<u16> {
    let c = ctx(app);
    let insts = c.insts.lock().unwrap();
    insts.get(id)?.running.as_ref().map(|r| r.port)
}

/// Tira o "Abrindo…" se a página que carregou (ou falhou) é a da conta na tela: a de outra pode ficar pronta antes.
fn uncover_for(app: &AppHandle, id: &str) {
    if active_id(&ctx(app)) == id {
        opening::uncover(app);
    }
}

/// Mostra o endereço na página da conta: reaproveita a que `start_instance` adiantou ou cria agora.
fn open_page(app: &AppHandle, id: &str, url: url::Url) {
    match app.get_webview(&label(id)) {
        Some(v) => {
            if let Err(e) = v.navigate(url) {
                eprintln!("Falha ao abrir a página da conta: {e}");
                uncover_for(app, id);
            }
        }
        None => create_view(app, id, WebviewUrl::External(url)),
    }
    ensure_rail(app);
}

/// Canto onde as páginas nascem, até o `layout` pôr no lugar. No Windows fica fora da área visível: senão
/// apareceria um quadrado por cima do "Abrindo…".
fn birth_corner() -> LogicalPosition<f64> {
    let corner = if cfg!(windows) { -100.0 } else { 0.0 };
    LogicalPosition::new(corner, corner)
}

/// O trilho de contas é um WebView2 inteiro: só existe a partir da segunda conta, e depois da página dela.
/// Criado sem foco: senão o WebView2 dele, escondido logo depois, fica com o foco do teclado do Windows.
fn ensure_rail(app: &AppHandle) {
    let Some(window) = app.get_window("main") else { return };
    if !multiple(&ctx(app)) || app.get_webview("rail").is_some() {
        return;
    }
    let rail = with_devtools_port(WebviewBuilder::new("rail", WebviewUrl::App("rail.html".into()))).focused(false).background_color(Color(0x0b, 0x12, 0x20, 255));
    if let Err(e) = window.add_child(rail, birth_corner(), LogicalSize::new(RAIL_WIDTH, 820.0)) {
        eprintln!("Falha ao criar o trilho de contas: {e}");
    }
    layout(app);
}

fn create_view(app: &AppHandle, id: &str, url: WebviewUrl) {
    let Some(window) = app.get_window("main") else { return };
    let (a1, a2, a3, a4, a5) = (app.clone(), app.clone(), app.clone(), app.clone(), app.clone());
    // A porta é lida na hora: a página adiantada nasce antes de o servidor ter uma.
    let (id1, id4, id5) = (id.to_string(), id.to_string(), id.to_string());
    let builder = with_devtools_port(WebviewBuilder::new(label(id), url))
        .initialization_script(BRIDGE)
        // Só a conta ativa nasce com o foco: o Tauri devolve o foco à última página que o teve, e uma conta
        // escondida ficaria com o teclado de quem saiu do app durante a abertura e voltou.
        .focused(active_id(&ctx(app)) == id)
        .background_color(Color(240, 240, 240, 255))
        // Sem isto o Tauri pega o arquivo solto na janela (DragDropEvent, que o app não usa) e a página
        // não recebe o `drop`: arrastar arquivo para a conversa não anexava nada no Windows.
        .disable_drag_drop_handler()
        .on_navigation(move |u| {
            let ok = nav_allowed(u, inst_port(&a1, &id1));
            if !ok {
                open_external(&a1, u.as_str());
            }
            ok
        })
        .on_new_window(move |u, _| {
            open_external(&a2, u.as_str());
            NewWindowResponse::Deny
        })
        // Gravar áudio: sem isto o WebView2 pergunta a cada vez; site externo nunca recebe a permissão.
        .on_permission_request(move |wv, kind| policy::media_permission(kind, wv.url().ok().as_ref(), inst_port(&a4, &id4)))
        .on_page_load(move |_, page| {
            // A página em branco adiantada não conta: o aviso "Abrindo…" só sai com a tela de verdade.
            if matches!(page.event(), PageLoadEvent::Finished) && page.url().scheme() != "about" {
                opening::step("pagina");
                uncover_for(&a5, &id5);
                opening::write_log(&ctx(&a5).user_data.join("logs"), VERSION);
            }
        })
        .on_download(move |_, event| match event {
            DownloadEvent::Requested { url, destination } => save_as(&a3, &url, destination),
            _ => true,
        });
    let webview = window.add_child(builder, birth_corner(), LogicalSize::new(100.0, 100.0));
    if let Err(e) = &webview {
        eprintln!("Falha ao criar a página da conta: {e}");
        uncover_for(app, id);
    }
    // WebKitGTK: sem enable-media-stream (desligado por padrão) a página nem tem navigator.mediaDevices.
    // Daqui na thread da janela o ajuste roda na hora, antes de a página carregar.
    #[cfg(target_os = "linux")]
    if let Ok(wv) = &webview {
        let _ = wv.with_webview(|pv| {
            use webkit2gtk::{SettingsExt, WebViewExt};
            if let Some(settings) = pv.inner().settings() {
                settings.set_enable_media_stream(true);
            }
        });
    }
    layout(app);
}

/// Portas dos servidores locais das contas que estão no ar.
fn local_ports(app: &AppHandle) -> Vec<u16> {
    let ctx = ctx(app);
    let insts = ctx.insts.lock().unwrap();
    insts.values().filter_map(|i| i.origin.as_deref()).filter_map(|o| url::Url::parse(o).ok()?.port()).collect()
}

/// Download da página da conta (mídia, foto, backup): o WebView gravaria direto em Downloads. Aqui ele é
/// cancelado e o "Salvar como" pergunta onde gravar; cancelar o diálogo cancela o download. O diálogo
/// é o assíncrono, que não trava a janela (este tratador roda nela), e o arquivo vem de novo do servidor
/// local na thread do diálogo. Outros endereços (blob:, data:) seguem o padrão do WebView.
/// A origem é conferida contra as portas de TODAS as contas ativas, não a da página que registrou o
/// tratador: no WebKitGTK todas as páginas dividem um WebContext e o primeiro tratador registrado (o da
/// primeira conta) é quem decide por todas, então a porta capturada serviria só para a conta 1.
fn save_as(app: &AppHandle, url: &url::Url, dest: &Path) -> bool {
    if !policy::local_origin(url, &local_ports(app)) {
        return true;
    }
    let name = files::safe_file_name(&dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut d = app.dialog().file().set_title("Salvar como").set_file_name(&name);
    // Tipo no diálogo: sem filtro ele mostra "All Files" e, com as extensões ocultas no Windows, o
    // arquivo era gravado sem ".pdf" e não abria.
    let ext = files::extension(&name).map(String::from);
    if let Some(ext) = ext.as_ref().map(|e| e.to_lowercase()) {
        d = d.add_filter(format!("Arquivo {} (*.{ext})", ext.to_uppercase()), &[ext.as_str()]);
    }
    // Com a janela como pai o diálogo não abre atrás dela nem solto (vários, se baixar de novo).
    if let Some(w) = app.get_window("main") {
        d = d.set_parent(&w);
    }
    if let Some(dir) = dest.parent().filter(|p| p.is_dir()).map(Path::to_path_buf).or_else(|| app.path().download_dir().ok()) {
        d = d.set_directory(dir);
    }
    let (a, url) = (app.clone(), url.to_string());
    d.save_file(move |picked| {
        let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return };
        let path = files::with_extension(path, ext.as_deref());
        if let Err(e) = download_to(&url, &path) {
            a.dialog().message(format!("Não foi possível salvar o arquivo.\n\n{e}")).title(PRODUCT).kind(MessageDialogKind::Error).show(|_| {});
        }
    });
    false
}

/// Baixa para `<destino>.part` e só no fim troca pelo destino: falha em qualquer ponto (HTTP ≠ 200,
/// conexão recusada, disco cheio) apaga só o `.part` e nunca o arquivo que a pessoa escolheu sobrescrever.
fn download_to(url: &str, path: &Path) -> anyhow::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let result = (|| -> anyhow::Result<()> {
        let mut res = platform::http(Duration::from_secs(600)).get(url).call()?;
        if res.status().as_u16() != 200 {
            anyhow::bail!("HTTP {}", res.status().as_u16());
        }
        let mut file = std::fs::File::create(&part)?;
        std::io::copy(&mut res.body_mut().as_reader(), &mut file)?;
        file.sync_all()?;
        std::fs::rename(&part, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

async fn start_instance(app: AppHandle, account: Account) {
    let c = ctx(&app);
    let id = account.id.clone();
    let unread_id = id.clone();
    c.insts.lock().unwrap().insert(
        id.clone(),
        Inst { account: account.clone(), running: None, state: None, origin: None, status: None, me: None, syncing: false, error: None, unread: 0 },
    );
    // O WebView2 leva de 1 a 3 s para nascer: a página da conta ativa começa em branco já, enquanto o
    // servidor sobe, e depois só navega. Fora do Windows a página nasce direto no endereço.
    if cfg!(windows) && c.registry.lock().unwrap().active == id {
        let (a, id) = (app.clone(), id.clone());
        let _ = app.run_on_main_thread(move || create_view(&a, &id, WebviewUrl::External("about:blank".parse().unwrap())));
    }
    let mcp_file = c.user_data.join("mcp.json");
    // Mesma porta da última abertura: o localStorage da página (rascunhos, tema, larguras) é por origem
    // e a origem inclui a porta. Nunca a porta guardada de outra conta: os rascunhos são por contato e
    // apareceriam na conta errada.
    let data_dir = PathBuf::from(&account.data_dir);
    let others: Vec<u16> = accounts::load(&c.user_data)
        .map(|r| r.accounts.iter().filter(|a| a.id != id).map(|a| accounts::saved_port(Path::new(&a.data_dir))).collect())
        .unwrap_or_default();
    let saved = accounts::saved_port(&data_dir);
    let mut cfg = Config {
        port: if saved != 0 { saved } else { accounts::free_port(&others) },
        data_dir: data_dir.clone(),
        dist_dir: c.dist.clone(),
        wa_disabled: c.wa_disabled,
        mcp_entry: inbox_server::mcp::McpEntry::for_current_exe(&mcp_file),
        mcp_file,
        // Microfone e alto-falante do aparelho para as chamadas de voz.
        audio: Some(std::sync::Arc::new(inbox_audio::DeviceAudio::new())),
        camera: Some(c.camera.clone()),
        lock: Some(c.lock.clone()),
        chat_lock: Some(c.chat_lock.clone()),
    };
    let mut started = inbox_server::start(cfg.clone()).await;
    // Qualquer falha na porta escolhida (ocupada, ou reservada pelo Windows/Hyper-V) cai para outra.
    // Só ocupada é passageiro: a porta guardada fica para a próxima abertura.
    let mut keep_saved = false;
    if cfg.port != 0 {
        if let Err(e) = &started {
            eprintln!("Porta {} indisponível ({e}); usando outra.", cfg.port);
            keep_saved = e.downcast_ref::<inbox_server::PortInUse>().is_some();
            let mut avoid = others.clone();
            avoid.push(cfg.port);
            cfg.port = accounts::free_port(&avoid);
            started = inbox_server::start(cfg).await;
        }
    }
    match started {
        Ok(running) => {
            opening::step("servidor");
            if !keep_saved {
                accounts::save_port(&data_dir, running.port);
            }
            let origin = format!("http://127.0.0.1:{}", running.port);
            let state = running.state.clone();
            let mut rx = running.events();
            let conn = state.connection_state();
            {
                let mut insts = c.insts.lock().unwrap();
                if let Some(i) = insts.get_mut(&id) {
                    i.status = Some(conn.status);
                    i.origin = Some(origin.clone());
                    i.state = Some(state.clone());
                    i.running = Some(running);
                }
            }
            write_mcp(&c);
            if c.registry.lock().unwrap().accounts.first().map(|a| a.id.as_str()) == Some(id.as_str()) {
                // Registro do Claude Code apontando para outro exe (ex.: pasta do Electron apagada): refaz, fora da janela.
                let (entry, dir) = (inbox_server::mcp::McpEntry::for_current_exe(&c.user_data.join("mcp.json")), PathBuf::from(&account.data_dir));
                tauri::async_runtime::spawn(async move {
                    inbox_server::mcp::refresh_if_stale(entry.as_ref(), &dir).await;
                });
                apply_prefs(&app, &Value::Object(inbox_server::prefs::read(&state.store)));
            }
            let (app2, id2) = (app.clone(), id.clone());
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match rx.recv().await {
                        Ok(e) => handle_event(&app2, &id2, &e.evento),
                        // Entre os eventos perdidos pode estar o bloqueio: confere o trilho e a bandeja.
                        Err(RecvError::Lagged(_)) => {
                            layout(&app2);
                            push_rail(&app2);
                            float::sync_soon(&app2, Duration::ZERO);
                        }
                        Err(RecvError::Closed) => {
                            float::sync_soon(&app2, Duration::ZERO);
                            break;
                        }
                    }
                }
            });
            let a = app.clone();
            let _ = app.run_on_main_thread(move || open_page(&a, &id, origin.parse().unwrap()));
        }
        Err(e) => {
            eprintln!("Conta {} não iniciou: {e:#}", account.name);
            let msg = e.to_string();
            if let Some(i) = c.insts.lock().unwrap().get_mut(&id) {
                i.error = Some(msg.clone());
            }
            let q: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("m", &msg).finish();
            let a = app.clone();
            // Mesmo endereço que o Tauri dá às páginas do app (`WebviewUrl::App`) em cada sistema.
            let base = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
            let _ = app.run_on_main_thread(move || open_page(&a, &id, format!("{base}/erro.html?{q}").parse().unwrap()));
        }
    }
    push_rail(&app);
    count_unread_while_locked(&app, &unread_id);
}

/// Bloqueado, a página não monta o app e não manda o total de não lidas: ele sai do banco, para o selo e a
/// bandeja continuarem certos.
fn count_unread_while_locked(app: &AppHandle, id: &str) {
    let c = ctx(app);
    if !c.lock.locked() {
        return;
    }
    let Some(state) = c.insts.lock().unwrap().get(id).and_then(|i| i.state.clone()) else { return };
    let Ok(total) = state.store.unread_total() else { return };
    let changed = c.insts.lock().unwrap().get_mut(id).is_some_and(|i| std::mem::replace(&mut i.unread, total) != total);
    if changed {
        update_unread(app);
    }
}

// ---- eventos do servidor (o que o Electron recebia pelos callbacks de `startApp`)

fn handle_event(app: &AppHandle, id: &str, evento: &Evento) {
    let (name, v) = (evento.nome(), evento.dado());
    let c = ctx(app);
    // O que muda se a flutuante do vídeo deve existir. O que tira a imagem de vista a fecha sem esperar.
    match name {
        "lock" | "locked-folder" | "chat-hidden" => float::sync_soon(app, Duration::ZERO),
        "call" | "state" => float::sync_soon(app, float::SETTLE),
        _ => {}
    }
    if matches!(name, "message" | "chat" | "reload" | "lock") {
        count_unread_while_locked(app, id);
    }
    match name {
        "message" => notify(app, id, &v["chat"], &v["message"]),
        "call" => on_call(app, id, v),
        "lock" => {
            layout(app);
            push_rail(app);
            if v["locked"] == true {
                // Avisos de antes do bloqueio saem da Central de Ações: mostram nome e texto.
                let (a, id) = (app.clone(), id.to_string());
                tauri::async_runtime::spawn_blocking(move || {
                    toast::remove(&id, None);
                    call_again_locked(&a, &id);
                });
            }
        }
        "reminder" if v["chat"]["locked"] != true => remind(app, id, &v["chat"], &v["reminder"]),
        "connection" => {
            let was = {
                let mut insts = c.insts.lock().unwrap();
                let Some(i) = insts.get_mut(id) else { return };
                let was = i.status.clone();
                i.status = v["status"].as_str().map(String::from);
                i.me = v["me"].as_str().map(String::from);
                i.syncing = v["syncing"] == true;
                was
            };
            // Só ao conectar: durante a fila offline o estado volta a cada segundo com a contagem.
            if v["status"] == "conectado" && was.as_deref() != Some("conectado") {
                warn_duplicate(app, id);
            }
            if link_ready(&c, id) {
                emit(app, id, "app:link", &Value::Null);
            }
            push_rail(app);
        }
        "chat-hidden" => {
            clear_chat(app, id, v["jid"].as_str().unwrap_or(""));
            let id = id.to_string();
            tauri::async_runtime::spawn_blocking(move || {
                // Todos os da conta: os de lembrete e de falha não se acham pela conversa, e os de antes de reabrir o app ninguém contou.
                toast::remove(&id, None);
                let _ = std::fs::remove_dir_all(media_dir(&id));
            });
        }
        // Conversa lida (por aqui ou em outro aparelho): some o toast e a contagem recomeça.
        "chat" if v["unread"] == 0 => clear_chat(app, id, v["jid"].as_str().unwrap_or("")),
        "state" if c.registry.lock().unwrap().accounts.first().map(|a| a.id.as_str()) == Some(id) => apply_prefs(app, &v["prefs"]),
        _ => {}
    }
}

/// Tema da janela e iniciar com o Windows seguem as preferências da conta principal.
fn apply_prefs(app: &AppHandle, prefs: &Value) {
    let theme = prefs["theme"].as_str().unwrap_or("system");
    if let Some(w) = app.get_window("main") {
        let _ = w.set_theme(opening::parse_theme(theme));
    }
    // O estilo Minimalista é sempre claro (`ui/theme.ts`).
    opening::save_theme(&ctx(app).user_data, if prefs["uiStyle"] == "minimal" { "light" } else { theme });
    // Empacotado só: em desenvolvimento registraria o executável de desenvolvimento.
    if cfg!(debug_assertions) {
        return;
    }
    let exe = std::env::var("APPIMAGE").map(PathBuf::from).or_else(|_| std::env::current_exe());
    let Ok(exe) = exe else { return };
    let args: &[&str] = if prefs["startMinimized"] == true { &["--hidden"] } else { &[] };
    let built = auto_launch::AutoLaunchBuilder::new().set_app_name(PRODUCT).set_app_path(&exe.to_string_lossy()).set_args(args).build();
    let result = built.and_then(|al| if prefs["startWithWindows"] == true { al.enable() } else if al.is_enabled().unwrap_or(false) { al.disable() } else { Ok(()) });
    if let Err(e) = result {
        eprintln!("Falha ao configurar o início com o sistema: {e}");
    }
}

/// O mesmo número em duas contas faz o WhatsApp derrubar uma delas: avisa logo.
fn warn_duplicate(app: &AppHandle, id: &str) {
    let c = ctx(app);
    let phone = |m: &str| m.split([':', '@']).next().unwrap_or("").to_string();
    let found = {
        let insts = c.insts.lock().unwrap();
        let Some(me) = insts.get(id).and_then(|i| i.me.as_deref()).map(phone) else { return };
        let this = insts[id].account.name.clone();
        insts.values().find(|o| o.account.id != id && o.status.as_deref() == Some("conectado") && o.me.as_deref().map(phone).as_deref() == Some(me.as_str())).map(|o| (me.clone(), o.account.name.clone(), this))
    };
    if let Some((me, other, this)) = found {
        let text = if c.lock.locked() {
            "O mesmo número está em duas contas e fica caindo. Desbloqueie o app e remova uma delas em Configurações → Conta e dados.".into()
        } else {
            format!("O número +{me} já está na conta \"{other}\".\n\nRemova a conta \"{this}\" ou conecte outro número nela; o mesmo número em duas contas fica caindo.")
        };
        app.dialog()
            .message(text)
            .title(PRODUCT)
            .kind(MessageDialogKind::Warning)
            .show(|_| {});
    }
}

// ---- adicionar, renomear e remover contas

async fn add_new_account(app: AppHandle) {
    let c = ctx(&app);
    if c.lock.locked() {
        return show_window(&app);
    }
    if c.registry.lock().unwrap().accounts.len() >= MAX_ACCOUNTS {
        app.dialog().message(format!("O limite é de {MAX_ACCOUNTS} contas.")).title(PRODUCT).show(|_| {});
        return;
    }
    show_window(&app);
    let source = {
        let insts = c.insts.lock().unwrap();
        insts.get(&active_id(&c)).and_then(|i| i.state.clone().map(|s| (i.account.name.clone(), s)))
    };
    let mut copy = false;
    if let Some((name, _)) = &source {
        let a = app.clone();
        let detail = format!("Adicionar outra conta do WhatsApp\n\nA conta nova é separada: conversas, número e configurações próprios.\n\nQuer começar com as configurações de \"{name}\" (chaves de IA, etiquetas, respostas rápidas e preferências)? As conversas nunca são copiadas.");
        let answer = tauri::async_runtime::spawn_blocking(move || {
            a.dialog()
                .message(detail)
                .title("Adicionar conta")
                .kind(MessageDialogKind::Info)
                .buttons(MessageDialogButtons::YesNoCancelCustom("Copiar configurações".into(), "Começar do zero".into(), "Cancelar".into()))
                .blocking_show_with_result()
        })
        .await;
        match answer {
            Ok(tauri_plugin_dialog::MessageDialogResult::Custom(s)) if s == "Copiar configurações" => copy = true,
            Ok(tauri_plugin_dialog::MessageDialogResult::Custom(s)) if s == "Começar do zero" => {}
            Ok(tauri_plugin_dialog::MessageDialogResult::Yes) => copy = true,
            Ok(tauri_plugin_dialog::MessageDialogResult::No) => {}
            _ => return,
        }
    }
    let cur = c.registry.lock().unwrap().clone();
    let Ok((next, account)) = accounts::add(&c.user_data, &cur, "") else { return };
    persist(&c, next);
    let id = account.id.clone();
    start_instance(app.clone(), account).await;
    if copy {
        if let (Some((_, src)), Some(dst)) = (&source, c.insts.lock().unwrap().get(&id).and_then(|i| i.state.clone())) {
            copy_settings(src, &dst);
        }
    }
    activate(&app, &id);
    push_accounts(&app);
}

/// Configurações (não as conversas) da conta de origem para a nova: tudo menos o que é do número, mais etiquetas e respostas rápidas.
/// O servidor da conta nova já subiu: como o `importSettings` do Node, manda o broadcast "state" para a
/// página conectada mostrar as prefs copiadas. `apply_prefs` só vale para a conta principal, que a nova nunca é.
fn copy_settings(src: &Shared, dst: &Shared) {
    match inbox_server::prefs::copy_settings(&src.store, &dst.store) {
        Ok(()) => dst.broadcast("state", &dst.public_state()),
        Err(e) => eprintln!("Falha ao copiar as configurações para a conta nova: {e:#}"),
    }
}

fn rename_current(app: &AppHandle, id: &str, name: &str) {
    let c = ctx(app);
    let cur = c.registry.lock().unwrap().clone();
    persist(&c, accounts::rename(&cur, id, name));
    let fresh = c.registry.lock().unwrap().accounts.iter().find(|a| a.id == id).cloned();
    if let (Some(a), Some(i)) = (fresh, c.insts.lock().unwrap().get_mut(id)) {
        i.account = a;
    }
    push_rail(app);
    push_accounts(app);
}

async fn remove_existing(app: AppHandle, id: String) {
    let c = ctx(&app);
    if c.lock.locked() {
        return;
    }
    let (account, reg_len) = {
        let insts = c.insts.lock().unwrap();
        let Some(i) = insts.get(&id) else { return };
        (i.account.clone(), c.registry.lock().unwrap().accounts.len())
    };
    if !accounts::is_removable_dir(&c.user_data, &account) || reg_len <= 1 {
        app.dialog()
            .message("A conta principal não pode ser removida.\n\nPara usar outro número nela, abra Configurações → Conta → Trocar de número.")
            .title(PRODUCT)
            .show(|_| {});
        return;
    }
    let a = app.clone();
    let name = account.name.clone();
    let ok = tauri::async_runtime::spawn_blocking(move || {
        a.dialog()
            .message(format!("Remover a conta \"{name}\"?\n\nO WhatsApp desta conta é desconectado e as conversas, configurações e mídias dela são apagadas deste computador. As outras contas não mudam."))
            .title("Remover conta")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom("Remover conta".into(), "Cancelar".into()))
            .blocking_show()
    })
    .await
    .unwrap_or(false);
    // O app pode ter bloqueado com a pergunta aberta.
    if !ok || c.lock.locked() {
        return;
    }
    let cur = c.registry.lock().unwrap().clone();
    if let Ok(next) = accounts::remove(&cur, &id) {
        persist(&c, next);
    }
    let removed = c.insts.lock().unwrap().remove(&id);
    // Sem a conta, a chamada dela não tem mais flutuante.
    float::sync_soon(&app, Duration::ZERO);
    if let Some(wv) = app.get_webview(&label(&id)) {
        let _ = wv.close();
    }
    let prefix = format!("{id}:");
    let keys: Vec<String> = c.toasts.lock().unwrap().keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
    for k in keys {
        c.counter.lock().unwrap().clear(&k);
        c.toasts.lock().unwrap().remove(&k);
    }
    let gone = id.clone();
    tauri::async_runtime::spawn_blocking(move || toast::remove(&gone, None));
    if let Some(running) = removed.and_then(|i| i.running) {
        running.shutdown().await;
    }
    let _ = std::fs::remove_dir_all(&account.data_dir);
    let active = active_id(&c);
    activate(&app, &active);
    push_accounts(&app);
    update_unread(&app);
}

fn account_menu(app: &AppHandle, id: &str) {
    let c = ctx(app);
    let Some(account) = c.insts.lock().unwrap().get(id).map(|i| i.account.clone()) else { return };
    let removable = accounts::is_removable_dir(&c.user_data, &account);
    let built = (|| -> tauri::Result<Menu<tauri::Wry>> {
        MenuBuilder::new(app)
            .item(&MenuItemBuilder::with_id(format!("acct-open:{id}"), format!("Abrir {}", account.name)).build(app)?)
            .item(&MenuItemBuilder::with_id(format!("acct-rename:{id}"), "Renomear…").build(app)?)
            .separator()
            .item(&MenuItemBuilder::with_id(format!("acct-remove:{id}"), "Remover conta…").enabled(removable).build(app)?)
            .build()
    })();
    if let (Ok(menu), Some(w)) = (built, app.get_window("main")) {
        let _ = menu.popup(w);
    }
}

// ---- notificações (por conta)

fn icon_path(c: &Ctx) -> PathBuf {
    let path = c.user_data.join("notification-icon.png");
    if std::fs::read(&path).ok().as_deref() != Some(ICON) {
        let _ = std::fs::create_dir_all(&c.user_data);
        let _ = std::fs::write(&path, ICON);
    }
    path
}

/// Todo toast com dado de conversa passa por aqui no último instante: a espera pela foto pode terminar já com o app bloqueado.
fn show_toast(c: &Ctx, t: toast::Toast, locked_title: &str, on_action: impl Fn(Action) + Send + 'static) -> Option<u32> {
    let t = if c.lock.locked() { t.anonymous(locked_title, icon_path(c)) } else { t };
    toast::show(t, on_action)
}

/// Com mais de uma conta, o toast diz de qual conta veio.
fn with_account(c: &Ctx, id: &str, title: String) -> String {
    let name = c.insts.lock().unwrap().get(id).map(|i| i.account.name.clone()).unwrap_or_default();
    if multiple(c) { format!("{name} · {title}") } else { title }
}

fn in_quiet_hours(prefs: &Value) -> bool {
    let (Some(s), Some(e)) = (prefs["quietStart"].as_str(), prefs["quietEnd"].as_str()) else { return false };
    if s == e {
        return false;
    }
    // São Paulo sem horário de verão desde 2019: UTC-3 fixo.
    let mins = ((now_ms() / 60_000) as i64 - 180).rem_euclid(1440);
    let now = format!("{:02}:{:02}", mins / 60, mins % 60);
    if s < e { now.as_str() >= s && now.as_str() < e } else { now.as_str() >= s || now.as_str() < e }
}

fn prefs_of(c: &Ctx, id: &str) -> Option<Value> {
    let state = c.insts.lock().unwrap().get(id).and_then(|i| i.state.clone())?;
    Some(Value::Object(inbox_server::prefs::read(&state.store)))
}

/// Arquivos copiados ou abertos fora do app; trancar uma conversa apaga a pasta da conta.
fn media_dir(id: &str) -> PathBuf {
    std::env::temp_dir().join(PRODUCT).join(id)
}

fn clear_chat(app: &AppHandle, id: &str, jid: &str) {
    let c = ctx(app);
    let key = format!("{id}:{jid}");
    // Avisou desde a última leitura: os toasts dela saem também da Central de Ações (Windows).
    let notified = c.counter.lock().unwrap().get(&key) > 0;
    c.counter.lock().unwrap().clear(&key);
    c.toasts.lock().unwrap().remove(&key);
    if notified {
        let (id, jid) = (id.to_string(), jid.to_string());
        tauri::async_runtime::spawn_blocking(move || toast::remove(&id, Some(&jid)));
    }
}

fn open_chat(app: &AppHandle, id: &str, jid: &str) {
    activate(app, id);
    show_window(app);
    emit(app, id, "app:open-chat", &json!(jid));
    clear_chat(app, id, jid);
}

fn post_json(origin: &str, path: &str, body: &Value) -> anyhow::Result<()> {
    post_json_within(origin, path, body, Duration::from_secs(30))
}

/// Envio pelo toast: o servidor espera a conexão voltar (até 60 s) e o ack (até 20 s). Com o prazo
/// comum de 30 s o toast diria "não enviada" de uma mensagem que sai depois, e a pessoa mandaria de novo.
const SEND_TIMEOUT: Duration = Duration::from_secs(120);

fn post_json_within(origin: &str, path: &str, body: &Value, timeout: Duration) -> anyhow::Result<()> {
    let mut res = platform::http(timeout)
        .post(&format!("{origin}{path}"))
        .header("content-type", "application/json")
        .send(body.to_string())?;
    if res.status().as_u16() >= 400 {
        let text = res.body_mut().read_to_string().unwrap_or_default();
        let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"].as_str().map(String::from));
        anyhow::bail!("{}", msg.unwrap_or_else(|| format!("HTTP {}", res.status().as_u16())));
    }
    Ok(())
}

fn failure(app: &AppHandle, id: &str, chat: &Value, title: String, detail: String) {
    let c = ctx(app);
    let (app2, id2, jid) = (app.clone(), id.to_string(), chat["jid"].as_str().unwrap_or("").to_string());
    // Um por falha: o texto que não foi enviado não some com a falha seguinte.
    let tag = format!("falha:{jid}:{}", now_ms());
    let t = toast::Toast {
        title: with_account(&c, id, title),
        body: detail.chars().take(180).collect(),
        icon: Some(icon_path(&c)),
        silent: false,
        urgent: false,
        mark_read: false,
        reply: false,
        chat: Some((id.to_string(), tag)),
        replace: None,
        call: false,
    };
    tauri::async_runtime::spawn_blocking(move || {
        show_toast(&ctx(&app2), t, "Não foi possível concluir uma ação", move |_| open_chat(&app2, &id2, &jid));
    });
}

/// Foto da conversa no toast (o `chatIcon` do Electron): espera a miniatura até 1,5 s; sem foto, ou
/// demorando, vai o ícone do app. No Windows o toast a recorta em círculo.
async fn chat_icon(c: &Ctx, state: Option<Shared>, jid: &str) -> PathBuf {
    let photo = match state {
        Some(s) => tokio::time::timeout(Duration::from_millis(1500), s.photos.thumb(jid)).await.ok().flatten(),
        None => None,
    };
    photo.and_then(|bytes| avatar_file(&c.user_data, &bytes)).unwrap_or_else(|| icon_path(c))
}

/// Grava a miniatura (JPEG) uma vez por conteúdo, para o toast ler do disco.
fn avatar_file(user_data: &Path, bytes: &[u8]) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let name: String = Sha256::digest(bytes).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let path = user_data.join("avatars").join(format!("{name}.jpg"));
    if !path.exists() {
        std::fs::create_dir_all(path.parent()?).ok()?;
        // Grava ao lado e troca: escrita interrompida não deixa um JPEG cortado que o `exists` manteria para sempre.
        let part = path.with_extension(format!("{}.part", std::process::id()));
        if std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, &path)).is_err() {
            let _ = std::fs::remove_file(&part);
            return None;
        }
    }
    Some(path)
}

/// Resposta escrita no toast: envia pela rota de envio e, enviada, marca a conversa como lida.
fn reply_from_toast(app: &AppHandle, id: &str, chat: &Value, text: &str) {
    if text.is_empty() {
        return;
    }
    let Some(origin) = ctx(app).insts.lock().unwrap().get(id).and_then(|i| i.origin.clone()) else { return };
    let jid = urlenc(chat["jid"].as_str().unwrap_or(""));
    match post_json_within(&origin, &format!("/api/chats/{jid}/send"), &json!({ "text": text }), SEND_TIMEOUT) {
        // Enviou: falha só no marcar como lida não vira "não enviada".
        Ok(()) => {
            if let Err(e) = post_json(&origin, &format!("/api/chats/{jid}/read"), &json!({})) {
                eprintln!("Falha ao marcar como lida após responder: {e}");
            }
        }
        Err(e) => failure(app, id, chat, format!("Mensagem não enviada para {}", chat["name"].as_str().unwrap_or("")), format!("{e} Texto: {text}")),
    }
}

fn notify(app: &AppHandle, id: &str, chat: &Value, message: &Value) {
    let c = ctx(app);
    // Só mensagem recebida ao vivo, de conversa que não está arquivada nem silenciada.
    if !texts::should_notify(chat, message, now_ms()) {
        return;
    }
    if c.insts.lock().unwrap().get(id).is_some_and(|i| i.syncing) {
        return; // fila offline (app reaberto): entra como não lida, sem toast por mensagem que já passou
    }
    let Some(prefs) = prefs_of(&c, id) else { return };
    if prefs["notifyEnabled"] != true {
        return;
    }
    let win = app.get_window("main");
    // Com a conta na frente a mensagem já aparece na tela.
    if let Some(w) = &win {
        if !c.lock.locked() && w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) && active_id(&c) == id {
            return;
        }
    }
    if in_quiet_hours(&prefs) {
        return;
    }
    if let Some(w) = &win {
        let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
    let jid = chat["jid"].as_str().unwrap_or("").to_string();
    let key = format!("{id}:{jid}");
    let count = c.counter.lock().unwrap().bump(&key);
    let urgent = texts::is_urgent(chat);
    let t = toast::Toast {
        title: with_account(&c, id, texts::title(chat, count)),
        body: texts::body(message["text"].as_str().unwrap_or(""), message["media"]["seconds"].as_f64(), prefs["notifyPreview"] == true),
        icon: None,
        silent: prefs["notifySound"] != true,
        urgent,
        mark_read: true,
        reply: true,
        chat: Some((id.to_string(), jid.clone())),
        replace: None,
        call: false,
    };
    let (app2, id2, chat2) = (app.clone(), id.to_string(), chat.clone());
    let state = c.insts.lock().unwrap().get(id).and_then(|i| i.state.clone());
    tauri::async_runtime::spawn(async move {
        let t = toast::Toast { icon: Some(chat_icon(&ctx(&app2), state, &jid).await), ..t };
        tauri::async_runtime::spawn_blocking(move || {
            let c = ctx(&app2);
            // Mensagem mais nova, ou conversa lida durante a espera: este toast ficou obsoleto.
            if c.counter.lock().unwrap().get(&key) != count {
                return;
            }
            let t = toast::Toast { replace: c.toasts.lock().unwrap().get(&key).copied(), ..t };
            let (a3, i3, c3) = (app2.clone(), id2.clone(), chat2.clone());
            let shown = show_toast(&c, t, "Nova mensagem", move |action| {
                let jid = c3["jid"].as_str().unwrap_or("").to_string();
                // Toast de antes do bloqueio: os botões não agem, só trazem a tela de bloqueio.
                let action = if ctx(&a3).lock.locked() { Action::Open } else { action };
                match action {
                    // Accept/Reject só existem no toast de chamada; aqui nunca chegam.
                    Action::Open | Action::Accept | Action::Reject => open_chat(&a3, &i3, &jid),
                    Action::MarkRead => {
                        let origin = ctx(&a3).insts.lock().unwrap().get(&i3).and_then(|i| i.origin.clone());
                        let body = json!({});
                        let path = format!("/api/chats/{}/read", urlenc(&jid));
                        if let Some(Err(e)) = origin.map(|o| post_json(&o, &path, &body)) {
                            failure(&a3, &i3, &c3, format!("Não foi possível marcar {} como lida", c3["name"].as_str().unwrap_or("")), e.to_string());
                        }
                    }
                    // Fora da thread do toast: o envio espera a confirmação do servidor.
                    Action::Reply(text) => {
                        let (a4, i4, c4) = (a3.clone(), i3.clone(), c3.clone());
                        tauri::async_runtime::spawn_blocking(move || reply_from_toast(&a4, &i4, &c4, text.trim()));
                    }
                }
            });
            if let Some(n) = shown {
                c.toasts.lock().unwrap().insert(key, n);
            }
        });
    });
}

/// Decide se a chamada recebida ganha toast: só tocando e de entrada, e só se a pessoa não está
/// olhando o app (janela oculta na bandeja, minimizada, sem foco, ou com outra conta na frente).
fn call_toast_wanted(state: &str, direction: &str, visible: bool, minimized: bool, focused: bool, active_here: bool) -> bool {
    state == "ringing" && direction == "in" && !(visible && !minimized && focused && active_here)
}

/// Bloqueou com uma chamada tocando: a faixa saiu da tela e o toast (com o nome) também. Volta o aviso sem nome.
fn call_again_locked(app: &AppHandle, id: &str) {
    let c = ctx(app);
    let Some(state) = c.insts.lock().unwrap().get(id).and_then(|i| i.state.clone()) else { return };
    let Some(call) = state.wa.current_call().map(|call| json!(call)).filter(|v| v["state"] == "ringing") else { return };
    let call_id = call["id"].as_str().unwrap_or("");
    let shown = c.call_toasts.lock().unwrap().remove(&format!("{id}:{call_id}"));
    if let Some(n) = shown {
        toast::close_call(id, call_id, n);
    }
    on_call(app, id, &call);
}

/// Evento `call`: mostra o toast com Atender/Recusar ao tocar; retira-o quando a chamada sai de `ringing`.
fn on_call(app: &AppHandle, id: &str, call: &Value) {
    let c = ctx(app);
    let call_id = call["id"].as_str().unwrap_or("").to_string();
    if call_id.is_empty() {
        return;
    }
    let key = format!("{id}:{call_id}");
    let state = call["state"].as_str().unwrap_or("");
    if state != "ringing" {
        // Atendida, recusada, encerrada ou atendida em outro aparelho: o toast ficou obsoleto.
        if let Some(n) = c.call_toasts.lock().unwrap().remove(&key) {
            let account = id.to_string();
            tauri::async_runtime::spawn_blocking(move || toast::close_call(&account, &call_id, n));
        }
        return;
    }
    // Conversa trancada não avisa, nem com a pasta aberta: a chamada aparece só na faixa do app.
    let server = c.insts.lock().unwrap().get(id).and_then(|i| i.state.clone());
    if server.is_none_or(|s| s.store.is_locked(call["chatJid"].as_str().unwrap_or("")).unwrap_or(true)) {
        return;
    }
    let Some(prefs) = prefs_of(&c, id) else { return };
    if prefs["notifyEnabled"] != true {
        return;
    }
    let win = app.get_window("main");
    let (visible, minimized, focused) = win
        .as_ref()
        .map(|w| (w.is_visible().unwrap_or(false), w.is_minimized().unwrap_or(false), w.is_focused().unwrap_or(false)))
        .unwrap_or((false, false, false));
    if !call_toast_wanted(state, call["direction"].as_str().unwrap_or(""), visible, minimized, focused && !c.lock.locked(), active_id(&c) == id) {
        return;
    }
    {
        // Reserva a chave já: o mesmo toque reemitido não duplica, e um fim que chegue antes do
        // `show` terminar a remove (o toast é fechado logo que aparecer).
        let mut toasts = c.call_toasts.lock().unwrap();
        if toasts.contains_key(&key) {
            return;
        }
        toasts.insert(key.clone(), 0);
    }
    let name = call["name"].as_str().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| call["peer"].as_str().unwrap_or("").split(['@', ':']).next().unwrap_or("").to_string());
    let t = toast::Toast {
        title: with_account(&c, id, name),
        body: "Chamada de voz do WhatsApp".into(),
        icon: Some(icon_path(&c)),
        silent: true,
        urgent: true,
        mark_read: false,
        reply: false,
        // Windows: Tag = id da chamada, Group = conta; `close_call` o retira pelo History.
        chat: Some((id.to_string(), call_id.clone())),
        replace: None,
        call: true,
    };
    let (app2, id2, chat_jid) = (app.clone(), id.to_string(), call["chatJid"].as_str().unwrap_or("").to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let (a3, i3, cid3, jid3) = (app2.clone(), id2.clone(), call_id.clone(), chat_jid.clone());
        let shown = show_toast(&ctx(&app2), t, "Chamada de voz recebida", move |action| {
            let action = if ctx(&a3).lock.locked() { Action::Open } else { action };
            let origin = ctx(&a3).insts.lock().unwrap().get(&i3).and_then(|i| i.origin.clone());
            let verb = match action {
                Action::Accept => "accept",
                Action::Reject => "reject",
                _ => {
                    // Clique no corpo: só abre a janela.
                    activate(&a3, &i3);
                    show_window(&a3);
                    return;
                }
            };
            ctx(&a3).call_toasts.lock().unwrap().remove(&format!("{i3}:{cid3}"));
            let res = origin.map(|o| post_json(&o, &format!("/api/calls/{}/{verb}", urlenc(&cid3)), &json!({})));
            match res {
                Some(Err(e)) => failure(&a3, &i3, &json!({ "jid": jid3 }), format!("Não foi possível {} a chamada", if verb == "accept" { "atender" } else { "recusar" }), e.to_string()),
                _ if verb == "accept" => {
                    activate(&a3, &i3);
                    show_window(&a3);
                }
                _ => {}
            }
        });
        // Windows não devolve id (0): lá o toast é retirado pela Tag (id da chamada); a chave serve para
        // não repetir o toast do mesmo toque.
        let shown = shown.unwrap_or(0);
        let c2 = ctx(&app2);
        let ended = match c2.call_toasts.lock().unwrap().get_mut(&key) {
            Some(n) => {
                *n = shown;
                false
            }
            None => true,
        };
        if ended {
            toast::close_call(&id2, &call_id, shown);
        }
    });
}

fn urlenc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

/// Lembrete é pedido explícito seu: avisa mesmo com o app na frente e no horário de silêncio.
fn remind(app: &AppHandle, id: &str, chat: &Value, reminder: &Value) {
    let c = ctx(app);
    let silent = prefs_of(&c, id).is_some_and(|p| p["notifySound"] != true);
    let text = reminder["text"].as_str().filter(|s| !s.is_empty()).unwrap_or("Hora de retomar esta conversa.");
    let t = toast::Toast {
        title: with_account(&c, id, format!("Lembrete: {}", chat["name"].as_str().unwrap_or(""))),
        body: text.to_string(),
        icon: None,
        silent,
        urgent: false,
        mark_read: false,
        reply: false,
        chat: Some((id.to_string(), format!("lembrete:{}:{}", chat["jid"].as_str().unwrap_or(""), reminder["id"]))),
        replace: None,
        call: false,
    };
    let (app2, id2, jid) = (app.clone(), id.to_string(), chat["jid"].as_str().unwrap_or("").to_string());
    let state = c.insts.lock().unwrap().get(id).and_then(|i| i.state.clone());
    tauri::async_runtime::spawn(async move {
        let t = toast::Toast { icon: Some(chat_icon(&ctx(&app2), state, &jid).await), ..t };
        tauri::async_runtime::spawn_blocking(move || {
            show_toast(&ctx(&app2), t, "Lembrete", move |_| open_chat(&app2, &id2, &jid));
        });
    });
}

// ---- não lidas: soma de todas as contas no ícone da barra de tarefas e na bandeja

fn update_unread(app: &AppHandle) {
    let c = ctx(app);
    let total: u32 = c.insts.lock().unwrap().values().map(|i| i.unread).sum();
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(if total > 0 { format!("{PRODUCT} — {total} não lidas") } else { PRODUCT.to_string() }));
    }
    push_rail(app);
    let draw = c.badge_draw.fetch_add(1, Ordering::SeqCst) + 1;
    if total == 0 {
        #[cfg(windows)]
        if let Some(w) = app.get_window("main") {
            let _ = w.set_overlay_icon(None);
        }
        return;
    }
    // O selo é desenhado pelo trilho (mesmo desenho da página), com o total de todas as contas.
    if let Some(r) = app.get_webview("rail") {
        let _ = r.eval(format!("window.__railBadge&&window.__railBadge({total},{draw})"));
    }
}

fn set_badge(app: &AppHandle, draw: u64, data_url: &str) {
    let c = ctx(app);
    if draw != c.badge_draw.load(Ordering::SeqCst) {
        return;
    }
    let Some(b64) = data_url.strip_prefix("data:image/png;base64,") else { return };
    use base64::Engine;
    let Ok(png) = base64::engine::general_purpose::STANDARD.decode(b64) else { return };
    #[cfg(windows)]
    if let (Some(w), Ok(img)) = (app.get_window("main"), Image::from_bytes(&png)) {
        let _ = w.set_overlay_icon(Some(img));
    }
    #[cfg(not(windows))]
    let _ = png; // selo na barra de tarefas é recurso do Windows
}

// ---- links "abrir conversa" (whatsapp://send?phone=...&text=...)

fn link_ready(c: &Ctx, id: &str) -> bool {
    c.pending_link.lock().unwrap().as_ref().is_some_and(|(a, _)| a == id)
        && c.insts.lock().unwrap().get(id).is_some_and(|i| i.status.as_deref() == Some("conectado"))
}

/// Abre o link na conta ativa: a página abre a conversa e põe o texto como rascunho, sem enviar.
fn open_link(app: &AppHandle, link: WaLink) {
    let c = ctx(app);
    let id = {
        let insts = c.insts.lock().unwrap();
        let active = active_id(&c);
        if insts.contains_key(&active) { Some(active) } else { insts.keys().next().cloned() }
    };
    let Some(id) = id else { return };
    *c.pending_link.lock().unwrap() = Some((id.clone(), link));
    activate(app, &id);
    show_window(app);
    if link_ready(&c, &id) {
        emit(app, &id, "app:link", &Value::Null);
    }
}

// ---- bandeja

fn build_tray_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main") else { return };
    let c = ctx(app);
    let reg = c.registry.lock().unwrap().clone();
    let unread: HashMap<String, u32> = c.insts.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.unread)).collect();
    let result = (|| -> tauri::Result<Menu<tauri::Wry>> {
        let mut m = MenuBuilder::new(app).item(&MenuItemBuilder::with_id("open", format!("Abrir {PRODUCT}")).build(app)?).separator();
        // Bloqueado, a bandeja não mostra o nome das contas.
        if reg.accounts.len() > 1 && !c.lock.locked() {
            for a in &reg.accounts {
                let n = unread.get(&a.id).copied().unwrap_or(0);
                let text = if n > 0 { format!("{} ({n})", a.name) } else { a.name.clone() };
                m = m.item(&CheckMenuItemBuilder::with_id(format!("tray-acct:{}", a.id), text).checked(a.id == reg.active).build(app)?);
            }
            m = m.separator();
        }
        m.item(&MenuItemBuilder::with_id("settings", "Configurações").build(app)?)
            .item(&MenuItemBuilder::with_id("add", "Adicionar conta do WhatsApp…").enabled(reg.accounts.len() < MAX_ACCOUNTS).build(app)?)
            .separator()
            .item(&MenuItemBuilder::with_id("quit", "Sair").build(app)?)
            .build()
    })();
    if let Ok(menu) = result {
        let _ = tray.set_menu(Some(menu));
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    let app2 = app.clone();
    match id {
        "open" => show_window(app),
        "settings" => {
            show_window(app);
            let c = ctx(app);
            emit(app, &active_id(&c), "app:open-settings", &Value::Null);
        }
        "add" => {
            tauri::async_runtime::spawn(add_new_account(app2));
        }
        "quit" => {
            tauri::async_runtime::spawn(quit(app2));
        }
        other => {
            if let Some(a) = other.strip_prefix("tray-acct:") {
                activate(app, a);
                show_window(app);
            } else if let Some(a) = other.strip_prefix("acct-open:") {
                activate(app, a);
            } else if let Some(a) = other.strip_prefix("acct-rename:") {
                activate(app, a);
                emit(app, a, "app:open-settings", &json!("conta"));
            } else if let Some(a) = other.strip_prefix("acct-remove:") {
                tauri::async_runtime::spawn(remove_existing(app2, a.to_string()));
            }
        }
    }
}

// ---- encerramento e atualização

async fn close_all(app: &AppHandle) {
    let c = ctx(app);
    // Primeiro tira as contas do ar: um `write_mcp` atrasado não recria o arquivo (nem com `quitting`).
    let running: Vec<Running> = c.insts.lock().unwrap().values_mut().filter_map(|i| i.running.take()).collect();
    {
        let _guard = c.mcp_write.lock().unwrap();
        let _ = std::fs::remove_file(c.user_data.join("mcp.json"));
    }
    // Em paralelo: o prazo de `quit` vale para o conjunto, e uma conta lenta não deixa as outras sem `wa.stop()`.
    let tasks: Vec<_> = running.into_iter().map(|r| tauri::async_runtime::spawn(r.shutdown())).collect();
    for t in tasks {
        let _ = t.await;
    }
}

fn window_state_flags() -> StateFlags {
    StateFlags::all() - StateFlags::VISIBLE
}

/// Grava a posição e o tamanho da janela já, antes de encerrar: o plugin só grava sozinho no fim do
/// `RunEvent::Exit`, e na atualização o instalador pode encerrar o processo antes disso.
fn save_window_state(app: &AppHandle) {
    let _ = app.save_window_state(window_state_flags());
}

/// Grava 1 s depois do último movimento ou redimensionamento: o estado sobrevive mesmo se o processo
/// for encerrado à força (instalador rodado à mão, desligamento do Windows).
fn save_window_state_soon(app: &AppHandle) {
    static GERACAO: AtomicU64 = AtomicU64::new(0);
    let minha = GERACAO.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        if GERACAO.load(Ordering::SeqCst) == minha {
            save_window_state(&app);
        }
    });
}

async fn quit(app: AppHandle) {
    ctx(&app).quitting.store(true, Ordering::SeqCst);
    // A flutuante do vídeo some já: desligar as contas pode levar até 10 s.
    float::sync_soon(&app, Duration::ZERO);
    save_window_state(&app);
    // Sair nunca fica preso a uma conta que não termina de desligar.
    let _ = tokio::time::timeout(Duration::from_secs(10), close_all(&app)).await;
    app.exit(0);
}

/// Instalador baixado e conferido: encerra as contas, passa a vez ao popup do instalador e instala.
fn apply_update(app: &AppHandle, path: PathBuf, version: String) {
    let c = ctx(app);
    let updates = c.updates.get().cloned();
    let log = |level: &str, msg: &str| {
        if let Some(u) = &updates {
            u.log(level, msg);
        }
    };
    c.quitting.store(true, Ordering::SeqCst);
    float::sync_soon(app, Duration::ZERO);
    save_window_state(app);
    // Popup animado desde já: o encerramento das contas pode levar vários segundos.
    splash::show_updating(app);
    // Nunca deixa a instalação esperando o encerramento para sempre. O `timeout` nasce dentro do
    // `async`: criado nesta thread comum (fora do tokio), daria pânico e o app fecharia sem instalar (v0.0.173).
    let _ = tauri::async_runtime::block_on(async { tokio::time::timeout(Duration::from_secs(25), close_all(app)).await });
    let silent = splash::hand_off_to_installer(app, &|m| log("warn", m));
    log("info", &format!("Instalando v{version} ({}).", if silent { "silencioso, com popup" } else { "com a janela do instalador" }));
    match run_installer(&path, &|m| log("warn", m)) {
        Ok(()) => app.exit(0),
        Err(e) => {
            log("error", &format!("instalação falhou: {e:#}"));
            c.quitting.store(false, Ordering::SeqCst);
            if let Some(u) = &updates {
                // Contas já fechadas: reabrir o app é o caminho seguro.
                emit_all(app, "update:state", &json!({"status": "error", "version": version, "message": e.to_string()}));
                let _ = u;
            }
            app.restart();
        }
    }
}

#[cfg(windows)]
fn run_installer(path: &std::path::Path, _log: &dyn Fn(&str)) -> anyhow::Result<()> {
    // Instalador NSIS em silêncio; "/R --updated --force-run" reabre o app ao terminar (Tauri e electron-builder).
    let mut cmd = std::process::Command::new(path);
    cmd.args(["/S", "/R", "--updated", "--force-run"]);
    platform::hidden(&mut cmd).spawn()?;
    Ok(())
}

#[cfg(not(windows))]
fn run_installer(path: &std::path::Path, log: &dyn Fn(&str)) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let target = PathBuf::from(std::env::var("APPIMAGE").map_err(|_| anyhow::anyhow!("A atualização automática no Linux só funciona no AppImage."))?);
    // Copia ao lado e renomeia: a troca é atômica, e o AppImage em uso não fica pela metade.
    let next = target.with_extension("novo");
    std::fs::copy(path, &next)?;
    std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&next, &target)?;
    // O popup do app velho some quando ele fecha: o AppImage novo, em modo popup, assume antes.
    splash::hand_off_to_popup(&target, log);
    std::process::Command::new(&target).spawn()?;
    Ok(())
}

/// Windows: nome do app nas notificações e esquemas de link (o instalador também registra).
/// Sem isso o Windows pode exibir o nome do executável como remetente. Direto na API do registro: com
/// `reg.exe` eram 8 processos em fila, mais de meio segundo antes de a janela existir.
#[cfg(windows)]
fn register_platform(c: &Ctx) {
    if cfg!(debug_assertions) {
        return;
    }
    let set = |key: &str, name: &str, value: &str| {
        let result = windows_registry::CURRENT_USER.create(format!("Software\\Classes\\{key}")).and_then(|k| k.set_string(name, value));
        if let Err(e) = result {
            eprintln!("Falha ao registrar {key}: {e}");
        }
    };
    let app_key = format!("AppUserModelId\\{}", toast::APP_ID);
    set(&app_key, "DisplayName", PRODUCT);
    // IconUri precisa ser uma imagem pequena: com o .exe o shell lia o arquivo inteiro a cada toast.
    set(&app_key, "IconUri", &icon_path(c).to_string_lossy());
    if let Ok(exe) = std::env::current_exe() {
        for scheme in walink::LINK_SCHEMES {
            set(scheme, "", &format!("URL:{scheme}"));
            set(scheme, "URL Protocol", "");
            set(&format!("{scheme}\\shell\\open\\command"), "", &format!("\"{}\" \"%1\"", exe.display()));
        }
    }
}

// ---- comandos da ponte: só a página de uma conta (ou o trilho) fala com o app

fn arg_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

#[tauri::command]
async fn bridge(app: AppHandle, webview: Webview, channel: String, args: Value) -> Result<Value, String> {
    let c = ctx(&app);
    let wl = webview.label().to_string();
    // A flutuante do vídeo só pede para voltar ou fechar.
    if wl.starts_with(float::LABEL) {
        if !matches!(channel.as_str(), "video:back" | "video:close") {
            return Err("Canal desconhecido.".into());
        }
        let back = channel == "video:back";
        let a = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            // Traz o Inbox antes de fechar: destruída a janela em foco, o Windows recusaria a troca.
            if let Some(account) = float::account(&a, &wl).filter(|_| back) {
                activate(&a, &account);
                show_window(&a);
            }
            float::dismiss(&a, &wl);
        });
        return Ok(Value::Null);
    }
    if c.lock.locked() && !policy::allowed_while_locked(&channel) {
        return Ok(Value::Null);
    }
    if wl == "rail" {
        match channel.as_str() {
            // As contas e o selo enviados antes de o trilho carregar se perderam: manda de novo.
            "rail:ready" => {
                push_rail(&app);
                update_unread(&app);
            }
            "rail:select" => {
                if let Some(id) = args.as_str() {
                    activate(&app, id);
                }
            }
            "rail:menu" => {
                if let Some(id) = args.as_str().map(String::from) {
                    let a = app.clone();
                    let _ = app.run_on_main_thread(move || account_menu(&a, &id));
                }
            }
            "rail:add" => {
                tauri::async_runtime::spawn(add_new_account(app.clone()));
            }
            "rail:badge" => set_badge(&app, args["draw"].as_u64().unwrap_or(0), args["png"].as_str().unwrap_or("")),
            "shortcut" => switch_by_index(&app, args.as_u64().unwrap_or(0) as usize),
            _ => return Err("Canal desconhecido.".into()),
        }
        return Ok(Value::Null);
    }
    // Página de conta: o rótulo do webview identifica de qual conta veio.
    let Some(id) = wl.strip_prefix("acct-").map(String::from) else { return Err("Origem não autorizada.".into()) };
    let (origin, temp) = {
        let insts = c.insts.lock().unwrap();
        let Some(i) = insts.get(&id) else { return Err("Origem não autorizada.".into()) };
        (i.origin.clone(), media_dir(&id))
    };
    let updates = c.updates.get().cloned();
    let blocking = |f: Box<dyn FnOnce() -> Result<Value, String> + Send>| async move { tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())? };
    match channel.as_str() {
        "update:get" => Ok(updates.map_or(json!({"status": "idle"}), |u| u.get())),
        "update:check" => {
            let Some(u) = updates else { return Ok(Value::Null) };
            blocking(Box::new(move || Ok(u.check(true)))).await
        }
        "update:install" => Ok(updates.map_or(Value::Null, |u| u.install_latest())),
        "update:install-version" => Ok(updates.map_or(Value::Null, |u| u.install_version(args.as_str().unwrap_or("")))),
        "update:list" => {
            let Some(u) = updates else { return Ok(json!([])) };
            blocking(Box::new(move || u.list().map_err(|e| e.to_string()))).await
        }
        "app:info" => Ok(json!({"version": VERSION, "packaged": !cfg!(debug_assertions)})),
        "app:unread" => {
            let total = args["total"].as_u64().filter(|n| *n <= u32::MAX as u64).unwrap_or(0) as u32;
            if let Some(i) = c.insts.lock().unwrap().get_mut(&id) {
                i.unread = total;
            }
            update_unread(&app);
            Ok(Value::Null)
        }
        "app:focus" => {
            show_window(&app);
            if let Some(v) = app.get_webview(&label(&id)) {
                let _ = v.set_focus();
            }
            Ok(Value::Null)
        }
        // Link da conversa (target=_blank, Ctrl+clique, botão do meio): a ponte intercepta o clique e abre por aqui.
        "app:open-url" => {
            // O ShellExecute do Windows roda na thread da janela (COM já iniciado), não na do comando assíncrono.
            let url = args.as_str().unwrap_or("").to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("Só links http ou https abrem no navegador.".into());
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let a = app.clone();
            app.run_on_main_thread(move || {
                let _ = tx.send(a.opener().open_url(url, None::<&str>).map_err(|e| e.to_string()));
            })
            .map_err(|e| e.to_string())?;
            blocking(Box::new(move || {
                rx.recv_timeout(std::time::Duration::from_secs(15))
                    .map_err(|_| "O app não respondeu ao abrir o link.".to_string())?
                    .map_err(|e| format!("O navegador padrão não abriu o link. {e}"))?;
                Ok(Value::Null)
            }))
            .await
        }
        "shortcut" => {
            switch_by_index(&app, args.as_u64().unwrap_or(0) as usize);
            Ok(Value::Null)
        }
        // Mídia como arquivo: copiar para colar em outro app, ou abrir no app padrão sem ir para Downloads.
        "media:copy-files" => {
            let origin = origin.ok_or("Origem não autorizada.")?;
            let items = args["items"].as_array().cloned().unwrap_or_default();
            if items.is_empty() || items.len() > MAX_COPY_FILES {
                return Err(format!("Copie de 1 a {MAX_COPY_FILES} arquivos por vez."));
            }
            let text = args["text"].as_str().unwrap_or("").to_string();
            blocking(Box::new(move || {
                let mut paths = Vec::new();
                for it in &items {
                    let (Some(jid), Some(mid)) = (arg_str(it, "chatJid"), arg_str(it, "id")) else { return Err("Mensagem inválida.".to_string()) };
                    paths.push(files::media_to_temp(&origin, jid, mid, &temp).map_err(|e| e.to_string())?);
                }
                let bundle = files::bundle_paths(&paths).map_err(|e| e.to_string())?;
                clipboard::copy_files(&bundle, &text).map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }))
            .await
        }
        // Menu ou visualizador aberto numa mídia: o arquivo fica pronto antes do clique.
        "media:warm" => {
            if let (Some(origin), Some(jid), Some(mid)) = (origin, arg_str(&args, "chatJid").map(String::from), arg_str(&args, "id").map(String::from)) {
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = files::media_to_temp(&origin, &jid, &mid, &temp);
                });
            }
            Ok(Value::Null)
        }
        // PNG e JPEG vão pela área de transferência nativa; WebP (figurinha) a página converte.
        "media:copy-image" => {
            let origin = origin.ok_or("Origem não autorizada.")?;
            let (jid, mid) = (arg_str(&args, "chatJid").ok_or("Mensagem inválida.")?.to_string(), arg_str(&args, "id").ok_or("Mensagem inválida.")?.to_string());
            blocking(Box::new(move || {
                let path = files::media_to_temp(&origin, &jid, &mid, &temp).map_err(|e| e.to_string())?;
                clipboard::copy_image(&path).map(Value::Bool).map_err(|e| e.to_string())
            }))
            .await
        }
        "media:open" => {
            let origin = origin.ok_or("Origem não autorizada.")?;
            let (jid, mid) = (arg_str(&args, "chatJid").ok_or("Mensagem inválida.")?.to_string(), arg_str(&args, "id").ok_or("Mensagem inválida.")?.to_string());
            let path = blocking(Box::new(move || files::media_to_temp(&origin, &jid, &mid, &temp).map(|p| json!(p.to_string_lossy())).map_err(|e| e.to_string()))).await?;
            app.opener().open_path(path.as_str().unwrap_or(""), None::<&str>).map_err(|e| format!("Nenhum app abriu este arquivo. {e}"))?;
            Ok(Value::Null)
        }
        "chat:export" => {
            let origin = origin.ok_or("Origem não autorizada.")?;
            let jid = arg_str(&args, "chatJid").ok_or("Conversa inválida.")?.to_string();
            let zip = args["withMedia"] == true;
            let default = arg_str(&args, "defaultName").map(String::from).unwrap_or_else(|| format!("conversa.{}", if zip { "zip" } else { "txt" }));
            let name = files::safe_file_name(&default);
            let a = app.clone();
            let picked = tauri::async_runtime::spawn_blocking(move || {
                let mut d = a.dialog().file().set_title("Exportar conversa").set_file_name(&name).add_filter(if zip { "Arquivo zip" } else { "Texto" }, if zip { &["zip"] } else { &["txt"] });
                if let Some(w) = a.get_window("main") {
                    d = d.set_parent(&w);
                }
                if let Ok(dir) = a.path().download_dir() {
                    d = d.set_directory(dir);
                }
                d.blocking_save_file()
            })
            .await
            .map_err(|e| e.to_string())?;
            let Some(dest) = picked.and_then(|p| p.into_path().ok()) else { return Ok(Value::Null) };
            let dest = files::with_extension(dest, Some(if zip { "zip" } else { "txt" }));
            blocking(Box::new(move || {
                let url = format!("{origin}/api/chats/{}/export?media={}", urlenc(&jid), u8::from(zip));
                let mut res = platform::http(Duration::from_secs(600)).get(&url).call().map_err(|e| e.to_string())?;
                if res.status().as_u16() != 200 {
                    let body = res.body_mut().read_to_string().unwrap_or_default();
                    let msg = serde_json::from_str::<Value>(&body).ok().and_then(|v| v["error"].as_str().map(String::from));
                    return Err(msg.unwrap_or_else(|| format!("Não foi possível exportar (HTTP {}).", res.status().as_u16())));
                }
                let mut file = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
                std::io::copy(&mut res.body_mut().as_reader(), &mut file).map_err(|e| e.to_string())?;
                Ok(json!(dest.to_string_lossy()))
            }))
            .await
        }
        "app:take-link" => {
            let mut pending = c.pending_link.lock().unwrap();
            if pending.as_ref().is_some_and(|(a, _)| *a == id) && link_ready_locked(&c, &id) {
                return Ok(pending.take().map(|(_, l)| json!(l)).unwrap_or(Value::Null));
            }
            Ok(Value::Null)
        }
        "account:info" => Ok(account_info(&c, &id)),
        "account:rename" => {
            if let Some(name) = args.as_str() {
                rename_current(&app, &id, name);
            }
            Ok(account_info(&c, &id))
        }
        "account:add" => {
            tauri::async_runtime::spawn(add_new_account(app.clone()));
            Ok(Value::Null)
        }
        _ => Err("Canal desconhecido.".into()),
    }
}

/// Como `link_ready`, sem olhar o link pendente (quem chama já tem o lock dele).
fn link_ready_locked(c: &Ctx, id: &str) -> bool {
    c.insts.lock().unwrap().get(id).is_some_and(|i| i.status.as_deref() == Some("conectado"))
}

fn switch_by_index(app: &AppHandle, n: usize) {
    let c = ctx(app);
    let id = c.registry.lock().unwrap().accounts.get(n.wrapping_sub(1)).map(|a| a.id.clone());
    if let (Some(id), true) = (id, multiple(&c)) {
        activate(app, &id);
    }
}

// ---- janela e inicialização

fn create_window(app: &AppHandle) -> tauri::Result<()> {
    let icon = Image::from_bytes(ICON)?;
    let window = WindowBuilder::new(app, "main")
        .title(PRODUCT)
        .inner_size(1280.0, 820.0)
        .min_inner_size(360.0, 480.0)
        .visible(false)
        .icon(icon)?
        .build()?;
    // Tema da última abertura: as preferências ficam no banco, que ainda não abriu.
    let _ = window.set_theme(opening::saved_theme(&ctx(app).user_data));
    opening::cover(&window);
    let app2 = app.clone();
    window.on_window_event(move |event| match event {
        // Fechar a janela só esconde: o WhatsApp continua recebendo e o Jev classificando.
        WindowEvent::CloseRequested { api, .. } => {
            let c = ctx(&app2);
            if c.quitting.load(Ordering::SeqCst) {
                return;
            }
            api.prevent_close();
            if let Some(w) = app2.get_window("main") {
                let _ = w.hide();
            }
            layout(&app2);
            let states: Vec<Shared> = c.insts.lock().unwrap().values().filter_map(|i| i.state.clone()).collect();
            states.iter().for_each(|s| s.close_folder());
            float::sync_soon(&app2, float::SETTLE);
            if !c.tray_hint.swap(true, Ordering::SeqCst) {
                let t = toast::Toast {
                    title: PRODUCT.into(),
                    body: "Continua aberto aqui na bandeja, recebendo mensagens. Para sair, use Sair no menu do ícone.".into(),
                    icon: Some(icon_path(&c)),
                    silent: true,
                    urgent: false,
                    mark_read: false,
                    reply: false,
                    chat: None,
                    replace: None,
                    call: false,
                };
                tauri::async_runtime::spawn_blocking(move || {
                    toast::show(t, |_| {});
                });
            }
        }
        WindowEvent::Moved(_) => save_window_state_soon(&app2),
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            save_window_state_soon(&app2);
            layout(&app2);
            // Linux (X11): maximizar ou encaixar nem sempre emite o tamanho final de imediato; refaz depois que o WM aplica.
            if cfg!(target_os = "linux") {
                let a = app2.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(100));
                    layout(&a);
                });
            }
        }
        // Sem set_focus aqui: o Tauri já devolve o foco à última página, e este evento também chega
        // quando a própria página ganha foco. Focar de novo nesse momento mandava o foco do Windows para
        // a janela auxiliar do WebView2 (Chrome_WidgetWin_0): a roda e o teclado paravam (v0.0.170).
        WindowEvent::Focused(true) => {
            if let Some(w) = app2.get_window("main") {
                let _ = w.request_user_attention(None);
            }
            float::sync_soon(&app2, float::SETTLE);
        }
        WindowEvent::Focused(false) => float::sync_soon(&app2, float::SETTLE),
        _ => {}
    });
    Ok(())
}

fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    TrayIconBuilder::with_id("main")
        .icon(Image::from_bytes(ICON)?)
        .tooltip(PRODUCT)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    build_tray_menu(app);
    Ok(())
}

/// Pasta da interface compilada: DIST_DIR, depois o recurso do instalador, depois `dist/` perto do executável ou do diretório atual.
fn find_dist(app: &AppHandle) -> PathBuf {
    if let Ok(p) = std::env::var("DIST_DIR") {
        return PathBuf::from(p);
    }
    let mut candidates: Vec<PathBuf> = vec![];
    if let Ok(r) = app.path().resource_dir() {
        candidates.push(r.join("dist"));
    }
    if let Ok(exe) = std::env::current_exe() {
        candidates.extend(exe.ancestors().skip(1).take(6).map(|d| d.join("dist")));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.extend(cwd.ancestors().take(4).map(|d| d.join("dist")));
    }
    candidates.into_iter().find(|p| p.join("index.html").exists()).unwrap_or_else(|| PathBuf::from("dist"))
}

fn setup(app: &AppHandle) -> anyhow::Result<()> {
    // Pasta de dados igual à do Electron (userData = <config>/WhatsApp Inbox): quem atualiza mantém contas e conversas.
    let user_data = std::env::var("INBOX_USER_DATA").map(PathBuf::from).or_else(|_| app.path().config_dir().map(|d| d.join(PRODUCT)))?;
    std::fs::create_dir_all(&user_data)?;
    // A pasta é de um app por vez (este ou o nativo): dois conectados com a mesma sessão se derrubam. Quem chega
    // depois avisa e sai, antes de abrir banco, servidor ou WhatsApp.
    let mut tentativa = TravaDePasta::tenta(&user_data);
    // O app que se reinicia sozinho abre o novo antes de o antigo soltar a pasta: espera até 2 s antes de avisar.
    for _ in 0..20 {
        if !matches!(tentativa, Err(FalhaDeTrava::JaAberto)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        tentativa = TravaDePasta::tenta(&user_data);
    }
    let pasta = match tentativa {
        Ok(trava) => Some(trava),
        Err(FalhaDeTrava::JaAberto) => {
            let app = app.clone();
            std::thread::spawn(move || {
                app.dialog().message(format!("{}.\n\n{}", trava::JA_ABERTO, trava::JA_ABERTO_DETALHE)).title(PRODUCT).kind(MessageDialogKind::Warning).blocking_show();
                app.exit(0);
            });
            return Ok(());
        }
        // Sem conseguir criar o arquivo de trava o app abre como sempre abriu.
        Err(e) => {
            eprintln!("{e}");
            None
        }
    };
    let registry = accounts::load(&user_data).map_err(|e| anyhow::anyhow!("Não foi possível ler as contas. {e}"))?;
    let hidden = std::env::args().any(|a| a == "--hidden");
    let lock = AppLock::open(user_data.join(lock::FILE), platform::sleep_aware_clock());
    let c = Arc::new(Ctx {
        user_data: user_data.clone(),
        dist: find_dist(app),
        hidden,
        wa_disabled: std::env::var("WA_DISABLED").as_deref() == Ok("1"),
        _pasta: pasta,
        registry: Mutex::new(registry.clone()),
        lock,
        chat_lock: ChatLock::open(user_data.join(chat_lock::FILE), platform::sleep_aware_clock()),
        mcp_write: Mutex::new(()),
        camera: inbox_server::camera::Preview::new(Arc::new(inbox_camera::DeviceCamera), inbox_server::camera::PREVIEW_LIMIT, inbox_server::camera::PREVIEW_IDLE),
        insts: Mutex::new(HashMap::new()),
        counter: Mutex::new(UnreadCounter::default()),
        toasts: Mutex::new(HashMap::new()),
        call_toasts: Mutex::new(HashMap::new()),
        pending_link: Mutex::new(None),
        early_link: Mutex::new(None),
        links_ready: AtomicBool::new(false),
        quitting: AtomicBool::new(false),
        tray_hint: AtomicBool::new(false),
        badge_draw: AtomicU64::new(0),
        updates: OnceLock::new(),
        float: Default::default(),
    });
    app.manage(c.clone());
    let app2 = app.clone();
    app.on_menu_event(move |_, event| on_menu(&app2, event.id().as_ref()));
    create_window(app)?;
    // A janela aparece já, com "Abrindo…"; banco, servidor e página sobem por trás dela.
    if !hidden {
        show_window(app);
        opening::step("janela");
    }
    create_tray(app)?;
    #[cfg(windows)]
    std::thread::spawn(move || register_platform(&c));
    watch_resume(app.clone());
    let app = app.clone();
    // Contas sobem em tarefas do runtime: nada bloqueia o laço de eventos da janela.
    tauri::async_runtime::spawn(async move {
        let handles: Vec<_> = registry.accounts.iter().cloned().map(|a| tauri::async_runtime::spawn(start_instance(app.clone(), a))).collect();
        for h in handles {
            let _ = h.await;
        }
        let c = ctx(&app);
        if !c.insts.lock().unwrap().values().any(|i| i.running.is_some()) {
            let first = c.insts.lock().unwrap().values().next().and_then(|i| i.error.clone()).unwrap_or_default();
            app.dialog().message(format!("Não foi possível iniciar o app.\n\n{first}")).title(PRODUCT).kind(MessageDialogKind::Error).blocking_show();
            app.exit(1);
            return;
        }
        let active = active_id(&c);
        // A janela já está na tela desde o começo. Quem a fechou ou foi para outro programa enquanto o app
        // abria não a recebe de volta na frente.
        if app.get_window("main").is_some_and(|w| w.is_focused().unwrap_or(false)) {
            activate(&app, &active);
        } else {
            select(&app, &active);
        }
        // Primeira abertura depois de atualizar: "Atualizado para vX" e fim do popup do instalador.
        splash::after_start(&app, &c.user_data, VERSION, c.hidden);
        // App aberto por um link (não estava rodando), ou link que chegou enquanto as contas subiam
        // (o mais recente vale): abre a conversa já na primeira janela.
        let args: Vec<String> = std::env::args().collect();
        let early = {
            let mut early = c.early_link.lock().unwrap();
            c.links_ready.store(true, Ordering::SeqCst);
            early.take()
        };
        if let Some(link) = early.or_else(|| walink::from_argv(&args)) {
            open_link(&app, link);
        }
        let (a1, a2) = (app.clone(), app.clone());
        let u = updates::Updates::new(
            VERSION.into(),
            !cfg!(debug_assertions),
            &c.user_data.join("logs"),
            Box::new(move |state| emit_all(&a1, "update:state", state)),
            Box::new(move |path, version| apply_update(&a2, path, version)),
        );
        let _ = c.updates.set(u.clone());
        u.spawn_loop();
    });
    Ok(())
}

/// Volta da suspensão (o `powerMonitor.on("resume")` do Electron): cada conta reconecta já, sem esperar
/// o WhatsApp notar sozinho a conexão morta. Uma thread lê a cada 5 s dois relógios, um que conta o sono
/// e outro que não (`platform::sleep_clocks`); a diferença crescer é a suspensão. A hora de parede fica
/// de fora de propósito: NTP ou mudança manual da hora daria falso positivo e reconectaria tudo. Vale
/// igual no Windows (S3 e Modern Standby) e no Linux, sem depender de mensagem de energia na janela.
fn watch_resume(app: AppHandle) {
    let Some(mut last) = platform::sleep_clocks() else { return };
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(policy::RESUME_TICK_MS));
        let Some(now) = platform::sleep_clocks() else { continue };
        if policy::slept(last, now) {
            let states: Vec<Shared> = ctx(&app).insts.lock().unwrap().values().filter_map(|i| i.state.clone()).collect();
            for state in states {
                state.wa.wake(None); // None = "O computador voltou da suspensão." no diagnóstico
            }
        }
        last = now;
    });
}

fn main() {
    opening::start();
    // O Claude Code abre este executável com `mcp`: servidor MCP (stdio), sem janela nem servidor HTTP.
    if std::env::args().nth(1).as_deref() == Some(inbox_server::mcp::MCP_ARG) {
        std::process::exit(if inbox_server::mcp_server::run_stdio().is_ok() { 0 } else { 1 });
    }
    let context = tauri::generate_context!();
    // Linux, durante a atualização: processo à parte só com o popup, sem instância única nem contas.
    if std::env::args().nth(1).as_deref() == Some(splash::POPUP_ARG) {
        let app = tauri::Builder::default()
            .setup(|app| {
                splash::run_popup(app.handle());
                Ok(())
            })
            .build(context)
            .expect("falha ao abrir o popup");
        return app.run(|_, _| {});
    }
    let builder = tauri::Builder::default()
        // Instância única: abrir de novo (ou por um link) traz a janela existente para a frente.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // Sem contexto, este processo só está mostrando "O Inbox já está aberto" e vai sair.
            if app.try_state::<Arc<Ctx>>().is_none() {
                return;
            }
            if let Some(link) = walink::from_argv(&argv) {
                let c = ctx(app);
                let mut early = c.early_link.lock().unwrap();
                if c.links_ready.load(Ordering::SeqCst) {
                    drop(early);
                    return open_link(app, link);
                }
                *early = Some(link);
            }
            show_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        // Sem o script de cliques do plugin: ele cancelava todo link target=_blank e chamava
        // plugin:opener|open_url, que as páginas das contas (origem remota) não têm permissão de usar,
        // e o clique não fazia nada. A ponte (bridge.js → app:open-url) trata esses cliques.
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        // Posição, tamanho e maximizado voltam como estavam (inclusive depois de atualizar). Sem VISIBLE:
        // quem decide se a janela aparece ao abrir continua sendo o app (início com o Windows abre na bandeja).
        // Só a janela principal: as do popup de atualização têm rótulo novo a cada vez e acumulariam no arquivo.
        .plugin(tauri_plugin_window_state::Builder::default().with_state_flags(window_state_flags()).with_filter(|label| label == "main").build())
        .invoke_handler(tauri::generate_handler![bridge])
        .setup(|app| setup(app.handle()).map_err(Into::into));
    let app = builder.build(context).expect("falha ao iniciar o app");
    app.run(|app, event| {
        // Sem janela visível o app continua na bandeja; só "Sair" (ou a atualização) encerra.
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() && !app.try_state::<Arc<Ctx>>().is_some_and(|c| c.quitting.load(Ordering::SeqCst)) {
                api.prevent_exit();
            }
        }
    });
}

#[cfg(test)]
mod call_toast_tests {
    use super::call_toast_wanted as wanted;

    #[test]
    fn janela_na_frente_nao_mostra() {
        assert!(!wanted("ringing", "in", true, false, true, true));
    }

    #[test]
    fn oculta_minimizada_ou_sem_foco_mostra() {
        assert!(wanted("ringing", "in", false, false, false, true)); // na bandeja
        assert!(wanted("ringing", "in", true, true, false, true)); // minimizada
        assert!(wanted("ringing", "in", true, false, false, true)); // sem foco
        assert!(wanted("ringing", "in", true, false, true, false)); // outra conta na frente
    }

    #[test]
    fn so_toca_de_entrada() {
        assert!(!wanted("ringing", "out", false, false, false, true));
        assert!(!wanted("calling", "in", false, false, false, true));
        assert!(!wanted("active", "in", false, false, false, true));
        assert!(!wanted("ended", "in", false, false, false, true));
    }
}
