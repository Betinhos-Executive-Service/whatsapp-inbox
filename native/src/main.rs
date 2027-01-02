//! Protótipo nativo do WhatsApp Inbox: lê o banco do app atual, desenha a lista e uma conversa sem WebView e mede
//! a abertura. Depois do primeiro quadro sobe o domínio no mesmo processo (`dominio`), se a pasta não estiver em
//! uso por outro Inbox. Não conecta ao WhatsApp nem envia nada.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod dados;
mod dominio;
mod fases;

use chrono::{DateTime, FixedOffset};
use dados::{Conversa, Falha, Mensagem};
use inbox_core::trava::{self, FalhaDeTrava, TravaDePasta};
use gpui::{
    AnyElement, App, Asset, Bounds, Context, FocusHandle, FontWeight, ImageCacheError, KeyDownEvent, ListAlignment, ListState, ObjectFit, RenderImage, Role, ScrollStrategy,
    SharedString, Task, TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, div, img, list, point, prelude::*, px,
    rgb, size, text, uniform_list,
};
use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Mesmos valores de `ui/design-tokens.css`.
mod cor {
    pub const MARCA: u32 = 0x001a3d;
    pub const ACAO: u32 = 0x2159d2;
    pub const ACAO_SUAVE: u32 = 0xedf3ff;
    pub const TEXTO: u32 = 0x0f172a;
    pub const TEXTO_2: u32 = 0x64748b;
    pub const FUNDO: u32 = 0xf0f0f0;
    pub const SUPERFICIE: u32 = 0xffffff;
    pub const SUPERFICIE_SUAVE: u32 = 0xf7f9fc;
    pub const LINHA: u32 = 0xe2e8f0;
}

const ALTURA_LINHA: f32 = 60.;

type Leitura = Result<Vec<Conversa>, Falha>;
/// `None` enquanto lê.
type Carga<T> = Option<Result<Rc<Vec<T>>, Falha>>;

struct Inbox {
    pasta: PathBuf,
    lista: Carga<Conversa>,
    rolagem: UniformListScrollHandle,
    foco: FocusHandle,
    aberta: Option<usize>,
    /// Mensagens da conversa `aberta`.
    painel: Carga<Mensagem>,
    /// Trocar de conversa cancela a leitura anterior: o resultado dela não chega ao painel.
    _leitura: Option<Task<()>>,
    mensagens: ListState,
    marcou: bool,
    /// Avisa quem sobe o domínio que o primeiro quadro com a lista já saiu.
    desenhou: mpsc::Sender<()>,
}

