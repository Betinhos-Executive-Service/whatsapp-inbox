//! Arquivos e imagem na área de transferência do sistema (porte de `desktop/clipboard-files.ts`).
//! Windows: CF_HDROP e texto direto pela API (clipboard-win), sem processo ajudante.
//! Linux: text/uri-list pelo wl-copy (Wayland) ou xclip (X11).

use std::path::PathBuf;

use anyhow::Result;
#[cfg(not(windows))]
use anyhow::bail;

/// Põe a imagem (PNG ou JPEG) pelo sistema; false se o formato não é suportado (WebP: a página converte).
pub fn copy_image(path: &PathBuf) -> Result<bool> {
    let bytes = crate::files::read_all(path)?;
    let Ok(img) = image::load_from_memory(&bytes) else { return Ok(false) };
    let rgba = img.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_image(arboard::ImageData { width, height, bytes: rgba.into_raw().into() }))
        .map_err(|e| anyhow::anyhow!("Não foi possível copiar a imagem. {e}"))?;
    Ok(true)
}

#[cfg(not(windows))]
pub fn copy_files(paths: &[PathBuf], _text: &str) -> Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let (cmd, args): (&str, &[&str]) = if wayland { ("wl-copy", &["--type", "text/uri-list"]) } else { ("xclip", &["-selection", "clipboard", "-t", "text/uri-list"]) };
    let mut child = match Command::new(cmd).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!("Para copiar arquivo no Linux, instale o {cmd}."),
        Err(e) => return Err(e.into()),
    };
    let list: String = paths.iter().map(|p| format!("file://{}\r\n", p.to_string_lossy().replace(' ', "%20"))).collect();
    child.stdin.take().unwrap().write_all(list.as_bytes())?;
    // xclip/wl-copy ficam servindo a seleção em segundo plano: não espera o fim, só a falha imediata.
    std::thread::sleep(std::time::Duration::from_millis(150));
    if let Some(status) = child.try_wait()? {
        if !status.success() {
            bail!("Não foi possível copiar o arquivo.");
        }
    }
    Ok(())
}

/// Lista de arquivos (CF_HDROP) e, se houver, a legenda como texto, numa só abertura da área de transferência.
#[cfg(windows)]
pub fn copy_files(paths: &[PathBuf], text: &str) -> Result<()> {
    use clipboard_win::{Clipboard, options::NoClear, raw};
    let strings: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let fail = |e: clipboard_win::ErrorCode| anyhow::anyhow!("Não foi possível copiar o arquivo. {e}");
    // Outro app pode estar com a área de transferência aberta: tenta por ~1 s (5 ms entre tentativas).
    let _open = Clipboard::new_attempts(200).map_err(fail)?;
    raw::empty().map_err(fail)?;
    raw::set_file_list_with(&strings, NoClear).map_err(fail)?;
    if !text.is_empty() {
        raw::set_string_with(text, NoClear).map_err(fail)?;
    }
    Ok(())
}
