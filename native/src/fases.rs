//! Linha do tempo da abertura, em ms desde a criação do processo. Só grava com NATIVO_LOG definido.
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static FASES: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());

fn agora_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// Hora em que o Windows criou o processo: inclui o carregamento do executável, antes do `main`.
#[cfg(windows)]
fn criado_ms() -> Option<f64> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(p: isize, criado: *mut u64, saiu: *mut u64, nucleo: *mut u64, usuario: *mut u64) -> i32;
    }
    let (mut criado, mut a, mut b, mut c) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: FILETIME tem 8 bytes; os quatro ponteiros apontam para variáveis locais vivas.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut criado, &mut a, &mut b, &mut c) };
    // FILETIME conta intervalos de 100 ns desde 1601.
    (ok != 0).then(|| criado as f64 / 10_000.0 - 11_644_473_600_000.0)
}

#[cfg(not(windows))]
fn criado_ms() -> Option<f64> {
    None
}

pub fn marca(nome: &str) {
    FASES.lock().unwrap_or_else(|e| e.into_inner()).push((nome.to_string(), agora_ms()));
}

pub fn grava() {
    let Some(arquivo) = std::env::var_os("NATIVO_LOG") else { return };
    let fases = FASES.lock().unwrap_or_else(|e| e.into_inner());
    let inicio = criado_ms().or(fases.first().map(|f| f.1)).unwrap_or(0.0);
    let texto: String = fases.iter().map(|(nome, t)| format!("{nome}\t{:.1}\n", t - inicio)).collect();
    let _ = std::fs::write(arquivo, texto);
}
