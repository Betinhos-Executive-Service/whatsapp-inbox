//! Painel da direita: a conversa aberta, o que se lê do banco para ela e como ela se desenha.
use super::{Carga, Inbox};
use crate::dados::{self, Falha, PAGINA, Trecho};
use crate::modelo::Pedido;
use crate::modelo::conversa::{Entrega, Mensagem, Mensagens, Pagina};
use crate::modelo::hora::{dia, hora, no_mesmo_dia};
use crate::pecas::{avatar, aviso, aviso_de_falha, contador, icone};
use crate::tema::Tema;
use crate::{fases, prova};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, FontWeight, ListOffset, Pixels, Role, SharedString, Task, Window, div, ease_out_quint, list, prelude::*, px, relative,
    rgb,
};
use inbox_core::js::now_ms;
use std::time::{Duration, Instant};

/// Até aqui do fim, a pessoa está lendo as últimas: mensagem nova rola a conversa.
const PERTO_DO_FIM: Pixels = px(120.);
/// Com menos mensagens do que isto acima da tela, as anteriores já são buscadas.
const PERTO_DO_TOPO: usize = 15;
const ENTRADA: Duration = Duration::from_millis(220);

/// Trocar de conversa descarta tudo junto, inclusive as leituras em curso.
pub(super) struct Aberta {
    jid: String,
    conteudo: Carga<Mensagens>,
    leitura: Option<Task<()>>,
    anteriores: Option<Task<()>>,
    /// A conversa mudou durante a leitura: lê de novo ao terminar.
    mudou: bool,
    /// Falta marcar como lida.
    por_ler: bool,
    /// As que acabaram de chegar entram com movimento.
    chegaram: Option<(Instant, Vec<String>)>,
    /// A distância do fim só se sabe depois de desenhar: pede mais um quadro para acertar a seta.
    redesenha: bool,
}

impl Inbox {
    pub(super) fn jid_aberto(&self) -> Option<&str> {
        self.aberta.as_ref().map(|a| a.jid.as_str())
    }

    pub(super) fn abre(&mut self, jid: &str, cx: &mut Context<Self>) {
        if self.aberta.as_ref().is_some_and(|a| a.jid == jid && !matches!(a.conteudo, Some(Err(_)))) {
            return;
        }
        let Some(conversa) = self.lista.conversa(jid) else { return };
        self.aberta = Some(Aberta {
            jid: jid.to_string(),
            conteudo: None,
            leitura: None,
            anteriores: None,
            mudou: false,
            por_ler: conversa.nao_lida(),
            chegaram: None,
            redesenha: false,
        });
        self.le(cx);
        cx.notify();
    }

    /// O domínio avisou que a conversa aberta mudou, ou a lista inteira foi lida de novo.
    pub(super) fn conversa_mudou(&mut self, cx: &mut Context<Self>) {
        let Some(aberta) = &mut self.aberta else { return };
        let Some(conversa) = self.lista.conversa(&aberta.jid) else {
            self.aberta = None;
            return;
        };
        // Marcada como não lida com ela já aberta: foi de propósito, fica como está.
        aberta.por_ler = conversa.nao_lidas > 0 || (aberta.por_ler && conversa.marcada_nao_lida);
        self.le(cx);
    }

    fn le(&mut self, cx: &mut Context<Self>) {
        let Some(aberta) = &mut self.aberta else { return };
        if aberta.leitura.is_some() {
            aberta.mudou = true;
            return;
        }
        let carregadas = aberta.conteudo.as_ref().and_then(|c| c.as_ref().ok());
        let relendo = carregadas.is_some();
        let desde = carregadas.and_then(|m| m.itens().first()).map(|m| m.em);
        let nao_lidas = self.lista.conversa(&aberta.jid).map_or(0, |c| c.nao_lidas);
        let trecho = desde.map_or(Trecho::Ultimas(PAGINA.max(nao_lidas + 20)), Trecho::Desde);
        let (pasta, jid) = (self.pasta.clone(), aberta.jid.clone());
        let executor = cx.background_executor().clone();
        aberta.leitura = Some(cx.spawn(async move |this, cx| {
            let resultado = loop {
                let (pasta, jid, trecho) = (pasta.clone(), jid.clone(), trecho.clone());
                let lido = executor.spawn(async move { dados::mensagens(&pasta, &jid, &trecho) }).await;
                if !relendo || !matches!(lido, Err(Falha::Ocupado)) {
                    break lido;
                }
                executor.timer(Duration::from_secs(1)).await;
            };
            let _ = this.update(cx, |this, cx| this.leu(desde, resultado, cx));
        }));
    }

