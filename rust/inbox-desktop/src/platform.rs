//! Pequenos ajudantes de sistema: processos sem janela de console e HTTP de saída.

use std::process::Command;
use std::time::Duration;

/// Processo filho sem janela de console (Windows: CREATE_NO_WINDOW). Nada abre terminal visível.
pub fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Cliente HTTP: erro de status vira resposta comum (o chamador lê o código e o corpo).
pub fn http(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .user_agent("whatsapp-inbox")
            .build(),
    )
}

/// Relógio do bloqueio automático: conta o tempo dormindo (computador que volta da suspensão já passou do tempo
/// parado) e ignora a hora do sistema. Onde não dá para medir o sono, conta só o tempo acordado.
pub fn sleep_aware_clock() -> inbox_server::lock::Clock {
    if sleep_clocks().is_none() {
        return inbox_server::lock::default_clock();
    }
    // Uma leitura que falhe repete a última, para o relógio nunca andar para trás.
    let last = std::sync::atomic::AtomicU64::new(0);
    std::sync::Arc::new(move || {
        let now = sleep_clocks().map_or(0, |c| c.0);
        last.fetch_max(now, std::sync::atomic::Ordering::SeqCst).max(now)
    })
}

/// Dois relógios para saber se o computador dormiu: (tempo desde o boot contando a suspensão, tempo
/// acordado), em ms. A diferença entre os dois só cresce com a suspensão; ajuste de hora (NTP, mudança
/// manual) não mexe em nenhum dos dois, ao contrário do relógio de parede. `None` onde não dá para medir.
/// Linux: `/proc/uptime` (CLOCK_BOOTTIME) e `Instant` (CLOCK_MONOTONIC, que para na suspensão).
/// Windows: QueryInterruptTime (conta o sono) e QueryUnbiasedInterruptTime (não conta); o `Instant` do
/// Windows usa QueryPerformanceCounter, cujo comportamento na suspensão varia, por isso não serve aqui.
pub fn sleep_clocks() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let awake = BASE.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
        let up: f64 = std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
        // O BASE nasce na primeira chamada: o desvio fixo entre os dois relógios some na diferença entre leituras.
        Some(((up * 1000.0) as u64, awake))
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::WindowsProgramming::{QueryInterruptTime, QueryUnbiasedInterruptTime};
        let mut unbiased = 0u64;
        // SAFETY: ponteiro para uma variável local; as duas funções só escrevem um u64 (unidade de 100 ns).
        let (ok, boot) = unsafe { (QueryUnbiasedInterruptTime(&mut unbiased).as_bool(), QueryInterruptTime()) };
        ok.then_some((boot / 10_000, unbiased / 10_000))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}
