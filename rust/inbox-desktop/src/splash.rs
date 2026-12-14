//! Popup animado da atualização (web/splash.html, o mesmo do Electron) e a passagem de vez ao
//! installer/splash.ps1 no Windows (porte de `desktop/splash.ts`).
//!
//! 1. Ao instalar uma versão: o app mostra o popup enquanto encerra as contas; no Windows, antes de
//!    fechar, passa a vez ao splash.ps1 (num powershell oculto, fora do job que mata o instalador).
//!    No Linux, passa a vez ao próprio AppImage novo aberto em modo popup (`POPUP_ARG`), que fica na
//!    tela até o app novo abrir.
//! 2. Na primeira abertura da versão nova: "Atualizado para vX" por 2,6 s e o sinal "pronto".

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const W: f64 = 440.0;
const H: f64 = 264.0;

/// Pasta dos sinais trocados com o splash.ps1 (a mesma que o customInit do installer.nsh usa).
fn signals() -> PathBuf {
    std::env::temp_dir().join("whatsapp-inbox-splash")
}

/// Argumento do processo à parte que mostra o popup no Linux enquanto o app troca de versão.
pub const POPUP_ARG: &str = "--popup-atualizacao";

fn open(app: &AppHandle, query: &str) -> Option<tauri::WebviewWindow> {
    builder(app, query).build().ok()
}

fn builder<'a>(app: &'a AppHandle, query: &str) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let (x, y) = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| {
            let s = m.scale_factor();
            let (p, z) = (m.work_area().position.to_logical::<f64>(s), m.work_area().size.to_logical::<f64>(s));
            (p.x + (z.width - W) / 2.0, p.y + (z.height - H) / 2.0)
        })
        .unwrap_or((100.0, 100.0));
    let label = format!("splash-{}", crate::now_ms());
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("splash.html?{query}").into()))
        .title("WhatsApp Inbox")
        .inner_size(W, H)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(false)
        .focused(false)
}

/// Popup "Atualizando" enquanto o app se prepara para instalar. É cortesia: nunca impede a atualização.
pub fn show_updating(app: &AppHandle) {
    let _ = open(app, "modo=atualizando");
}

/// Windows: inicia o popup do instalador e espera ele aparecer (até 20 s). Devolve se apareceu;
/// se não, o instalador mostra a própria janela de progresso.
pub fn hand_off_to_installer(app: &AppHandle, log: &dyn Fn(&str)) -> bool {
    if !cfg!(windows) || cfg!(debug_assertions) {
        return false;
    }
    let Ok(res) = app.path().resource_dir() else { return false };
    let source = plain_path(&res.join("splash"));
    let dir = signals();
    let shown = dir.join("exibindo");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::remove_file(&shown);
    // Roda a partir de uma cópia no TEMP (como o instalador do Electron): o PowerShell leva segundos
    // para subir, e nesse meio-tempo o instalador já troca a pasta do app.
    for file in ["splash.ps1", "splash.gif"] {
        if let Err(e) = std::fs::copy(source.join(file), dir.join(file)) {
            log(&format!("Popup do instalador: não copiou {file}: {e}"));
            return false;
        }
    }
    let script = dir.join("splash.ps1");
    // Literal do PowerShell; no -ArgumentList vai entre aspas duplas, que o Start-Process não põe.
    let literal = |v: &str| format!("'{}'", v.replace('\'', "''"));
    let argument = |v: &str| literal(&format!("\"{v}\""));
    let (s, d) = (script.to_string_lossy().to_string(), dir.to_string_lossy().to_string());
    // Um powershell comum (console oculto) só lança o popup por Start-Process, que cria o neto fora
    // do job do app, e sai: sem isso o popup morreria junto com o app ao fechar para instalar.
    let launcher = format!(
        "Start-Process -FilePath 'powershell.exe' -WindowStyle Hidden -WorkingDirectory {} -ArgumentList '-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File',{},'-Pasta',{}",
        literal(&d),
        argument(&s),
        argument(&d)
    );
    let utf16: Vec<u8> = launcher.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded]).current_dir(&dir);
    if let Err(e) = crate::platform::hidden(&mut cmd).spawn() {
        log(&format!("Popup do instalador não iniciou: {e}"));
        return false;
    }
    // Até 20 s: o popup do próprio app cobre a espera, e no CI o PowerShell levou mais de 6 s para subir.
    for _ in 0..200 {
        if shown.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    log("Popup do instalador não apareceu em 20 s.");
    false
}