impl Inbox {
    fn new(pasta: PathBuf, leituras: async_channel::Receiver<Leitura>, desenhou: mpsc::Sender<()>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let foco = cx.focus_handle();
        window.focus(&foco, cx);
        let mut this = Self {
            pasta,
            lista: None,
            rolagem: UniformListScrollHandle::new(),
            foco,
            aberta: None,
            painel: None,
            _leitura: None,
            mensagens: ListState::new(0, ListAlignment::Bottom, px(400.)),
            marcou: false,
            desenhou,
        };
        // O banco é lido em paralelo com a abertura da janela e costuma terminar antes dela.
        if let Ok(leitura) = leituras.try_recv() {
            this.recebe(leitura);
        }
        cx.spawn(async move |this, cx| {
            while let Ok(leitura) = leituras.recv().await {
                let vivo = this.update(cx, |this, cx| {
                    this.recebe(leitura);
                    cx.notify();
                });
                if vivo.is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn recebe(&mut self, leitura: Leitura) {
        let aberta = self.aberta.and_then(|ix| self.conversas()?.get(ix)).map(|c| c.jid.clone());
        self.lista = Some(leitura.map(Rc::new));
        // A lista muda de ordem com o app aberto: a conversa aberta continua a mesma, onde ela estiver agora.
        self.aberta = aberta.and_then(|jid| self.conversas()?.iter().position(|c| c.jid == jid));
    }

    fn conversas(&self) -> Option<&Rc<Vec<Conversa>>> {
        self.lista.as_ref()?.as_ref().ok()
    }

    fn abre(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(jid) = self.conversas().and_then(|c| c.get(ix)).map(|c| c.jid.clone()) else { return };
        if self.aberta == Some(ix) && !matches!(self.painel, Some(Err(_))) {
            return;
        }
        self.aberta = Some(ix);
        self.painel = None;
        cx.notify();
        let pasta = self.pasta.clone();
        let leitura = cx.background_executor().spawn(async move { dados::mensagens(&pasta, &jid) });
        self._leitura = Some(cx.spawn(async move |this, cx| {
            let resultado = leitura.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(m) = &resultado {
                    this.mensagens.reset(m.len());
                }
                this.painel = Some(resultado.map(Rc::new));
                cx.notify();
            });
        }));
    }

    fn tecla(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let total = self.conversas().map_or(0, |c| c.len());
        if total == 0 {
            return;
        }
        let ix = match (e.keystroke.key.as_str(), self.aberta) {
            ("down", None) | ("home", _) => 0,
            ("down", Some(i)) => (i + 1).min(total - 1),
            ("up", i) => i.unwrap_or(0).saturating_sub(1),
            ("end", _) => total - 1,
            _ => return,
        };
        self.rolagem.scroll_to_item(ix, ScrollStrategy::Center);
        // Na conversa já aberta, `abre` não faz nada, e a rolagem só aparece com um quadro novo.
        cx.notify();
        self.abre(ix, cx);
    }

    fn linha(&self, ix: usize, c: &Conversa, total: usize, agora: i64, cx: &mut Context<Self>) -> AnyElement {
        let atual = self.aberta == Some(ix);
        let nova = c.nao_lidas > 0 || c.marcada_nao_lida;
        let quando = hora_da_lista(c.em, agora);
        let rotulo = match c.nao_lidas {
            0 if c.marcada_nao_lida => format!("{}, marcada como não lida, {quando}, {}", c.nome, c.resumo),
            0 => format!("{}, {quando}, {}", c.nome, c.resumo),
            1 => format!("{}, 1 não lida, {quando}, {}", c.nome, c.resumo),
            n => format!("{}, {n} não lidas, {quando}, {}", c.nome, c.resumo),
        };
        div()
            .id(ix)
            .role(Role::ListBoxOption)
            .aria_label(rotulo)
            .aria_selected(atual)
            .aria_position_in_set(ix + 1)
            .aria_size_of_set(total)
            .w_full()
            .h(px(ALTURA_LINHA))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .map(|d| if atual { d.bg(rgb(cor::ACAO_SUAVE)) } else { d.hover(|s| s.bg(rgb(cor::SUPERFICIE_SUAVE))) })
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.foco, cx);
                this.abre(ix, cx);
            }))
            .child(avatar(c))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::EXTRA_BOLD).child(c.nome.clone()))
                            .when(c.fixada, |d| d.child(div().flex_shrink_0().text_size(px(11.)).text_color(rgb(cor::TEXTO_2)).child("Fixada")))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.))
                                    .map(|d| if nova { d.text_color(rgb(cor::ACAO)).font_weight(FontWeight::EXTRA_BOLD) } else { d.text_color(rgb(cor::TEXTO_2)) })
                                    .child(quando),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(rgb(cor::TEXTO_2)).child(c.resumo.clone()))
                            .when(nova && c.nao_lidas == 0, |d| d.child(div().flex_shrink_0().size(px(12.)).rounded_full().bg(rgb(cor::ACAO))))
                            .when(c.nao_lidas > 0, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(rgb(cor::ACAO))
                                        .text_color(rgb(cor::SUPERFICIE))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::BOLD)
                                        .child(if c.nao_lidas > 99 { "99+".to_string() } else { c.nao_lidas.to_string() }),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn painel_lista(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.lista {
            None => aviso("Abrindo as conversas…", ""),
            Some(Err(f)) => aviso_de_falha(f),
            Some(Ok(c)) if c.is_empty() => aviso("Nenhuma conversa", "As conversas aparecem aqui depois que o WhatsApp Inbox sincronizar."),
            Some(Ok(c)) => {
                let conversas = c.clone();
                uniform_list(
                    "conversas",
                    conversas.len(),
                    cx.processor(move |this, faixa: std::ops::Range<usize>, _, cx| {
                        let agora = agora_ms();
                        faixa.map(|ix| this.linha(ix, &conversas[ix], conversas.len(), agora, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.rolagem)
                .h_full()
                .into_any_element()
            }
        }
    }

    fn painel_conversa(&self) -> AnyElement {
        let Some(conversa) = self.aberta.and_then(|ix| self.conversas()?.get(ix)) else {
            return aviso("Escolha uma conversa", "");
        };
        let grupo = conversa.jid.ends_with("@g.us");
        let corpo = match &self.painel {
            None => div().into_any_element(),
            Some(Err(Falha::Ocupado)) => aviso("O banco está em uso", "Clique na conversa para tentar de novo."),
            Some(Err(f)) => aviso_de_falha(f),
            Some(Ok(m)) if m.is_empty() => aviso("Nenhuma mensagem nesta conversa", ""),
            Some(Ok(m)) => {
                let mensagens = m.clone();
                let agora = agora_ms();
                list(self.mensagens.clone(), move |ix, _, _| {
                    let m = &mensagens[ix];
                    let anterior = ix.checked_sub(1).map(|i| &mensagens[i]);
                    let dia = dia(m.em, agora);
                    let novo_dia = anterior.is_none_or(|a| self::dia(a.em, agora) != dia);
                    div()
                        .px(px(20.))
                        .pt(px(if anterior.is_some_and(|a| a.minha == m.minha) { 3. } else { 10. }))
                        .when(ix + 1 == mensagens.len(), |d| d.pb(px(16.)))
                        .when(novo_dia, |d| {
                            d.child(div().flex().justify_center().py(px(8.)).text_size(px(11.)).text_color(rgb(cor::TEXTO_2)).child(dia))
                        })
                        .child(balao(ix, m))
                        .into_any_element()
                })
                .size_full()
                .into_any_element()
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                cabecalho()
                    .child(avatar(conversa))
                    .child(div().id("titulo-conversa").role(Role::Heading).aria_label(conversa.nome.clone()).flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::EXTRA_BOLD).child(conversa.nome.clone()))
                    .when(grupo, |d| d.child(div().flex_shrink_0().text_size(px(12.)).text_color(rgb(cor::TEXTO_2)).child("Grupo"))),
            )
            .child(div().flex_1().min_h_0().child(corpo))
            .into_any_element()
    }
}

impl Render for Inbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.marcou && self.lista.is_some() {
            self.marcou = true;
            fases::marca("lista pronta para desenhar");
            let rola = std::env::var_os("NATIVO_PROVA_ROLAGEM").is_some();
            let alca = self.rolagem.clone();
            let desenhou = self.desenhou.clone();
            window.on_next_frame(move |window, _| {
                fases::marca("quadro com a lista");
                fases::grava();
                let _ = desenhou.send(());
                if rola {
                    prova_rolagem(window, alca, Instant::now(), Vec::new());
                }
            });
        }
        let total = self.conversas().map(|c| c.len());
        let ja_aberto = matches!(self.lista, Some(Err(Falha::JaAberto)));
        div()
            .id("inbox")
            .role(Role::Application)
            .aria_label("WhatsApp Inbox")
            .track_focus(&self.foco)
            .on_key_down(cx.listener(Self::tecla))
            .size_full()
            .flex()
            .font_family("Manrope")
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(rgb(cor::TEXTO))
            .bg(rgb(cor::FUNDO))
            // Com outro Inbox aberto, a janela inteira é o aviso: nada é lido nem conectado.
            .when(ja_aberto, |d| d.child(aviso(trava::JA_ABERTO, trava::JA_ABERTO_DETALHE)))
            .when(!ja_aberto, |d| {
                d.child(
                div()
                    .w(px(360.))
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(rgb(cor::SUPERFICIE))
                    .border_r_1()
                    .border_color(rgb(cor::LINHA))
                    .child(
                        cabecalho()
                            .child(div().id("titulo").role(Role::Heading).aria_label("Conversas").text_size(px(14.)).font_weight(FontWeight::EXTRA_BOLD).child("Conversas"))
                            .children(total.map(|n| div().text_color(rgb(cor::TEXTO_2)).child(n.to_string()))),
                    )
                    .child(div().id("lista").role(Role::ListBox).aria_label("Conversas").flex_1().min_h_0().child(self.painel_lista(cx))),
                )
                .child(div().flex_1().min_w_0().h_full().child(self.painel_conversa()))
            })
    }
}

fn cabecalho() -> gpui::Div {
    div().flex_shrink_0().h(px(56.)).px(px(16.)).flex().items_center().gap(px(12.)).bg(rgb(cor::SUPERFICIE)).border_b_1().border_color(rgb(cor::LINHA))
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

fn avatar(c: &Conversa) -> AnyElement {
    let iniciais = SharedString::from(dados::iniciais(&c.nome));
    let sem_foto = move || {
        div()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(rgb(cor::ACAO_SUAVE))
            .text_color(rgb(cor::MARCA))
            .font_weight(FontWeight::EXTRA_BOLD)
            .child(iniciais.clone())
            .into_any_element()
    };
    match c.foto.clone() {
        Some(foto) => img(move |window: &mut Window, cx: &mut App| window.use_asset::<FotoDoAvatar>(&foto, cx)).size(px(40.)).flex_shrink_0().rounded_full().object_fit(ObjectFit::Cover).with_fallback(sem_foto).into_any_element(),
        None => sem_foto(),
    }
}

fn balao(ix: usize, m: &Mensagem) -> AnyElement {
    let hora = data(m.em).format("%H:%M").to_string();
    let quem = if m.minha { "Você" } else { m.autor.as_deref().unwrap_or("Contato") };
    div()
        .id(ix)
        .role(Role::ListItem)
        .aria_label(format!("{quem}, {hora}: {}", m.texto))
        .w_full()
        .flex()
        .map(|d| if m.minha { d.justify_end() } else { d.justify_start() })
        .child(
            div()
                .max_w(px(560.))
                .min_w_0()
                .px(px(12.))
                .pt(px(8.))
                .pb(px(6.))
                .rounded(px(12.))
                .border_1()
                .map(|d| if m.minha { d.bg(rgb(cor::ACAO_SUAVE)).border_color(rgb(cor::ACAO_SUAVE)) } else { d.bg(rgb(cor::SUPERFICIE)).border_color(rgb(cor::LINHA)) })
                .children(m.autor.clone().map(|a| div().text_size(px(12.)).font_weight(FontWeight::EXTRA_BOLD).text_color(rgb(cor::ACAO)).child(a)))
                .child(div().when(m.descreve, |d| d.text_color(rgb(cor::TEXTO_2))).child(m.texto.clone()))
                .child(div().flex().justify_end().text_size(px(11.)).text_color(rgb(cor::TEXTO_2)).child(hora)),
        )
        .into_any_element()
}

fn aviso(titulo: &str, detalhe: &str) -> AnyElement {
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
        .when(!detalhe.is_empty(), |d| d.child(div().text_color(rgb(cor::TEXTO_2)).child(text!(detalhe))))
        .into_any_element()
}

fn aviso_de_falha(f: &Falha) -> AnyElement {
    match f {
        Falha::JaAberto => aviso(trava::JA_ABERTO, trava::JA_ABERTO_DETALHE),
        Falha::Ausente => aviso("Nenhum dado neste computador", "Abra o WhatsApp Inbox uma vez para criar as conversas."),
        Falha::Ocupado => aviso("O banco está em uso", "Tentando de novo a cada segundo…"),
        Falha::ComSenha => aviso("O app está protegido por senha", "Este protótipo não abre dados protegidos."),
        Falha::Outra(erro) => aviso("Não foi possível ler as conversas", erro),
    }
}

/// Rola as 600 conversas até o fim e volta, em 400 quadros de 180 px, e anota o intervalo entre quadros.
fn prova_rolagem(window: &mut Window, alca: UniformListScrollHandle, antes: Instant, mut quadros: Vec<f64>) {
    let base = alca.0.borrow().base_handle.clone();
    let passo = if quadros.len() < 200 { -180. } else { 180. };
    base.set_offset(point(px(0.), base.offset().y + px(passo)));
    window.refresh();
    window.on_next_frame(move |window, _| {
        quadros.push(antes.elapsed().as_secs_f64() * 1000.);
        if quadros.len() < 400 {
            return prova_rolagem(window, alca, Instant::now(), quadros);
        }
        quadros.sort_by(f64::total_cmp);
        fases::marca(&format!("rolagem: mediana {:.1} ms, p95 {:.1} ms, pior {:.1} ms por quadro; fim", quadros[200], quadros[380], quadros[399]));
        fases::grava();
    });
}

fn agora_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Horário de São Paulo; sem horário de verão desde 2019.
fn data(ms: i64) -> DateTime<FixedOffset> {
    let fuso = FixedOffset::west_opt(3 * 3600).expect("fuso fixo válido");
    DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&fuso)
}

fn dia(ms: i64, agora: i64) -> String {
    let d = data(ms).date_naive();
    match (data(agora).date_naive() - d).num_days() {
        0 => "Hoje".into(),
        1 => "Ontem".into(),
        _ => d.format("%d/%m/%Y").to_string(),
    }
}

fn hora_da_lista(ms: i64, agora: i64) -> String {
    match dia(ms, agora) {
        d if d == "Hoje" => data(ms).format("%H:%M").to_string(),
        d => d,
    }
}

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
    let (desenhou, primeiro_quadro) = mpsc::channel();
    std::thread::spawn({
        let pasta = pasta.clone();
        move || {
            // Um Inbox por pasta: quem chega depois avisa e não lê, não escreve nem conecta.
            let trava = match TravaDePasta::tenta(&usuario) {
                Ok(t) => Some(t),
                Err(FalhaDeTrava::JaAberto) => {
                    fases::marca("já aberto");
                    let _ = envia.send_blocking(Err(Falha::JaAberto));
                    return;
                }
                // Pasta ausente ou sem permissão: segue só lendo, sem domínio.
                Err(FalhaDeTrava::Arquivo(_)) => None,
            };
            loop {
                let leitura = dados::conversas(&usuario, &pasta);
                fases::marca("banco lido");
                let (leu, tenta_de_novo) = (leitura.is_ok(), matches!(leitura, Err(Falha::Ocupado)));
                if envia.send_blocking(leitura).is_err() {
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
                dominio::roda(&usuario, &pasta, &envia);
            }
        }
    });
    let app = gpui_platform::application();
    // Até aqui: fontes e COM do Windows. Até "gpui pronto": placa de vídeo.
    fases::marca("gpui criado");
    app.run(move |cx: &mut App| {
        fases::marca("gpui pronto");
        let fontes: [&'static [u8]; 3] = [
            include_bytes!("../fontes/Manrope-Medium.ttf"),
            include_bytes!("../fontes/Manrope-Bold.ttf"),
            include_bytes!("../fontes/Manrope-ExtraBold.ttf"),
        ];
        if let Err(e) = cx.text_system().add_fonts(fontes.map(Cow::Borrowed).to_vec()) {
            fases::marca(&format!("fonte não carregou: {e}"));
        }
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
                cx.new(|cx| Inbox::new(pasta, leituras, desenhou, window, cx))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horas_em_sao_paulo() {
        // 01/01/2027 01:30 UTC ainda é 31/12/2026 22:30 em São Paulo.
        let ms = 1_798_767_000_000;
        assert_eq!(hora_da_lista(ms, ms + 60_000), "22:30");
        assert_eq!(hora_da_lista(ms, ms + 2 * 3_600_000), "Ontem");
        assert_eq!(hora_da_lista(ms, ms + 48 * 3_600_000), "31/12/2026");
    }
}