    fn leu(&mut self, desde: Option<i64>, resultado: Result<Pagina, Falha>, cx: &mut Context<Self>) {
        // Sem saber a distância do fim (ainda não desenhou, janela minimizada), a conversa fica onde está.
        let no_fim = self.no_fim().unwrap_or(false);
        let Some(aberta) = &mut self.aberta else { return };
        aberta.leitura = None;
        aberta.redesenha = true;
        let deu_certo = resultado.is_ok();
        match (&mut aberta.conteudo, resultado) {
            (Some(Ok(mensagens)), Ok(pagina)) => {
                let topo = self.mensagens.logical_scroll_top();
                let lendo = mensagens.itens().get(topo.item_ix).map(|m| m.id.clone());
                let troca = mensagens.atualiza(desde, pagina);
                let trocou_o_topo = troca.saem.contains(&topo.item_ix);
                self.mensagens.splice(troca.saem, troca.entram);
                self.mensagens.remeasure_items(troca.mudaram);
                // A lista volta ao começo do trecho trocado; a que a pessoa lia pode continuar nele.
                if trocou_o_topo && let Some(item_ix) = mensagens.itens().iter().position(|m| Some(&m.id) == lendo.as_ref()) {
                    self.mensagens.scroll_to(ListOffset { item_ix, ..topo });
                }
                if !troca.chegaram.is_empty() {
                    if no_fim {
                        self.mensagens.scroll_to_end();
                        mensagens.abaixo = 0;
                        aberta.chegaram = Some((Instant::now(), troca.chegaram));
                    } else {
                        mensagens.abaixo += troca.recebidas;
                    }
                }
            }
            // O que já está na tela continua nela.
            (Some(Ok(_)), Err(_)) => {}
            (conteudo, resultado) => {
                let nao_lidas = self.lista.conversa(&aberta.jid).map_or(0, |c| c.nao_lidas);
                let lidas = resultado.map(|pagina| Mensagens::abre(pagina, nao_lidas));
                if let Ok(m) = &lidas {
                    self.mensagens.reset(m.itens().len());
                    if let Some(item_ix) = m.posicao_do_divisor() {
                        self.mensagens.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                    }
                }
                *conteudo = Some(lidas);
            }
        }
        if std::mem::take(&mut aberta.mudou) {
            self.le(cx);
        }
        // Leitura que falhou não pôs a mensagem nova na tela: ela continua por ler.
        if deu_certo {
            self.marca_lida();
        }
        cx.notify();
    }

    /// Lida é a conversa que a pessoa tem na frente: mensagens na tela e janela em uso.
    pub(super) fn marca_lida(&mut self) {
        let Some(aberta) = &mut self.aberta else { return };
        if self.em_foco && aberta.por_ler && matches!(aberta.conteudo, Some(Ok(_))) {
            aberta.por_ler = self.pedidos.try_send(Pedido::MarcaLida(aberta.jid.clone())).is_err();
        }
    }

    pub(super) fn rolou(&mut self, cx: &mut Context<Self>) {
        let no_fim = self.no_fim().unwrap_or(false);
        if let Some(Aberta { conteudo: Some(Ok(mensagens)), .. }) = &mut self.aberta
            && no_fim
            && mensagens.abaixo > 0
        {
            mensagens.abaixo = 0;
            cx.notify();
        }
        if self.mensagens.logical_scroll_top().item_ix < PERTO_DO_TOPO {
            self.le_anteriores(cx);
        }
    }

    fn le_anteriores(&mut self, cx: &mut Context<Self>) {
        let Some(aberta) = &mut self.aberta else { return };
        let Some(Ok(mensagens)) = &aberta.conteudo else { return };
        let Some(primeira) = mensagens.itens().first().filter(|_| mensagens.tem_mais() && aberta.anteriores.is_none()) else { return };
        let (pasta, jid, id) = (self.pasta.clone(), aberta.jid.clone(), primeira.id.clone());
        let trecho = Trecho::Antes { em: primeira.em, id: id.clone() };
        let leitura = cx.background_executor().spawn(async move { dados::mensagens(&pasta, &jid, &trecho) });
        aberta.anteriores = Some(cx.spawn(async move |this, cx| {
            let resultado = leitura.await;
            let _ = this.update(cx, |this, cx| this.leu_anteriores(&id, resultado, cx));
        }));
    }

