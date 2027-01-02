//! A janela: o que ela guarda, o que chega de fora e o teclado. Cada painel se desenha no próprio arquivo.
mod conversa;
mod lista;

use crate::dados::{self, Falha, Mensagem};
use crate::fases;
use crate::modelo::Novidade;
use crate::modelo::lista::{Lista, Status, deslocamento};
use crate::pecas::aviso_de_falha;
use crate::prova;
use crate::tema::Tema;
use gpui::{
    Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, ListAlignment, ListState, Role, ScrollStrategy, Task, UniformListScrollHandle, Window, div, point,
    prelude::*, px, rgb,
};
use gpui_base::input::{InputAccessibility, InputEvent, InputState};
use inbox_core::js::now_ms;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;

/// `None` enquanto lê.
type Carga<T> = Option<Result<T, Falha>>;

pub struct Inbox {
    pasta: PathBuf,
    lista: Lista,
    /// A lista já chegou? Com ela na tela, uma falha de leitura não a apaga.
    estado: Carga<()>,
    busca: Entity<InputState>,
    rolagem: UniformListScrollHandle,
    foco: FocusHandle,
    /// Jid da conversa aberta; a posição dela muda com o app aberto.
    aberta: Option<String>,
    /// Mensagens da conversa `aberta`.
    painel: Carga<Rc<Vec<Mensagem>>>,
    /// Trocar de conversa cancela a leitura anterior: o resultado dela não chega ao painel.
    _leitura: Option<Task<()>>,
    mensagens: ListState,
    marcou: bool,
    /// Avisa quem sobe o domínio que o primeiro quadro com a lista já saiu.
    desenhou: mpsc::Sender<()>,
}

