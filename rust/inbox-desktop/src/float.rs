//! Janela flutuante do vídeo: aparece sempre por cima quando o Inbox perde o foco numa chamada de vídeo e
//! fecha quando ele volta. A página é a do servidor local da conta em chamada (`/?janela=video`); a regra
//! está em `float_rule.rs`.
//!
//! Tudo roda fora da thread da janela (`sync_soon`): as consultas e a criação esperam por ela, então ela
//! nunca pode travar em `FloatWindow`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use inbox_core::calls::CallPhase;
use tauri::webview::NewWindowResponse;
use tauri::window::{Color, Monitor};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::float_rule::{self, CAMERA_OFF_LIMIT, Line, Screen, Step};

const SIZE: (f64, f64) = (320.0, 220.0);
/// Rótulo das janelas; `capabilities/video.json` usa o mesmo começo.
pub const LABEL: &str = "video-";
/// Passar o foco de uma área para outra da mesma janela avisa "perdeu" e "ganhou" em seguida: espera assentar.
pub const SETTLE: Duration = Duration::from_millis(250);

struct Open {
    label: String,
    account: String,
    call: String,
}

#[derive(Default)]
struct State {
    open: Option<Open>,
    dismissed: Option<String>,
    /// Desde quando a câmera do contato está desligada, por conta: (chamada, instante).
    camera_off: HashMap<String, (String, Instant)>,
    serial: u64,
    /// Onde a pessoa deixou a janela nesta execução.
    spot: Option<(f64, f64)>,
    /// Área de trabalho da tela do Inbox: minimizado, ele já não diz em qual está.
    area: Option<(f64, f64, f64, f64)>,
}

#[derive(Default)]
pub struct FloatWindow(Mutex<State>);

/// Confere o estado daqui a `delay`, fora da thread da janela.
pub fn sync_soon(app: &AppHandle, delay: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        let _ = tauri::async_runtime::spawn_blocking(move || sync(&app)).await;
    });
}

/// Área de trabalho em pixels lógicos.
fn work_area(m: &Monitor) -> (f64, f64, f64, f64) {
    let s = m.scale_factor();
    let (p, z) = (m.work_area().position.to_logical::<f64>(s), m.work_area().size.to_logical::<f64>(s));
    (p.x, p.y, z.width, z.height)
}

fn sync(app: &AppHandle) {
    let c = crate::ctx(app);
    let mut st = c.float.0.lock().unwrap();
    // Sumiu sem ser por aqui (Alt+F4, falha do WebView): vale como fechada pela pessoa.
    if st.open.as_ref().is_some_and(|o| app.get_webview_window(&o.label).is_none()) {
        st.dismissed = st.open.take().map(|o| o.call);
    }
    let Some(main) = app.get_window("main") else { return };
    let visible = main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false);
    let focused = visible && main.is_focused().unwrap_or(false);
    if focused {
        st.dismissed = None;
    }
    if let Some(m) = main.current_monitor().ok().flatten().filter(|_| visible) {
        st.area = Some(work_area(&m));
    }

    let accounts: Vec<(String, inbox_server::app::Shared, String)> =
        c.insts.lock().unwrap().iter().filter_map(|(id, i)| Some((id.clone(), i.state.clone()?, i.origin.clone()?))).collect();
    let mut lines = Vec::new();
    for (account, state, _) in &accounts {
        let Some(call) = state.wa.current_call() else {
            st.camera_off.remove(account);
            continue;
        };
        let camera_off = if call.peer_camera_off {
            let since = st.camera_off.entry(account.clone()).or_insert_with(|| (call.id.clone(), Instant::now()));
            if since.0 != call.id {
                *since = (call.id.clone(), Instant::now());
            }
            let off = since.1.elapsed();
            // O prazo vence sem nenhum evento: agenda a conferência.
            if off < CAMERA_OFF_LIMIT {
                sync_soon(app, CAMERA_OFF_LIMIT - off + SETTLE);
            }
            Some(off)
        } else {
            st.camera_off.remove(account);
            None
        };
        lines.push(Line {
            account: account.clone(),
            connected: call.state == CallPhase::Active,
            video: call.video,
            camera_off,
            enabled: state.store.video_calls(),
            hidden: state.call_video_hidden(),
            call: call.id,
        });
    }

    let active = crate::active_id(&c);
    let open = st.open.as_ref().map(|o| (o.account.clone(), o.call.clone()));
    let open = open.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
    let screen = Screen {
        inbox_focused: focused,
        app_locked: c.lock.locked() || c.quitting.load(std::sync::atomic::Ordering::SeqCst),
        open,
        dismissed: st.dismissed.as_deref(),
        active_account: &active,
    };
    let wanted = float_rule::wanted(&lines, screen);
    let step = float_rule::step(open, wanted);
    let wanted = wanted.cloned();
    if matches!(step, Step::Close | Step::Replace) {
        close(app, &mut st);
    }
    let (true, Some(line)) = (matches!(step, Step::Open | Step::Replace), wanted) else { return };
    let Some(origin) = accounts.iter().find(|a| a.0 == line.account).map(|a| a.2.clone()) else { return };
    st.serial += 1;
    let label = format!("{LABEL}{}", st.serial);
    let area = st.area.or_else(|| app.primary_monitor().ok().flatten().map(|m| work_area(&m)));
    let (x, y) = float_rule::place(area.unwrap_or((0.0, 0.0, 1280.0, 720.0)), SIZE, st.spot);
    match build(app, &label, &origin, (x, y)) {
        Ok(()) => st.open = Some(Open { label, account: line.account, call: line.call }),
        Err(e) => {
            eprintln!("Falha ao abrir a janela flutuante do vídeo: {e}");
            // Sem tentar de novo a cada evento da mesma chamada.
            st.dismissed = Some(line.call);
        }
    }
}