    /// Leitura que falha é tentada de novo na próxima rolagem.
    fn leu_anteriores(&mut self, antes_de: &str, resultado: Result<Pagina, Falha>, cx: &mut Context<Self>) {
        let Some(aberta) = &mut self.aberta else { return };
        aberta.anteriores = None;
        let (Some(Ok(mensagens)), Ok(pagina)) = (&mut aberta.conteudo, resultado) else { return };
        // A primeira mudou durante a leitura (apagada): a página não encosta mais nela.
        if mensagens.itens().first().is_none_or(|m| m.id != antes_de) {
            return;
        }
        let quantas = mensagens.antepoe(pagina);
        self.mensagens.splice(0..0, quantas);
        // A que era a primeira perde o dia se a anterior é do mesmo.
        self.mensagens.remeasure_items(quantas..quantas + 1);
        if prova::pedida("NATIVO_PROVA_CONVERSA").is_some() {
            fases::marca(&format!("{} mensagens na conversa", mensagens.itens().len()));
            fases::grava();
        }
        cx.notify();
    }

    fn vai_ao_fim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mensagens.scroll_to_end();
        if let Some(Aberta { conteudo: Some(Ok(mensagens)), .. }) = &mut self.aberta {
            mensagens.abaixo = 0;
        }
        // O botão some: o teclado volta para a janela.
        window.focus(&self.foco, cx);
        cx.notify();
    }

    /// `None`: a mensagem do topo ainda não foi desenhada, e sem a altura dela não se sabe.
    fn no_fim(&self) -> Option<bool> {
        let topo = self.mensagens.logical_scroll_top().item_ix;
        if topo >= self.mensagens.item_count() {
            return Some(true);
        }
        self.mensagens.bounds_for_item(topo)?;
        Some(self.mensagens.max_offset_for_scrollbar().y + self.mensagens.scroll_px_offset_for_scrollbar().y < PERTO_DO_FIM)
    }

    pub(super) fn painel_conversa(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tema = Tema::atual(cx);
        if self.aberta.as_mut().is_some_and(|a| std::mem::take(&mut a.redesenha)) {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let Some((aberta, conversa)) = self.aberta.as_ref().and_then(|a| Some((a, self.lista.conversa(&a.jid)?))) else {
            return aviso("Escolha uma conversa", "", tema);
        };
        let corpo = match &aberta.conteudo {
            None => div().into_any_element(),
            Some(Err(Falha::Ocupado)) => aviso("O banco está em uso", "Clique na conversa para tentar de novo.", tema),
            Some(Err(f)) => aviso_de_falha(f, tema),
            Some(Ok(m)) if m.itens().is_empty() => aviso("Nenhuma mensagem nesta conversa", "", tema),
            Some(Ok(m)) => div()
                .id("mensagens")
                .role(Role::List)
                .aria_label("Mensagens")
                .relative()
                .size_full()
                .child(list(self.mensagens.clone(), cx.processor(move |this, ix: usize, _, _| this.item(ix, tema))).size_full().pb(px(12.)))
                // Sem saber, não mostra: a seta não pisca ao abrir.
                .when(self.no_fim() == Some(false), |d| d.child(self.seta(m.abaixo, tema, cx)))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(56.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(rgb(tema.linha))
                    .child(avatar(conversa, 34., tema))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id("titulo-conversa")
                                    .role(Role::Heading)
                                    .aria_label(conversa.nome.clone())
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(conversa.nome.clone()),
                            )
                            .when(conversa.jid.ends_with("@g.us"), |d| {
                                d.child(div().text_size(px(12.)).line_height(px(16.)).text_color(rgb(tema.texto_2)).child("Grupo"))
                            }),
                    ),
            )
            .child(div().flex_1().min_h_0().child(corpo))
            .into_any_element()
    }

    fn item(&self, ix: usize, tema: Tema) -> AnyElement {
        let Some(Aberta { conteudo: Some(Ok(mensagens)), chegaram, .. }) = &self.aberta else { return div().into_any_element() };
        let m = &mensagens.itens()[ix];
        let anterior = ix.checked_sub(1).map(|i| &mensagens.itens()[i]);
        let novo_dia = anterior.is_none_or(|a| !no_mesmo_dia(a.em, m.em));
        let item = div()
            .when(novo_dia, |d| d.child(pilula_do_dia(dia(m.em, now_ms()), tema)))
            .children(mensagens.divisor_em(m).map(|quantas| divisor(quantas, tema)))
            .child(div().px(px(16.)).pt(px(if anterior.is_some_and(|a| a.minha == m.minha) { 3. } else { 10. })).child(bolha(ix, m, tema)));
        if chegaram.as_ref().is_some_and(|(quando, ids)| quando.elapsed() < ENTRADA * 2 && ids.contains(&m.id)) {
            let entrada = Animation::new(ENTRADA).with_easing(ease_out_quint());
            item.relative().with_animation(SharedString::from(m.id.clone()), entrada, |d, t| d.opacity(t).top(px(6. * (1. - t)))).into_any_element()
        } else {
            item.into_any_element()
        }
    }

    fn seta(&self, abaixo: usize, tema: Tema, cx: &Context<Self>) -> AnyElement {
        let rotulo = match abaixo {
            0 => "Ir para o fim".to_string(),
            1 => "Ir para o fim, 1 mensagem nova".to_string(),
            n => format!("Ir para o fim, {n} mensagens novas"),
        };
        div()
            .id("ir-para-o-fim")
            .role(Role::Button)
            .aria_label(rotulo)
            .tab_index(0)
            .absolute()
            .bottom(px(16.))
            .right(px(20.))
            .size(px(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(rgb(tema.superficie))
            .border_1()
            .border_color(rgb(tema.linha))
            .shadow_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(tema.realce)))
            .focus_visible(|s| s.border_color(rgb(tema.acao)))
            .on_click(cx.listener(|this, _, window, cx| this.vai_ao_fim(window, cx)))
            .child(icone("chevron-down", 20., tema.texto_2))
            .when(abaixo > 0, |d| d.child(contador(abaixo as i64, tema).absolute().top(px(-7.)).right(px(-3.))))
            .into_any_element()
    }
}

