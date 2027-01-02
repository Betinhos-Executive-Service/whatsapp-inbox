//! As mensagens da conversa aberta: o que já foi lido do banco, onde começam as não lidas e o que muda na lista
//! quando o banco é lido de novo.
use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entrega {
    Enviando,
    Enviada,
    Entregue,
    Lida,
    Ouvida,
}

impl Entrega {
    pub fn do_banco(ack: i64) -> Option<Self> {
        match ack {
            1 => Some(Self::Enviando),
            2 => Some(Self::Enviada),
            3 => Some(Self::Entregue),
            4 => Some(Self::Lida),
            5 => Some(Self::Ouvida),
            _ => None,
        }
    }

    pub fn nome(self) -> &'static str {
        match self {
            Self::Enviando => "Enviando",
            Self::Enviada => "Enviada",
            Self::Entregue => "Entregue",
            Self::Lida => "Lida",
            Self::Ouvida => "Ouvida",
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Mensagem {
    pub id: String,
    pub minha: bool,
    pub em: i64,
    pub texto: String,
    /// Mídia, apagada: texto que descreve, e não o que a pessoa escreveu.
    pub descreve: bool,
    /// Aviso do próprio WhatsApp: ninguém falou.
    pub sistema: bool,
    pub autor: Option<String>,
    /// Só nas minhas.
    pub entrega: Option<Entrega>,
}

impl Mensagem {
    fn recebida(&self) -> bool {
        !self.minha && !self.sistema
    }
}

/// Um trecho da conversa, da mais antiga para a mais nova.
pub struct Pagina {
    pub mensagens: Vec<Mensagem>,
    /// Há mensagens antes da primeira?
    pub tem_mais: bool,
}

pub struct Mensagens {
    itens: Vec<Mensagem>,
    tem_mais: bool,
    /// Primeira não lida e quantas eram ao abrir. Fica até a pessoa sair da conversa.
    divisor: Option<(String, i64)>,
    /// Recebidas enquanto a pessoa lia mais acima.
    pub abaixo: usize,
}

/// O que a lista da tela precisa trocar depois de uma releitura.
#[derive(Debug, PartialEq)]
pub struct Troca {
    pub saem: Range<usize>,
    pub entram: usize,
    /// Posições, já depois da troca, que podem ter mudado de altura.
    pub mudaram: Range<usize>,
    /// Ids das que entraram no fim da conversa.
    pub chegaram: Vec<String>,
    pub recebidas: usize,
}

impl Mensagens {
    pub fn abre(pagina: Pagina, nao_lidas: i64) -> Self {
        let divisor = primeira_nao_lida(&pagina.mensagens, nao_lidas).map(|ix| (pagina.mensagens[ix].id.clone(), nao_lidas));
        Self { itens: pagina.mensagens, tem_mais: pagina.tem_mais, divisor, abaixo: 0 }
    }

    pub fn itens(&self) -> &[Mensagem] {
        &self.itens
    }

    pub fn tem_mais(&self) -> bool {
        self.tem_mais
    }

    /// Quantas não lidas o divisor acima desta mensagem anuncia.
    pub fn divisor_em(&self, m: &Mensagem) -> Option<i64> {
        self.divisor.as_ref().filter(|(id, _)| *id == m.id).map(|(_, quantas)| *quantas)
    }

    pub fn posicao_do_divisor(&self) -> Option<usize> {
        self.itens.iter().position(|m| self.divisor_em(m).is_some())
    }

    /// Põe a página lida antes da primeira mensagem; devolve quantas entraram.
    pub fn antepoe(&mut self, pagina: Pagina) -> usize {
        let quantas = pagina.mensagens.len();
        self.itens.splice(0..0, pagina.mensagens);
        self.tem_mais = pagina.tem_mais;
        quantas
    }

    /// Troca tudo o que está de `desde` em diante pelo que o banco tem agora. `None`: a conversa estava vazia.
    pub fn atualiza(&mut self, desde: Option<i64>, pagina: Pagina) -> Troca {
        let base = desde.map_or(0, |em| self.itens.partition_point(|m| m.em < em));
        if desde.is_none() {
            self.tem_mais = pagina.tem_mais;
        }
        let (antigas, novas) = (&self.itens[base..], &pagina.mensagens);
        let menor = antigas.len().min(novas.len());
        let inicio = (0..menor).take_while(|&i| antigas[i].id == novas[i].id).count();
        let fim = (1..=menor - inicio).take_while(|&i| antigas[antigas.len() - i].id == novas[novas.len() - i].id).count();
        let (antigas_fim, novas_fim) = (antigas.len() - fim, novas.len() - fim);

        // A vizinha de baixo de um trecho trocado pode ganhar ou perder o dia e o espaço de cima.
        let trocou = antigas_fim > inicio || novas_fim > inicio;
        let vizinha = (trocou && fim > 0).then_some(novas_fim);
        let no_inicio = (0..inicio).filter(|&i| antigas[i] != novas[i]);
        let no_fim = (0..fim).filter(|&i| antigas[antigas_fim + i] != novas[novas_fim + i]).map(|i| novas_fim + i);
        let mudadas: Vec<usize> = no_inicio.chain(no_fim).chain(vizinha).map(|i| base + i).collect();
        let mudaram = mudadas.iter().min().map_or(0..0, |&de| de..mudadas.iter().max().map_or(de, |&ate| ate + 1));

        let conhecidas: HashSet<&str> = antigas.iter().map(|m| m.id.as_str()).collect();
        let chegaram: Vec<&Mensagem> = if fim == 0 { novas[inicio..].iter().filter(|m| !conhecidas.contains(m.id.as_str())).collect() } else { Vec::new() };
        let troca = Troca {
            saem: base + inicio..base + antigas_fim,
            entram: novas_fim - inicio,
            mudaram,
            recebidas: chegaram.iter().filter(|m| m.recebida()).count(),
            chegaram: chegaram.iter().map(|m| m.id.clone()).collect(),
        };
        self.itens.splice(base.., pagina.mensagens);
        troca
    }
}

/// Da mais nova para trás, conta só as recebidas. Se há menos do que `quantas`, fica na recebida mais antiga.
fn primeira_nao_lida(itens: &[Mensagem], quantas: i64) -> Option<usize> {
    let quantas = usize::try_from(quantas).ok()?;
    itens.iter().enumerate().rev().filter(|(_, m)| m.recebida()).take(quantas).last().map(|(ix, _)| ix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, em: i64) -> Mensagem {
        Mensagem { id: id.into(), em, minha: id.starts_with('m'), sistema: id.starts_with('s'), ..Default::default() }
    }

    fn pagina(mensagens: Vec<Mensagem>) -> Pagina {
        Pagina { mensagens, tem_mais: false }
    }

    fn aberta(ids: &[(&str, i64)], nao_lidas: i64) -> Mensagens {
        Mensagens::abre(Pagina { mensagens: ids.iter().map(|(id, em)| m(id, *em)).collect(), tem_mais: true }, nao_lidas)
    }

    fn ids(c: &Mensagens) -> Vec<&str> {
        c.itens().iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn divisor_conta_so_as_recebidas() {
        let conversa = [("a", 1), ("b", 2), ("m1", 3), ("c", 4), ("s1", 5), ("d", 6)];
        for (nao_lidas, esperado) in [(0, None), (-1, None), (1, Some(5)), (2, Some(3)), (3, Some(1)), (50, Some(0))] {
            assert_eq!(aberta(&conversa, nao_lidas).posicao_do_divisor(), esperado, "{nao_lidas}");
        }
        assert_eq!(aberta(&[("m1", 1)], 2).posicao_do_divisor(), None, "nenhuma recebida");
    }

    #[test]
    fn divisor_acompanha_a_mensagem() {
        let mut c = aberta(&[("b", 2), ("c", 3)], 1);
        assert_eq!(c.antepoe(pagina(vec![m("a", 1)])), 1);
        assert_eq!(ids(&c), ["a", "b", "c"]);
        assert!(!c.tem_mais());
        c.atualiza(Some(1), pagina(vec![m("a", 1), m("b", 2), m("c", 3), m("d", 4)]));
        assert_eq!(c.posicao_do_divisor(), Some(2));
    }

    #[test]
    fn mensagem_nova_entra_no_fim() {
        let mut c = aberta(&[("a", 1), ("b", 2)], 0);
        let t = c.atualiza(Some(1), pagina(vec![m("a", 1), m("b", 2), m("m1", 3), m("c", 4)]));
        assert_eq!(t, Troca { saem: 2..2, entram: 2, mudaram: 0..0, chegaram: vec!["m1".into(), "c".into()], recebidas: 1 });
    }

    #[test]
    fn mudanca_no_meio_mede_de_novo_so_o_que_mudou() {
        let mut c = aberta(&[("a", 1), ("m1", 2), ("b", 3)], 0);
        let lida = Mensagem { entrega: Some(Entrega::Lida), ..m("m1", 2) };
        let t = c.atualiza(Some(1), pagina(vec![m("a", 1), lida, m("b", 3)]));
        assert_eq!((t.saem, t.entram, t.mudaram), (3..3, 0, 1..2));
        assert_eq!(c.itens()[1].entrega, Some(Entrega::Lida));
    }

    #[test]
    fn apagada_e_atrasada_mexem_na_vizinha() {
        let mut c = aberta(&[("a", 1), ("b", 2), ("c", 4)], 0);
        let t = c.atualiza(Some(1), pagina(vec![m("a", 1), m("c", 4)]));
        assert_eq!((t.saem, t.entram, t.mudaram), (1..2, 0, 1..2));
        let t = c.atualiza(Some(1), pagina(vec![m("a", 1), m("x", 3), m("c", 4)]));
        assert_eq!((t.saem, t.entram, t.mudaram), (1..1, 1, 2..3));
        assert!(t.chegaram.is_empty(), "atrasada não conta como nova no fim");
    }

    #[test]
    fn releitura_preserva_as_anteriores_que_chegaram_no_meio() {
        let mut c = aberta(&[("c", 3)], 0);
        c.antepoe(pagina(vec![m("a", 1), m("b", 2)]));
        let t = c.atualiza(Some(3), pagina(vec![m("c", 3), m("d", 4)]));
        assert_eq!(ids(&c), ["a", "b", "c", "d"]);
        assert_eq!((t.saem, t.entram), (3..3, 1));
    }

    #[test]
    fn conversa_vazia_recebe_a_primeira() {
        let mut c = Mensagens::abre(pagina(vec![]), 0);
        let t = c.atualiza(None, pagina(vec![m("a", 1)]));
        assert_eq!((t.saem, t.entram, t.recebidas), (0..0, 1, 1));
    }
}
