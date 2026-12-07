//! Arquivos e imagem na área de transferência do sistema (porte de `desktop/clipboard-files.ts`).
//! Windows: um PowerShell oculto fica aberto entre as cópias (abrir um a cada cópia custava ~1 s).
//! Linux: text/uri-list pelo wl-copy (Wayland) ou xclip (X11).

use std::path::PathBuf;

use anyhow::{Result, bail};

/// Só ASCII na linha de pedido: a entrada do PowerShell não é UTF-8, então acento vai como \uXXXX.
#[cfg_attr(not(windows), allow(dead_code))] // só o ajudante do Windows usa; o teste vale em qualquer sistema
pub fn request_line(paths: &[String], text: &str) -> String {
    let json = serde_json::json!({ "paths": paths, "text": text }).to_string();
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if (c as u32) >= 0x7f {
            let mut buf = [0u16; 2];
            for u in c.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{:04x}", u));
            }
        } else {
            out.push(c);
        }
    }
    out
}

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

#[cfg(not(windows))]
pub fn warm() {}

#[cfg(windows)]
mod win {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{LazyLock, Mutex};
    use std::time::Duration;

    use anyhow::{Result, bail};

    /// Lê um pedido por linha (JSON só com ASCII) e responde "ok" ou "err motivo". Sem aspas duplas: vai como argumento.
    const SCRIPT: &str = "$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.Encoding]::UTF8;Add-Type -AssemblyName System.Windows.Forms;[Console]::Out.WriteLine('ready');while($null -ne ($line=[Console]::In.ReadLine())){try{$r=$line|ConvertFrom-Json;$d=New-Object System.Windows.Forms.DataObject;$l=New-Object System.Collections.Specialized.StringCollection;foreach($p in $r.paths){[void]$l.Add([string]$p)};$d.SetFileDropList($l);if($r.text){$d.SetText([string]$r.text)};[System.Windows.Forms.Clipboard]::SetDataObject($d,$true,10,100);[Console]::Out.WriteLine('ok')}catch{[Console]::Out.WriteLine('err '+($_.Exception.Message -replace '\\s+',' '))}}";

    struct Helper {
        child: Child,
        stdin: ChildStdin,
        lines: Receiver<String>,
    }

    static HELPER: LazyLock<Mutex<Option<Helper>>> = LazyLock::new(|| Mutex::new(None));

    fn start() -> Result<Helper> {
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", SCRIPT]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = crate::platform::hidden(&mut cmd).spawn()?;
        let stdin = child.stdin.take().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line.trim().to_string()).is_err() {
                    break;
                }
            }
        });
        let mut helper = Helper { child, stdin, lines };
        match helper.lines.recv_timeout(Duration::from_secs(15)) {
            Ok(l) if l == "ready" => Ok(helper),
            other => {
                let _ = helper.child.kill();
                bail!("Não foi possível copiar o arquivo. {}", other.unwrap_or_default())
            }
        }
    }

    pub fn warm() {
        let mut slot = HELPER.lock().unwrap();
        if slot.is_none() {
            *slot = start().ok();
        }
    }

    pub fn copy_files(paths: &[std::path::PathBuf], text: &str) -> Result<()> {
        let mut slot = HELPER.lock().unwrap();
        if slot.is_none() {
            *slot = Some(start()?);
        }
        let h = slot.as_mut().unwrap();
        let strings: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let sent = writeln!(h.stdin, "{}", super::request_line(&strings, text)).and_then(|_| h.stdin.flush());
        let answer = sent.is_ok().then(|| h.lines.recv_timeout(Duration::from_secs(15)).ok()).flatten();
        match answer.as_deref() {
            Some("ok") => Ok(()),
            other => {
                // Ajudante morto ou travado: descarta para o próximo pedido abrir outro.
                if let Some(mut dead) = slot.take() {
                    let _ = dead.child.kill();
                }
                bail!("Não foi possível copiar o arquivo. {}", other.unwrap_or("").trim_start_matches("err ").trim())
            }
        }
    }
}

#[cfg(windows)]
pub use win::{copy_files, warm};

#[cfg(test)]
mod tests {
    #[test]
    fn request_is_ascii_one_line() {
        let l = super::request_line(&["C:\\a\\ç.png".into()], "olá 😀");
        assert!(l.is_ascii() && !l.contains('\n'));
        assert!(l.contains("\\u00e7") && l.contains("\\ud83d\\ude00"));
    }
}
