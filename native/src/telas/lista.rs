//! Painel da esquerda: título, busca, filtro de status e as conversas.
use super::Inbox;
use crate::dados::Conversa;
use crate::fases;
use crate::modelo::hora::{agora_ms, hora_da_lista};
use crate::modelo::lista::Status;
use crate::pecas::{avatar, aviso, aviso_de_falha, icone};
use crate::tema::Tema;
use gpui::{AnyElement, Context, Focusable, FontWeight, Role, SharedString, UniformListScrollHandle, Window, div, point, prelude::*, px, rgb, transparent_black, uniform_list};
use gpui_base::input::Input;
use std::time::Instant;

pub const ALTURA_LINHA: f32 = 60.;
/// Título, busca e filtros. O `ci/mede.ps1` conta com ela para saber onde clicar.
const ALTURA_TOPO: f32 = 120.;

impl Inbox {
    pub(super) fn painel_lista(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tema = Tema::atual(cx);
        div()
            .w(px(360.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(tema.recuo))
            .border_r_1()
            .border_color(rgb(tema.linha))
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(ALTURA_TOPO))
                    .pt(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("titulo")
                            .role(Role::Heading)
                            .aria_label("Conversas")
                            .px(px(14.))
                            .text_size(px(17.))
                            .line_height(px(23.))
                            .font_weight(FontWeight::BOLD)
                            .child("Conversas"),
                    )
                    .child(self.campo_de_busca(tema, window, cx))
                    .child(self.filtros(tema, cx)),
            )
            .child(div().id("lista").role(Role::ListBox).aria_label("Conversas").flex_1().min_h_0().child(self.linhas(tema, cx)))
            .into_any_element()
    }

    fn campo_de_busca(&self, tema: Tema, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let com_foco = self.busca.focus_handle(cx).is_focused(window);
        div()
            .mx(px(10.))
            .h(px(32.))
            .pl(px(12.))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded_full()
            .bg(rgb(tema.realce))
            .border_1()
            .border_color(rgb(if com_foco { tema.acao } else { tema.realce }))
            .child(icone("search", 14., tema.texto_2))
            .child(div().flex_1().min_w_0().child(Input::new(&self.busca)))
            .when(!self.lista.busca().is_empty(), |d| {
                d.child(
                    div()
                        .id("limpar-busca")
                        .role(Role::Button)
                        .aria_label("Limpar busca")
                        .tab_index(0)
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(transparent_black())
                        .focus_visible(|s| s.border_color(rgb(tema.acao)))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(tema.linha)))
                        .on_click(cx.listener(|this, _, window, cx| this.limpa_busca(window, cx)))
                        .child(icone("x", 14., tema.texto_2)),
                )
            })
            .into_any_element()
    }

    fn filtros(&self, tema: Tema, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("filtros")
            .role(Role::TabList)
            .aria_label("Status das conversas")
            .px(px(10.))
            .flex()
            .gap(px(4.))
            .children(Status::TODOS.map(|status| {
                let (ativo, quantas) = (status == self.lista.status(), self.lista.quantas(status));
                div()
                    .id(status.nome())
                    .role(Role::Tab)
                    .aria_label(format!("{}, {quantas}", status.nome()))
                    .aria_selected(ativo)
                    .tab_index(0)
                    .h(px(24.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded_full()
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|s| s.border_color(rgb(tema.acao)))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .map(|d| match ativo {
                        true => d.bg(rgb(tema.texto)).text_color(rgb(tema.superficie)),
                        false => d.text_color(rgb(tema.texto_2)).hover(|s| s.bg(rgb(tema.realce))),
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.filtra(status, cx)))
                    .child(status.nome())
                    .child(div().when(!ativo, |d| d.text_color(rgb(tema.texto_3))).child(quantas.to_string()))
            }))
            .into_any_element()
    }

    fn linhas(&self, tema: Tema, cx: &mut Context<Self>) -> AnyElement {
        match &self.estado {
            None => return aviso("Abrindo as conversas…", "", tema),
            Some(Err(f)) => return aviso_de_falha(f, tema),
            Some(Ok(())) if self.lista.vazia() => return aviso("Nenhuma conversa", "As conversas aparecem aqui depois que o WhatsApp Inbox sincronizar.", tema),
            Some(Ok(())) => {}
        }
        let conversas = self.lista.visiveis().clone();
        if conversas.is_empty() {
            return self.nada_aqui(tema);
        }
        uniform_list(
            "conversas",
            conversas.len(),
            cx.processor(move |this, faixa: std::ops::Range<usize>, _, cx| {
                let agora = agora_ms();
                faixa.map(|ix| this.linha(ix, &conversas[ix], conversas.len(), agora, tema, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.rolagem)
        .h_full()
        .into_any_element()
    }

    fn nada_aqui(&self, tema: Tema) -> AnyElement {
        let status = self.lista.status();
        if self.lista.busca().is_empty() {
            return aviso(&format!("Nenhuma conversa {}", status.nome().to_lowercase().trim_end_matches('s')), "", tema);
        }
        // A busca vale para o filtro ligado; o aviso diz se o que a pessoa procura está em outro.
        let outros: Vec<String> = Status::TODOS.into_iter().filter(|s| self.lista.quantas(*s) > 0).map(|s| format!("{} em {}", self.lista.quantas(s), s.nome())).collect();
        aviso(&format!("Nada encontrado em {}", status.nome()), &outros.join(" · "), tema)
    }

    fn linha(&self, ix: usize, c: &Conversa, total: usize, agora: i64, tema: Tema, cx: &mut Context<Self>) -> AnyElement {
        let atual = self.aberta.as_deref() == Some(c.jid.as_str());
        let nova = c.nao_lidas > 0 || c.marcada_nao_lida;
        let quando = hora_da_lista(c.em, agora);
        let novidade = match c.nao_lidas {
            0 if c.marcada_nao_lida => ", marcada como não lida".to_string(),
            0 => String::new(),
            1 => ", 1 não lida".to_string(),
            n => format!(", {n} não lidas"),
        };
        let fixada = if c.fixada_em.is_some() { ", fixada" } else { "" };
        let jid = c.jid.clone();
        let nome = div().flex_1().min_w_0().truncate().font_weight(FontWeight::BOLD).child(c.nome.clone());
        let hora = div().flex_shrink_0().text_size(px(11.)).map(|d| match nova {
            true => d.text_color(rgb(tema.acao)).font_weight(FontWeight::BOLD),
            false => d.text_color(rgb(tema.texto_3)),
        });
        let contador = div().flex_shrink_0().h(px(18.)).min_w(px(18.)).px(px(5.)).flex().items_center().justify_center().rounded_full().bg(rgb(tema.acao));
        div()
            .w_full()
            .h(px(ALTURA_LINHA))
            .px(px(6.))
            .child(
                div()
                    .id(SharedString::from(c.jid.clone()))
                    .role(Role::ListBoxOption)
                    .aria_label(format!("{}{novidade}{fixada}, {quando}, {}", c.nome, c.resumo))
                    .aria_selected(atual)
                    .aria_position_in_set(ix + 1)
                    .aria_size_of_set(total)
                    .size_full()
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .cursor_pointer()
                    .map(|d| match atual {
                        true => d.bg(rgb(tema.superficie)).border_color(rgb(tema.linha)),
                        false => d.border_color(transparent_black()).hover(|s| s.bg(rgb(tema.realce))),
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.foco, cx);
                        this.abre(&jid, cx);
                    }))
                    .child(avatar(c, 38., tema))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().flex().items_center().gap(px(8.)).child(nome).child(hora.child(quando)))
                            .child(
                                div()
                                    .h(px(18.))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(rgb(tema.texto_2)).child(c.resumo.clone()))
                                    .when(c.fixada_em.is_some(), |d| d.child(icone("pin", 12., tema.texto_3)))
                                    .when(nova && c.nao_lidas == 0, |d| d.child(div().flex_shrink_0().size(px(10.)).rounded_full().bg(rgb(tema.acao))))
                                    .when(c.nao_lidas > 0, |d| {
                                        let quantas = if c.nao_lidas > 99 { "99+".to_string() } else { c.nao_lidas.to_string() };
                                        d.child(contador.text_color(rgb(tema.sobre_acao)).text_size(px(11.)).font_weight(FontWeight::BOLD).child(quantas))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// Prova do CI: rola as conversas até o fim e volta, em 400 quadros de 180 px, e anota o intervalo entre quadros.
pub fn prova_rolagem(window: &mut Window, alca: UniformListScrollHandle) {
    rola(window, alca, Instant::now(), Vec::new());
}

fn rola(window: &mut Window, alca: UniformListScrollHandle, antes: Instant, mut quadros: Vec<f64>) {
    let base = alca.0.borrow().base_handle.clone();
    let passo = if quadros.len() < 200 { -180. } else { 180. };
    base.set_offset(point(px(0.), base.offset().y + px(passo)));
    window.refresh();
    window.on_next_frame(move |window, _| {
        quadros.push(antes.elapsed().as_secs_f64() * 1000.);
        if quadros.len() < 400 {
            return rola(window, alca, Instant::now(), quadros);
        }
        quadros.sort_by(f64::total_cmp);
        fases::marca(&format!("rolagem: mediana {:.1} ms, p95 {:.1} ms, pior {:.1} ms por quadro; fim", quadros[200], quadros[380], quadros[399]));
        fases::grava();
    });
}
