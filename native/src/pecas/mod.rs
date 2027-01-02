//! Peças que mais de uma tela usa: foto, ícone, contador e aviso.
use crate::dados::{self, Conversa, Falha};
use crate::tema::Tema;
use gpui::{AnyElement, App, Asset, AssetSource, Div, FontWeight, ImageCacheError, ObjectFit, RenderImage, SharedString, Svg, Window, div, img, prelude::*, px, rgb, svg, text};
use inbox_core::trava;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

/// Ícones do Lucide (ISC, `icones/LICENSE-LUCIDE`), os mesmos do app atual, dentro do executável.
pub struct Icones;

impl AssetSource for Icones {
    fn load(&self, nome: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let svg: &'static [u8] = match nome {
            "check" => include_bytes!("../../icones/check.svg"),
            "check-check" => include_bytes!("../../icones/check-check.svg"),
            "chevron-down" => include_bytes!("../../icones/chevron-down.svg"),
            "clock" => include_bytes!("../../icones/clock.svg"),
            "pin" => include_bytes!("../../icones/pin.svg"),
            "search" => include_bytes!("../../icones/search.svg"),
            "x" => include_bytes!("../../icones/x.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(svg)))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn icone(nome: &'static str, tamanho: f32, cor: u32) -> Svg {
    svg().path(nome).size(px(tamanho)).flex_shrink_0().text_color(rgb(cor))
}

/// Foto de perfil já no tamanho do avatar (40 px em tela de até 200%). A original tem 640 px e ficaria inteira
/// na memória, 1,6 MB por conversa, enquanto o app estivesse aberto.
enum FotoDoAvatar {}

impl Asset for FotoDoAvatar {
    type Source = PathBuf;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(arquivo: PathBuf, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let mut foto = image::load_from_memory(&std::fs::read(arquivo)?)?.thumbnail(80, 80).into_rgba8();
            // O GPUI desenha em BGRA.
            for pixel in foto.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Ok(Arc::new(RenderImage::new(vec![image::Frame::new(foto)])))
        }
    }
}

pub fn avatar(c: &Conversa, tamanho: f32, tema: Tema) -> AnyElement {
    let iniciais = SharedString::from(dados::iniciais(&c.nome));
    let sem_foto = move || {
        div()
            .size(px(tamanho))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(rgb(tema.linha))
            .text_color(rgb(tema.texto_2))
            .font_weight(FontWeight::BOLD)
            .child(iniciais.clone())
            .into_any_element()
    };
    match c.foto.clone() {
        Some(foto) => img(move |window: &mut Window, cx: &mut App| window.use_asset::<FotoDoAvatar>(&foto, cx))
            .size(px(tamanho))
            .flex_shrink_0()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .with_fallback(sem_foto)
            .into_any_element(),
        None => sem_foto(),
    }
}

/// Quantas mensagens novas, sobre a cor de ação.
pub fn contador(quantas: i64, tema: Tema) -> Div {
    div()
        .flex_shrink_0()
        .h(px(18.))
        .min_w(px(18.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(tema.acao))
        .text_color(rgb(tema.sobre_acao))
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .child(if quantas > 99 { "99+".to_string() } else { quantas.to_string() })
}

pub fn aviso(titulo: &str, detalhe: &str, tema: Tema) -> AnyElement {
    let (titulo, detalhe) = (titulo.to_string(), detalhe.to_string());
    div()
        .size_full()
        .p(px(24.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .text_center()
        .child(div().font_weight(FontWeight::BOLD).child(text!(titulo)))
        .when(!detalhe.is_empty(), |d| d.child(div().text_color(rgb(tema.texto_2)).child(text!(detalhe))))
        .into_any_element()
}

pub fn aviso_de_falha(f: &Falha, tema: Tema) -> AnyElement {
    let (titulo, detalhe) = match f {
        Falha::JaAberto => (trava::JA_ABERTO, trava::JA_ABERTO_DETALHE),
        Falha::Ausente => ("Nenhum dado neste computador", "Abra o WhatsApp Inbox uma vez para criar as conversas."),
        Falha::Ocupado => ("O banco está em uso", "Tentando de novo a cada segundo…"),
        Falha::ComSenha => ("O app está protegido por senha", "Este protótipo não abre dados protegidos."),
        Falha::Outra(erro) => ("Não foi possível ler as conversas", erro.as_str()),
    };
    aviso(titulo, detalhe, tema)
}
