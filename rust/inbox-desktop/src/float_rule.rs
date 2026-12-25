//! Quando a janela flutuante do vídeo existe: funções puras, para testar. Quem lê o estado e mexe nas
//! janelas é o `float.rs`.

use std::time::Duration;

/// Câmera do contato desligada por isto fecha a flutuante: sobraria uma janela parada em cima de tudo.
pub const CAMERA_OFF_LIMIT: Duration = Duration::from_secs(30);

/// A chamada em curso de uma conta, como a regra precisa dela.
#[derive(Clone, Debug)]
pub struct Line {
    pub account: String,
    pub call: String,
    /// Atendida (`active`).
    pub connected: bool,
    pub video: bool,
    /// Há quanto tempo a câmera do contato está desligada; `None` = ligada.
    pub camera_off: Option<Duration>,
    /// Opção "chamada de vídeo" da conta.
    pub enabled: bool,
    /// Conversa trancada com a pasta fechada.
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Screen<'a> {
    /// Só a janela principal. Clicar na própria flutuante não a torna `true`.
    pub inbox_focused: bool,
    pub app_locked: bool,
    /// Conta e chamada da flutuante aberta.
    pub open: Option<(&'a str, &'a str)>,
    /// Chamada cuja flutuante foi fechada (pela página ou pela pessoa): não volta até o Inbox ganhar o foco.
    pub dismissed: Option<&'a str>,
    pub active_account: &'a str,
}

pub struct Decision<'a> {
    pub step: Step,
    /// A chamada da flutuante a abrir ou manter.
    pub wanted: Option<&'a Line>,
    /// O "fechada pela pessoa" que segue valendo: o Inbox com o foco o esquece.
    pub dismissed: Option<String>,
}

pub fn decide<'a>(lines: &'a [Line], screen: Screen) -> Decision<'a> {
    let wanted = wanted(lines, screen);
    Decision { step: step(screen.open, wanted), wanted, dismissed: screen.dismissed.filter(|_| !screen.inbox_focused).map(String::from) }
}

/// A chamada que deve ter flutuante agora. Uma só: a que já a tem, senão a da conta na tela, senão a primeira.
fn wanted<'a>(lines: &'a [Line], screen: Screen) -> Option<&'a Line> {
    if screen.inbox_focused || screen.app_locked {
        return None;
    }
    let is_open = |l: &Line| screen.open == Some((l.account.as_str(), l.call.as_str()));
    let fits = |l: &&Line| {
        let picture = match l.camera_off {
            None => true,
            // Aberta, ela mostra o avatar por um tempo; fechada, não abre sem imagem.
            Some(off) => is_open(l) && off < CAMERA_OFF_LIMIT,
        };
        l.enabled && l.connected && l.video && !l.hidden && picture && screen.dismissed != Some(l.call.as_str())
    };
    lines
        .iter()
        .find(|l| is_open(l) && fits(l))
        .or_else(|| lines.iter().find(|l| l.account == screen.active_account && fits(l)))
        .or_else(|| lines.iter().find(fits))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Keep,
    Open,
    Close,
    /// Fecha a de outra chamada e abre a nova.
    Replace,
}

fn step(open: Option<(&str, &str)>, wanted: Option<&Line>) -> Step {
    match (open, wanted) {
        (None, None) => Step::Keep,
        (None, Some(_)) => Step::Open,
        (Some(_), None) => Step::Close,
        (Some(open), Some(l)) if open == (l.account.as_str(), l.call.as_str()) => Step::Keep,
        _ => Step::Replace,
    }
}

/// Folga até a borda da tela.
const MARGIN: f64 = 16.0;