fn build(app: &AppHandle, label: &str, origin: &str, (x, y): (f64, f64)) -> anyhow::Result<()> {
    let url: url::Url = format!("{origin}/?janela=video").parse()?;
    let port = url.port();
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        // Sem o nome do contato: o título aparece em listas de janelas do sistema.
        .title("Chamada de vídeo")
        .inner_size(SIZE.0, SIZE.1)
        .position(x, y)
        .decorations(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .skip_taskbar(true)
        // Wayland não atende: a janela abre e pode ficar atrás.
        .always_on_top(true)
        // Nunca `set_focus` nela: roubar o foco atrapalharia o programa em que a pessoa está.
        .focused(false)
        .background_color(Color(0x0b, 0x12, 0x20, 255))
        .initialization_script(crate::BRIDGE)
        .on_navigation(move |u| crate::nav_allowed(u, port))
        .on_new_window(|_, _| NewWindowResponse::Deny);
    // Mesmos argumentos das outras páginas: o WebView2 recusa janelas com argumentos diferentes.
    let builder = match crate::devtools_args() {
        Some(args) => builder.additional_browser_args(&args),
        None => builder,
    };
    builder.build()?;
    Ok(())
}

fn close(app: &AppHandle, st: &mut State) {
    let Some(open) = st.open.take() else { return };
    let Some(w) = app.get_webview_window(&open.label) else { return };
    if let (Ok(p), Ok(s)) = (w.outer_position(), w.scale_factor()) {
        let p = p.to_logical::<f64>(s);
        st.spot = Some((p.x, p.y));
    }
    let _ = w.destroy();
}

/// Conta da chamada que a flutuante `label` mostra; `None` se ela já não é a aberta.
pub fn account(app: &AppHandle, label: &str) -> Option<String> {
    let c = crate::ctx(app);
    let st = c.float.0.lock().unwrap();
    st.open.as_ref().filter(|o| o.label == label).map(|o| o.account.clone())
}

/// A página pediu para fechar (ou a pessoa voltou): a mesma chamada não a reabre até o Inbox ganhar o foco.
pub fn dismiss(app: &AppHandle, label: &str) {
    let c = crate::ctx(app);
    let mut st = c.float.0.lock().unwrap();
    if st.open.as_ref().is_some_and(|o| o.label == label) {
        st.dismissed = st.open.as_ref().map(|o| o.call.clone());
        close(app, &mut st);
    }
}
