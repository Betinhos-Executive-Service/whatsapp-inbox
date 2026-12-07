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
