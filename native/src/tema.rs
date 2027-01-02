//! Cores do protótipo aprovado (`docs/features/inbox-nativo/prototipo.html`), claro e escuro. A cor de ação é a
//! mesma de `ui/design-tokens.css`; os neutros em grafite são do nativo.
use gpui::{App, Global, Hsla, WindowAppearance, rgb};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tema {
    /// Fundo da conversa e da linha aberta.
    pub superficie: u32,
    /// Fundo da lista e da bolha recebida.
    pub recuo: u32,
    /// Ponteiro em cima e campo de busca.
    pub realce: u32,
    pub linha: u32,
    pub texto: u32,
    pub texto_2: u32,
    /// Hora e contagem: o protótipo usava um cinza abaixo de 4,5:1, escurecido aqui.
    pub texto_3: u32,
    pub acao: u32,
    /// Texto sobre a cor de ação.
    pub sobre_acao: u32,
    /// Bolha de quem usa o app.
    pub minha: u32,
}

impl Global for Tema {}

pub const CLARO: Tema = Tema {
    superficie: 0xffffff,
    recuo: 0xf5f6f8,
    realce: 0xeceef2,
    linha: 0xe3e6eb,
    texto: 0x10151f,
    texto_2: 0x5d6675,
    texto_3: 0x626b7a,
    acao: 0x2159d2,
    sobre_acao: 0xffffff,
    minha: 0xdfe9ff,
};

pub const ESCURO: Tema = Tema {
    superficie: 0x1a1c20,
    recuo: 0x141619,
    realce: 0x24272d,
    linha: 0x2a2e35,
    texto: 0xe8eaee,
    texto_2: 0x9aa2ae,
    texto_3: 0x8f97a4,
    acao: 0x8fb1ff,
    sobre_acao: 0x0f1420,
    minha: 0x223459,
};

impl Tema {
    pub fn de(aparencia: WindowAppearance) -> Self {
        match aparencia {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => ESCURO,
            WindowAppearance::Light | WindowAppearance::VibrantLight => CLARO,
        }
    }

    /// Passa a valer na tela e no campo de texto, que tem paleta própria.
    pub fn aplica(self, cx: &mut App) {
        cx.set_global(self);
        let cores = &mut gpui_base::Theme::global_mut(cx).tokens.colors;
        cores.foreground = rgb(self.texto).into();
        cores.muted_foreground = rgb(self.texto_2).into();
        cores.primary = rgb(self.acao).into();
        cores.selection = Hsla::from(rgb(self.acao)).opacity(0.3);
    }

    pub fn atual(cx: &App) -> Self {
        *cx.global::<Self>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luz(cor: u32) -> f64 {
        let canal = |desloca: u32| {
            let v = f64::from((cor >> desloca) & 0xff) / 255.;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * canal(16) + 0.7152 * canal(8) + 0.0722 * canal(0)
    }

    fn contraste(a: u32, b: u32) -> f64 {
        let (a, b) = (luz(a), luz(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn textos_legiveis_nos_dois_temas() {
        for (nome, t) in [("claro", CLARO), ("escuro", ESCURO)] {
            let pares = [
                ("texto na conversa", t.texto, t.superficie),
                ("texto na minha bolha", t.texto, t.minha),
                ("pílula ativa", t.superficie, t.texto),
                ("iniciais", t.texto_2, t.linha),
                ("hora na minha bolha", t.texto_2, t.minha),
                ("prévia", t.texto_2, t.recuo),
                ("prévia com o ponteiro em cima", t.texto_2, t.realce),
                ("hora", t.texto_3, t.recuo),
                ("hora na linha aberta", t.texto_3, t.superficie),
                ("hora com o ponteiro em cima", t.texto_3, t.realce),
                ("hora com não lida", t.acao, t.realce),
                ("divisor de não lidas", t.acao, t.superficie),
                ("entrega lida", t.acao, t.minha),
                ("contador", t.sobre_acao, t.acao),
            ];
            for (par, frente, fundo) in pares {
                let c = contraste(frente, fundo);
                assert!(c >= 4.5, "{nome}, {par}: {c:.2}");
            }
        }
    }

    #[test]
    fn cor_de_acao_do_projeto() {
        let css = include_str!("../../ui/design-tokens.css");
        assert!(css.contains(&format!("--bt-color-blue-600: #{:06x};", CLARO.acao)));
    }
}
