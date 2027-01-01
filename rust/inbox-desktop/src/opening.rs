//! Abertura: a janela aparece antes de o banco e o WebView2 ficarem prontos, com o ícone e "Abrindo…"
//! desenhados pelo próprio Windows (GDI), e `logs/abertura.log` guarda quanto cada etapa levou.
//!
//! O aviso é uma janela filha por cima das páginas, não uma página: criar o primeiro WebView2 leva de 1 a 3 s.
//! Enquanto isso o wry segue atendendo as mensagens do Windows, então o aviso continua sendo repintado.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Tema usado na última abertura ("dark" ou "light"): as preferências ficam no banco, que ainda não abriu.
const THEME_FILE: &str = "tema-janela.txt";
/// Aberturas guardadas no log.
const LOG_LINES: usize = 50;

static START: OnceLock<Instant> = OnceLock::new();
static STEPS: Mutex<Vec<(&'static str, u128)>> = Mutex::new(Vec::new());

/// Primeira linha do `main`: os tempos do log contam daqui.
pub fn start() {
    START.get_or_init(Instant::now);
}

/// Anota a etapa; só a primeira vez de cada uma conta (com várias contas, a primeira que ficou pronta).
pub fn step(name: &'static str) {
    let Some(start) = START.get() else { return };
    let mut steps = STEPS.lock().unwrap();
    if !steps.iter().any(|(n, _)| *n == name) {
        steps.push((name, start.elapsed().as_millis()));
    }
}

/// Grava a linha desta abertura, uma vez por execução. Nunca derruba o app.
pub fn write_log(dir: &Path, version: &str) {
    static WRITTEN: AtomicBool = AtomicBool::new(false);
    if WRITTEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let steps: Vec<String> = STEPS.lock().unwrap().iter().map(|(n, ms)| format!("{n}={ms}ms")).collect();
    let file = dir.join("abertura.log");
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&file, log_with(&old, &format!("{} v{version} {}", inbox_core::js::now_ms() as u64, steps.join(" "))));
}

fn log_with(old: &str, line: &str) -> String {
    let lines: Vec<&str> = old.lines().chain([line]).collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n") + "\n"
}

fn theme_file(user_data: &Path) -> PathBuf {
    user_data.join(THEME_FILE)
}

pub fn saved_theme(user_data: &Path) -> Option<tauri::Theme> {
    parse_theme(std::fs::read_to_string(theme_file(user_data)).ok()?.trim())
}

/// `None` = acompanhar o sistema.
pub fn parse_theme(name: &str) -> Option<tauri::Theme> {
    match name {
        "dark" => Some(tauri::Theme::Dark),
        "light" => Some(tauri::Theme::Light),
        _ => None,
    }
}

pub fn save_theme(user_data: &Path, name: &str) {
    let file = theme_file(user_data);
    if std::fs::read_to_string(&file).ok().as_deref() != Some(name) {
        let _ = std::fs::write(file, name);
    }
}

#[cfg(windows)]
pub use native::{cover, fit, uncover};

