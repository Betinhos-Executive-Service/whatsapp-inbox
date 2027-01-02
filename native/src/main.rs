//! Protótipo nativo do WhatsApp Inbox: lê o banco do app atual, desenha a lista e uma conversa sem WebView e mede
//! a abertura. Depois do primeiro quadro sobe o domínio no mesmo processo (`dominio`), se a pasta não estiver em
//! uso por outro Inbox. Não conecta ao WhatsApp nem envia nada.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod dados;
mod dominio;
mod fases;
mod modelo;
mod pecas;
mod prova;
mod telas;
mod tema;

use dados::Falha;
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use inbox_core::trava::{FalhaDeTrava, TravaDePasta};
use modelo::Novidade;
use std::borrow::Cow;
use std::sync::mpsc;
use std::time::Duration;
use telas::Inbox;

/// Carrega o driver de vídeo em paralelo com as fontes; o GPUI faz um depois do outro. Experimento para comparar
/// no mesmo executável, ligado por NATIVO_PREPARA_VIDEO. O dispositivo criado não é liberado, para o driver
/// continuar carregado até o GPUI criar o dele.
#[cfg(windows)]
fn prepara_video() {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    #[link(name = "d3d11")]
    unsafe extern "system" {
        fn D3D11CreateDevice(
            adaptador: *mut c_void, tipo: i32, rasterizador: *mut c_void, opcoes: u32, niveis: *const i32, quantos: u32, sdk: u32,
            dispositivo: *mut *mut c_void, nivel: *mut i32, contexto: *mut *mut c_void,
        ) -> i32;
    }
    const HARDWARE: i32 = 1;
    const BGRA: u32 = 0x20;
    const SDK: u32 = 7;
    let mut dispositivo = null_mut();
    // SAFETY: os ponteiros nulos são opcionais na API; `dispositivo` é uma variável local viva.
    let codigo = unsafe { D3D11CreateDevice(null_mut(), HARDWARE, null_mut(), BGRA, null(), 0, SDK, &mut dispositivo, null_mut(), null_mut()) };
    fases::marca(&format!("vídeo preparado em paralelo ({codigo:#x})"));
}

fn main() {
    fases::marca("main");
    #[cfg(windows)]
    if std::env::var_os("NATIVO_PREPARA_VIDEO").is_some() {
        std::thread::spawn(prepara_video);
    }
    let usuario = dados::pasta_do_usuario();
    let pasta = dados::pasta_da_conta(&usuario);
    let (envia, leituras) = async_channel::unbounded();
    let (pede, pedidos) = async_channel::unbounded();
    let (desenhou, primeiro_quadro) = mpsc::channel();
    std::thread::spawn({
        let pasta = pasta.clone();
        move || {
            // Um Inbox por pasta: quem chega depois avisa e não lê, não escreve nem conecta.
            let trava = match TravaDePasta::tenta(&usuario) {
                Ok(t) => Some(t),
                Err(FalhaDeTrava::JaAberto) => {
                    fases::marca("já aberto");
                    let _ = envia.send_blocking(Novidade::Lista(Err(Falha::JaAberto)));
                    return;
                }
                // Pasta ausente ou sem permissão: segue só lendo, sem domínio.
                Err(FalhaDeTrava::Arquivo(_)) => None,
            };
            loop {
                let leitura = dados::conversas(&usuario, &pasta);
                fases::marca("banco lido");
                let (leu, tenta_de_novo) = (leitura.is_ok(), matches!(leitura, Err(Falha::Ocupado)));
                if envia.send_blocking(Novidade::Lista(leitura)).is_err() {
                    return;
                }
                if leu {
                    break;
                }
                if !tenta_de_novo {
                    // A trava fica com o processo até a janela fechar.
                    std::mem::forget(trava);
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            // O domínio espera o primeiro quadro: a abertura não paga por ele.
            if let (Some(_trava), Ok(())) = (trava, primeiro_quadro.recv()) {
                dominio::roda(&usuario, &pasta, &envia, pedidos);
            }
        }
    });
    let app = gpui_platform::application().with_assets(pecas::Icones);
    // Até aqui: fontes e COM do Windows. Até "gpui pronto": placa de vídeo.
    fases::marca("gpui criado");
    app.run(move |cx: &mut App| {
        fases::marca("gpui pronto");
        let fontes: [&'static [u8]; 2] = [include_bytes!("../fontes/Manrope-Medium.ttf"), include_bytes!("../fontes/Manrope-Bold.ttf")];
        if let Err(e) = cx.text_system().add_fonts(fontes.map(Cow::Borrowed).to_vec()) {
            fases::marca(&format!("fonte não carregou: {e}"));
        }
        gpui_base::init(cx);
        let tela = cx.primary_display().map(|d| d.visible_bounds().size).unwrap_or(size(px(1280.), px(800.)));
        let janela = Bounds::centered(None, size(px(1200.).min(tela.width - px(16.)), px(800.).min(tela.height - px(40.))), cx);
        let aberta = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(janela)),
                titlebar: Some(TitlebarOptions { title: Some("WhatsApp Inbox (nativo)".into()), ..Default::default() }),
                window_min_size: Some(size(px(720.), px(480.))),
                ..Default::default()
            },
            |window, cx| {
                fases::marca("janela criada");
                cx.new(|cx| Inbox::new(pasta, leituras, pede, desenhou, window, cx))
            },
        );
        if let Err(e) = aberta {
            fases::marca(&format!("janela não abriu: {e}"));
            fases::grava();
            cx.quit();
            return;
        }
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}