/// Onde abrir, em pixels lógicos: onde a pessoa a deixou, se ainda cabe na tela do Inbox; senão no canto
/// inferior direito dela. `area` é a área de trabalho (x, y, largura, altura).
pub fn place(area: (f64, f64, f64, f64), size: (f64, f64), spot: Option<(f64, f64)>) -> (f64, f64) {
    let (x, y, w, h) = area;
    let fits = |&(sx, sy): &(f64, f64)| sx >= x && sy >= y && sx + size.0 <= x + w && sy + size.1 <= y + h;
    spot.filter(fits).unwrap_or((x + w - size.0 - MARGIN, y + h - size.1 - MARGIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(account: &str, call: &str) -> Line {
        Line { account: account.into(), call: call.into(), connected: true, video: true, camera_off: None, enabled: true, hidden: false }
    }

    const AWAY: Screen = Screen { inbox_focused: false, app_locked: false, open: None, dismissed: None, active_account: "1" };
    const OPEN: Screen = Screen { open: Some(("1", "c")), ..AWAY };

    fn next(lines: &[Line], screen: Screen) -> Step {
        step(screen.open, wanted(lines, screen))
    }

    #[test]
    fn perder_o_foco_abre_e_voltar_fecha() {
        let lines = [line("1", "c")];
        assert_eq!(next(&lines, AWAY), Step::Open);
        assert_eq!(next(&lines, Screen { inbox_focused: true, ..OPEN }), Step::Close);
        assert_eq!(next(&lines, Screen { inbox_focused: true, ..AWAY }), Step::Keep);
    }

    #[test]
    fn nao_abre_sem_video_opcao_desligada_bloqueado_ou_trancada() {
        for l in [
            Line { video: false, ..line("1", "c") },
            Line { connected: false, ..line("1", "c") },
            Line { enabled: false, ..line("1", "c") },
            Line { hidden: true, ..line("1", "c") },
            Line { camera_off: Some(Duration::ZERO), ..line("1", "c") },
        ] {
            assert_eq!(next(std::slice::from_ref(&l), AWAY), Step::Keep, "{l:?}");
        }
        assert_eq!(next(&[line("1", "c")], Screen { app_locked: true, ..AWAY }), Step::Keep);
        assert_eq!(next(&[], AWAY), Step::Keep);
    }

    #[test]
    fn fim_bloqueio_ou_trancada_fecham_a_aberta() {
        assert_eq!(next(&[], OPEN), Step::Close);
        assert_eq!(next(&[Line { connected: false, ..line("1", "c") }], OPEN), Step::Close);
        assert_eq!(next(&[Line { video: false, ..line("1", "c") }], OPEN), Step::Close);
        assert_eq!(next(&[Line { hidden: true, ..line("1", "c") }], OPEN), Step::Close);
        assert_eq!(next(&[line("1", "c")], Screen { app_locked: true, ..OPEN }), Step::Close);
        assert_eq!(next(&[Line { enabled: false, ..line("1", "c") }], OPEN), Step::Close);
    }

    #[test]
    fn clicar_na_flutuante_ou_perder_o_foco_de_novo_mantem() {
        // O foco que conta é o da janela principal: na flutuante ela continua sem ele.
        assert_eq!(next(&[line("1", "c")], OPEN), Step::Keep);
    }

    #[test]
    fn camera_do_contato_desligada_fecha_so_depois_do_prazo() {
        let off = |s| [Line { camera_off: Some(Duration::from_secs(s)), ..line("1", "c") }];
        assert_eq!(next(&off(29), OPEN), Step::Keep);
        assert_eq!(next(&off(30), OPEN), Step::Close);
    }

    #[test]
    fn fechada_pela_pagina_nao_reabre_na_mesma_chamada() {
        let closed = Screen { dismissed: Some("c"), ..AWAY };
        assert_eq!(next(&[line("1", "c")], closed), Step::Keep);
        assert_eq!(next(&[line("1", "outra")], closed), Step::Open);
    }

    #[test]
    fn o_inbox_com_o_foco_esquece_a_que_foi_fechada() {
        let lines = [line("1", "c")];
        let closed = Screen { dismissed: Some("c"), ..AWAY };
        assert_eq!(decide(&lines, closed).dismissed.as_deref(), Some("c"));
        let back = decide(&lines, Screen { inbox_focused: true, ..closed }).dismissed;
        assert_eq!(back, None);
        // Saindo de novo, a mesma chamada volta a ter a janela.
        assert_eq!(next(&lines, Screen { dismissed: back.as_deref(), ..AWAY }), Step::Open);
    }

    #[test]
    fn uma_so_e_trocar_de_conta_nao_troca_a_chamada() {
        let two = [line("1", "c"), line("2", "d")];
        assert_eq!(wanted(&two, Screen { active_account: "2", ..AWAY }).unwrap().call, "d");
        // Com ela aberta, mudar a conta da tela não a troca.
        assert_eq!(next(&two, Screen { active_account: "2", ..OPEN }), Step::Keep);
        // A chamada dela acabou e há outra: troca.
        assert_eq!(next(&two[1..], OPEN), Step::Replace);
        // Chamada em outra conta que não a da tela também vale.
        assert_eq!(wanted(&two[1..], AWAY).unwrap().account, "2");
    }

    #[test]
    fn canto_da_tela_ou_onde_ficou() {
        let area = (1920.0, 0.0, 1920.0, 1040.0);
        let size = (320.0, 220.0);
        assert_eq!(place(area, size, None), (3504.0, 804.0));
        assert_eq!(place(area, size, Some((2000.0, 100.0))), (2000.0, 100.0));
        // Ficou na tela em que o Inbox já não está (ou fora de qualquer uma): volta ao canto.
        assert_eq!(place(area, size, Some((100.0, 100.0))), (3504.0, 804.0));
        assert_eq!(place(area, size, Some((3700.0, 100.0))), (3504.0, 804.0));
    }
}