#[cfg(not(windows))]
pub fn cover(_: &tauri::Window) {}
#[cfg(not(windows))]
pub fn fit(_: &tauri::AppHandle) {}
#[cfg(not(windows))]
pub fn uncover(_: &tauri::AppHandle) {}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    use tauri::Manager;

    /// Janela do aviso (0 = não há). Criada, mexida e destruída só na thread da janela.
    static COVER: AtomicIsize = AtomicIsize::new(0);
    static DARK: AtomicBool = AtomicBool::new(false);

    /// Ícone do app dentro do executável (número que o tauri-build usa).
    const ICON_ID: usize = 32512;

    /// Cores de `ui/app.css` (`--bt-color-canvas` e texto secundário), em 0xBBGGRR.
    fn colors() -> (COLORREF, COLORREF) {
        if DARK.load(Ordering::Relaxed) { (COLORREF(0x20120b), COLORREF(0xbaa698)) } else { (COLORREF(0xf0f0f0), COLORREF(0x695547)) }
    }

    fn current() -> Option<HWND> {
        let h = COVER.load(Ordering::SeqCst);
        (h != 0).then_some(HWND(h as *mut c_void))
    }

    fn client(h: HWND) -> RECT {
        let mut r = RECT::default();
        // SAFETY: só escreve no RECT local; janela inválida devolve erro e ele fica zerado.
        let _ = unsafe { GetClientRect(h, &mut r) };
        r
    }

    /// Cobre a janela com o aviso. Chamar na thread da janela, antes de mostrá-la.
    pub fn cover(window: &tauri::Window) {
        let Ok(parent) = window.hwnd().map(|h| HWND(h.0)) else { return };
        DARK.store(window.theme().is_ok_and(|t| t == tauri::Theme::Dark), Ordering::Relaxed);
        let class = w!("WhatsAppInboxAbrindo");
        let r = client(parent);
        // SAFETY: classe e janela deste processo; `paint` é um procedimento de janela válido por todo o programa.
        unsafe {
            let Ok(module) = GetModuleHandleW(PCWSTR::null()) else { return };
            let instance = HINSTANCE(module.0);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
            if let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Abrindo…"), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, r.right, r.bottom, Some(parent), None, Some(instance), None) {
                COVER.store(h.0 as isize, Ordering::SeqCst);
            }
        }
    }

    /// Acompanha o tamanho da janela, fica por cima das páginas recém-criadas e pinta já.
    pub fn fit(app: &tauri::AppHandle) {
        if current().is_none() {
            return;
        }
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let (Some(h), Some(Ok(parent))) = (current(), a.get_window("main").map(|w| w.hwnd())) else { return };
            let r = client(HWND(parent.0));
            // SAFETY: `h` é a janela criada em `cover` e ainda não destruída (mesma thread).
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, r.right, r.bottom, SWP_NOACTIVATE);
                let _ = InvalidateRect(Some(h), None, false);
                let _ = UpdateWindow(h);
            }
        });
    }

    /// A página carregou: tira o aviso.
    pub fn uncover(app: &tauri::AppHandle) {
        let _ = app.run_on_main_thread(|| {
            let h = COVER.swap(0, Ordering::SeqCst);
            if h != 0 {
                // SAFETY: a thread da janela é a dona e o `swap` garante uma destruição só.
                let _ = unsafe { DestroyWindow(HWND(h as *mut c_void)) };
            }
        });
    }

    unsafe extern "system" fn procedure(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                // SAFETY: chamado pelo Windows com a própria janela, dentro de um WM_PAINT.
                unsafe { paint(h) };
                LRESULT(0)
            }
            // SAFETY: repassa a mensagem como veio.
            _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
        }
    }

    unsafe fn paint(h: HWND) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let r = client(h);
            let (back, text) = colors();
            let brush = CreateSolidBrush(back);
            FillRect(dc, &r, brush);
            let _ = DeleteObject(brush.into());

            let px = |v: i32| v * GetDpiForWindow(h).max(96) as i32 / 96;
            let (icon, gap, line) = (px(56), px(16), px(24));
            let top = (r.bottom - icon - gap - line) / 2;
            if let Ok(module) = GetModuleHandleW(PCWSTR::null())
                && let Ok(image) = LoadImageW(Some(HINSTANCE(module.0)), PCWSTR(ICON_ID as *const u16), IMAGE_ICON, icon, icon, LR_DEFAULTCOLOR)
            {
                let image = HICON(image.0);
                let _ = DrawIconEx(dc, (r.right - icon) / 2, top, image, icon, icon, 0, None, DI_NORMAL);
                let _ = DestroyIcon(image);
            }
            let font = CreateFontW(-px(15), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
            let old = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, text);
            let mut label: Vec<u16> = "Abrindo…".encode_utf16().collect();
            let mut area = RECT { top: top + icon + gap, bottom: top + icon + gap + line, ..r };
            DrawTextW(dc, &mut label, &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            let _ = EndPaint(h, &ps);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_guarda_so_as_ultimas_aberturas() {
        let mut log = String::new();
        for i in 0..LOG_LINES + 5 {
            log = log_with(&log, &format!("abertura {i}"));
        }
        assert_eq!(log.lines().count(), LOG_LINES);
        assert_eq!(log.lines().next(), Some("abertura 5"));
        assert_eq!(log.lines().last(), Some("abertura 54"));
    }

    #[test]
    fn tema_salvo_volta_na_proxima_abertura() {
        let dir = std::env::temp_dir().join(format!("inbox-tema-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(saved_theme(&dir), None);
        save_theme(&dir, "dark");
        assert_eq!(saved_theme(&dir), Some(tauri::Theme::Dark));
        save_theme(&dir, "system");
        assert_eq!(saved_theme(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
