//! Painel da direita: cabeçalho e mensagens da conversa aberta.
use super::Inbox;
use crate::dados::{Falha, Mensagem};
use crate::modelo::hora::{agora_ms, dia, hora};
use crate::pecas::{avatar, aviso, aviso_de_falha};
use crate::tema::Tema;
use gpui::{AnyElement, FontWeight, Role, div, list, prelude::*, px, relative, rgb};

impl Inbox {
    pub(super) fn painel_conversa(&self, tema: Tema) -> AnyElement {
        let Some(conversa) = self.aberta.as_ref().and_then(|jid| self.lista.conversa(jid)) else {
            return aviso("Escolha uma conversa", "", tema);
        };
        let corpo = match &self.painel {
            None => div().into_any_element(),
            Some(Err(Falha::Ocupado)) => aviso("O banco está em uso", "Clique na conversa para tentar de novo.", tema),
            Some(Err(f)) => aviso_de_falha(f, tema),
            Some(Ok(m)) if m.is_empty() => aviso("Nenhuma mensagem nesta conversa", "", tema),
            Some(Ok(m)) => {
                let mensagens = m.clone();
                let agora = agora_ms();
                list(self.mensagens.clone(), move |ix, _, _| {
                    let m = &mensagens[ix];
                    let anterior = ix.checked_sub(1).map(|i| &mensagens[i]);
                    let hoje = dia(m.em, agora);
                    let novo_dia = anterior.is_none_or(|a| dia(a.em, agora) != hoje);
                    div()
                        .px(px(16.))
                        .pt(px(if anterior.is_some_and(|a| a.minha == m.minha) { 3. } else { 10. }))
                        .when(ix + 1 == mensagens.len(), |d| d.pb(px(12.)))
                        .when(novo_dia, |d| d.child(pilula_do_dia(hoje, tema)))
                        .child(bolha(ix, m, tema))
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
}

fn pilula_do_dia(dia: String, tema: Tema) -> AnyElement {
    div()
        .flex()
        .justify_center()
        .py(px(8.))
        .child(div().px(px(10.)).py(px(2.)).rounded_full().bg(rgb(tema.recuo)).text_size(px(11.)).text_color(rgb(tema.texto_2)).child(dia))
        .into_any_element()
}

fn bolha(ix: usize, m: &Mensagem, tema: Tema) -> AnyElement {
    let hora = hora(m.em);
    let quem = if m.minha { "Você" } else { m.autor.as_deref().unwrap_or("Contato") };
    div()
        .id(ix)
        .role(Role::ListItem)
        .aria_label(format!("{quem}, {hora}: {}", m.texto))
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
                .child(div().flex().justify_end().text_size(px(11.)).line_height(px(14.)).text_color(rgb(tema.texto_2)).child(hora)),
        )
        .into_any_element()
}