fn pilula_do_dia(dia: String, tema: Tema) -> AnyElement {
    div()
        .flex()
        .justify_center()
        .py(px(8.))
        .child(div().px(px(10.)).py(px(2.)).rounded_full().bg(rgb(tema.recuo)).text_size(px(11.)).text_color(rgb(tema.texto_2)).child(dia))
        .into_any_element()
}

/// Faixa que separa o que a pessoa já tinha lido do que chegou depois.
fn divisor(quantas: i64, tema: Tema) -> AnyElement {
    let texto = if quantas == 1 { "1 mensagem não lida".to_string() } else { format!("{quantas} mensagens não lidas") };
    div()
        .id("nao-lidas")
        .role(Role::Label)
        .aria_label(texto.clone())
        .my(px(8.))
        .py(px(5.))
        .flex()
        .justify_center()
        .bg(rgb(tema.minha))
        .child(
            div()
                .px(px(10.))
                .py(px(2.))
                .rounded_full()
                .bg(rgb(tema.superficie))
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(tema.acao))
                .child(texto),
        )
        .into_any_element()
}

fn bolha(ix: usize, m: &Mensagem, tema: Tema) -> AnyElement {
    let hora = hora(m.em);
    let quem = if m.minha { "Você" } else { m.autor.as_deref().unwrap_or("Contato") };
    let entrega = m.entrega.map(|e| format!(", {}", e.nome())).unwrap_or_default();
    div()
        .id(ix)
        .role(Role::ListItem)
        .aria_label(format!("{quem}, {hora}{entrega}: {}", m.texto))
        .w_full()
        .flex()
        .when(m.minha, |d| d.justify_end())
        .child(
            div()
                .max_w(relative(0.74))
                .min_w_0()
                .px(px(11.))
                .pt(px(7.))
                .pb(px(6.))
                .rounded(px(14.))
                // O canto menor aponta para quem falou.
                .map(|d| if m.minha { d.rounded_br(px(4.)).bg(rgb(tema.minha)) } else { d.rounded_bl(px(4.)).bg(rgb(tema.recuo)) })
                .children(m.autor.clone().map(|a| div().text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(rgb(tema.acao)).child(a)))
                .child(div().when(m.descreve, |d| d.text_color(rgb(tema.texto_2))).child(m.texto.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(3.))
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(rgb(tema.texto_2))
                        .child(hora)
                        .children(m.entrega.map(|e| sinal(e, tema))),
                ),
        )
        .into_any_element()
}

fn sinal(entrega: Entrega, tema: Tema) -> impl IntoElement {
    let (nome, cor) = match entrega {
        Entrega::Enviando => ("clock", tema.texto_2),
        Entrega::Enviada => ("check", tema.texto_2),
        Entrega::Entregue => ("check-check", tema.texto_2),
        Entrega::Lida | Entrega::Ouvida => ("check-check", tema.acao),
    };
    icone(nome, if entrega == Entrega::Enviando { 11. } else { 14. }, cor)
}