impl Inbox {
    pub fn new(pasta: PathBuf, novidades: async_channel::Receiver<Novidade>, desenhou: mpsc::Sender<()>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Tema::de(window.appearance()).aplica(cx);
        cx.observe_window_appearance(window, |_, window, cx| {
            Tema::de(window.appearance()).aplica(cx);
            cx.notify();
        })
        .detach();
        let foco = cx.focus_handle();
        window.focus(&foco, cx);
        let busca = cx.new(|cx| {
            let mut campo = InputState::new(window, cx).placeholder("Buscar");
            campo.set_accessibility(InputAccessibility::new(Some(Role::SearchInput)).with_label(Some("Buscar por nome ou telefone".into())));
            campo
        });
        cx.subscribe_in(&busca, window, Self::ao_buscar).detach();
        let mut this = Self {
            pasta,
            lista: Lista::default(),
            estado: None,
            busca,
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
        if let Ok(n) = novidades.try_recv() {
            this.recebe(n);
        }
        cx.spawn(async move |this, cx| {
            while let Ok(n) = novidades.recv().await {
                let vivo = this.update(cx, |this, cx| {
                    this.recebe(n);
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

    fn recebe(&mut self, novidade: Novidade) {
        let antes = self.lista.visiveis().clone();
        match novidade {
            Novidade::Lista(Ok(conversas)) => {
                self.lista.substitui(conversas, now_ms());
                self.estado = Some(Ok(()));
            }
            Novidade::Lista(Err(_)) if matches!(self.estado, Some(Ok(()))) => {}
            Novidade::Lista(Err(f)) => self.estado = Some(Err(f)),
            Novidade::Conversa { jid, conversa } => self.lista.atualiza(&jid, conversa, now_ms()),
        }
        if self.aberta.as_ref().is_some_and(|jid| self.lista.conversa(jid).is_none()) {
            self.fecha();
        }
        // Com a lista rolada, o que a pessoa está olhando fica parado mesmo que outra conversa suba.
        let rolagem = self.rolagem.0.borrow().base_handle.clone();
        let (y, altura) = (f32::from(rolagem.offset().y), f32::from(rolagem.bounds().size.height));
        if y < 0. {
            let topo = (-y / lista::ALTURA_LINHA) as usize;
            let quantas = (altura / lista::ALTURA_LINHA).ceil() as usize;
            let andou = deslocamento(&antes, self.lista.visiveis(), topo, quantas);
            rolagem.set_offset(point(px(0.), px(y - andou as f32 * lista::ALTURA_LINHA)));
        }
    }

    fn fecha(&mut self) {
        self.aberta = None;
        self.painel = None;
        self._leitura = None;
    }

    fn abre(&mut self, jid: &str, cx: &mut Context<Self>) {
        if self.aberta.as_deref() == Some(jid) && !matches!(self.painel, Some(Err(_))) {
            return;
        }
        self.aberta = Some(jid.to_string());
        self.painel = None;
        cx.notify();
        let (pasta, jid) = (self.pasta.clone(), jid.to_string());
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

    fn filtra(&mut self, status: Status, cx: &mut Context<Self>) {
        self.lista.filtra(status, now_ms());
        self.ao_topo(cx);
    }

    fn procura(&mut self, texto: &str, cx: &mut Context<Self>) {
        self.lista.procura(texto, now_ms());
        self.ao_topo(cx);
    }

    fn ao_topo(&mut self, cx: &mut Context<Self>) {
        self.rolagem.0.borrow().base_handle.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn limpa_busca(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.busca.update(cx, |campo, cx| campo.set_value("", window, cx));
        self.procura("", cx);
        window.focus(&self.foco, cx);
    }

    fn ao_buscar(&mut self, campo: &Entity<InputState>, evento: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match evento {
            InputEvent::Change => {
                let texto = campo.read(cx).value().to_string();
                self.procura(&texto, cx);
            }
            InputEvent::PressEnter { .. } if !campo.read(cx).value().trim().is_empty() => {
                if let Some(c) = self.lista.visiveis().first().cloned() {
                    self.abre(&c.jid, cx);
                    window.focus(&self.foco, cx);
                }
            }
            // O contorno da busca acompanha o foco.
            _ => cx.notify(),
        }
    }

    fn tecla(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let tecla = e.keystroke.key.as_str();
        match tecla {
            "f" if e.keystroke.modifiers.control => {
                let campo = self.busca.focus_handle(cx);
                return window.focus(&campo, cx);
            }
            "escape" => return self.limpa_busca(window, cx),
            "tab" if e.keystroke.modifiers.shift => return window.focus_prev(cx),
            "tab" => return window.focus_next(cx),
            _ => {}
        }
        // Shift e Ctrl com seta são seleção de texto; Alt+↑/↓ troca de conversa, como no app atual.
        let m = e.keystroke.modifiers;
        if m.shift || m.control || m.platform {
            return;
        }
        let visiveis = self.lista.visiveis().clone();
        let Some(ultima) = visiveis.len().checked_sub(1) else { return };
        let atual = self.aberta.as_ref().and_then(|jid| self.lista.posicao(jid));
        let ix = match (tecla, atual) {
            ("down", None) | ("home", _) => 0,
            ("down", Some(i)) => (i + 1).min(ultima),
            ("up", i) => i.unwrap_or(0).saturating_sub(1),
            ("end", _) => ultima,
            _ => return,
        };
        self.rolagem.scroll_to_item(ix, ScrollStrategy::Center);
        // Na conversa já aberta, `abre` não faz nada, e a rolagem só aparece com um quadro novo.
        cx.notify();
        self.abre(&visiveis[ix].jid, cx);
    }
}

impl Render for Inbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.marcou && self.estado.is_some() {
            self.marcou = true;
            fases::marca("lista pronta para desenhar");
            let rolagem = prova::pedida("NATIVO_PROVA_ROLAGEM").map(|_| self.rolagem.clone());
            let desenhou = self.desenhou.clone();
            window.on_next_frame(move |window, _| {
                fases::marca("quadro com a lista");
                fases::grava();
                let _ = desenhou.send(());
                if let Some(rolagem) = rolagem {
                    prova::rolagem(window, rolagem);
                }
            });
        }
        let tema = Tema::atual(cx);
        let ja_aberto = matches!(self.estado, Some(Err(Falha::JaAberto)));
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
            .text_color(rgb(tema.texto))
            .bg(rgb(tema.superficie))
            // Com outro Inbox aberto, a janela inteira é o aviso: nada é lido nem conectado.
            .when(ja_aberto, |d| d.child(aviso_de_falha(&Falha::JaAberto, tema)))
            .when(!ja_aberto, |d| d.child(self.painel_lista(window, cx)).child(div().flex_1().min_w_0().h_full().child(self.painel_conversa(tema))))
    }
}