/// Tira o prefixo verbatim `\\?\` do caminho de recursos do Tauri. Com ele, o `$PSScriptRoot` do
/// splash.ps1 fica `\\?\C:\...`, o `Join-Path` do PowerShell 5.1 falha ("drive" nulo) e o popup morria
/// antes de aparecer (medido no Windows em 08/12/2026). Caminho de rede (`\\?\UNC\...`) fica como está.
fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// Processo do modo popup (Linux): só a janela "Atualizando". Grava "exibindo" quando a página carrega
/// e sai com o sinal "pronto" do app novo, em 2 minutos ou com um clique (o último fecha o processo).
pub fn run_popup(app: &AppHandle) {
    let dir = signals();
    let shown = dir.join("exibindo");
    // Pasta própria do WebKit: não disputa a do app, que roda ao mesmo tempo.
    let win = builder(app, "modo=atualizando").data_directory(dir.join("webview")).on_page_load(move |_, payload| {
        if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
            let _ = std::fs::write(&shown, crate::now_ms().to_string());
        }
    });
    if win.build().is_err() {
        return app.exit(1);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) && !dir.join("pronto").exists() {
            std::thread::sleep(Duration::from_millis(200));
        }
        app.exit(0);
    });
}

#[cfg_attr(windows, allow(dead_code))]
/// Linux: abre o AppImage novo em modo popup e espera ele aparecer (até 6 s), para a tela não ficar
/// vazia entre o app velho fechar e o novo abrir. Devolve se apareceu.
pub fn hand_off_to_popup(app_image: &Path, log: &dyn Fn(&str)) -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let dir = signals();
    let shown = dir.join("exibindo");
    let _ = std::fs::create_dir_all(&dir);
    // Sinais velhos (de outra atualização) não valem para esta.
    let _ = std::fs::remove_file(&shown);
    let _ = std::fs::remove_file(dir.join("pronto"));
    if let Err(e) = std::process::Command::new(app_image).arg(POPUP_ARG).spawn() {
        log(&format!("Popup da atualização não iniciou: {e}"));
        return false;
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        if shown.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    log("Popup da atualização não apareceu em 6 s.");
    false
}

fn signal_ready() {
    let dir = signals();
    let _ = std::fs::create_dir_all(&dir);
    // O popup do instalador some sozinho em 2 minutos se isto falhar.
    let _ = std::fs::write(dir.join("pronto"), crate::now_ms().to_string());
}

/// Na abertura: avisa o popup do instalador que o app abriu e, se a versão mudou desde a última
/// abertura, mostra "Atualizado para vX". Não aparece ao iniciar escondido (com o Windows).
pub fn after_start(app: &AppHandle, user_data: &Path, version: &str, hidden: bool) {
    let file = user_data.join("versao-aberta.txt");
    let previous = std::fs::read_to_string(&file).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let _ = std::fs::write(&file, version);
    if cfg!(debug_assertions) || hidden || previous.as_deref().is_none_or(|p| p == version) {
        return signal_ready();
    }
    let Some(win) = open(app, &format!("modo=atualizado&versao={version}")) else { return signal_ready() };
    // O popup novo cobre o do instalador antes de ele sumir: a troca não pisca.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        signal_ready();
        std::thread::sleep(Duration::from_millis(2000));
        let _ = win.close();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_path_tira_so_o_prefixo_verbatim_de_unidade() {
        assert_eq!(plain_path(Path::new(r"\\?\C:\App\splash\splash.ps1")), PathBuf::from(r"C:\App\splash\splash.ps1"));
        assert_eq!(plain_path(Path::new(r"C:\App\splash.ps1")), PathBuf::from(r"C:\App\splash.ps1"));
        assert_eq!(plain_path(Path::new(r"\\?\UNC\srv\x.ps1")), PathBuf::from(r"\\?\UNC\srv\x.ps1"));
    }
}
