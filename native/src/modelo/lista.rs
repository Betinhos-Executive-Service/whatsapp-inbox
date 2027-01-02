//! Lista de conversas: ordem, filtro de status, busca e a mudança de uma conversa só.
use crate::dados::Conversa;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Aberta,
    Aguardando,
    Resolvida,
}

impl Status {
    pub const TODOS: [Self; 3] = [Self::Aberta, Self::Aguardando, Self::Resolvida];

    pub fn do_banco(s: &str) -> Self {
        match s {
            "aguardando" => Self::Aguardando,
            "resolvida" => Self::Resolvida,
            _ => Self::Aberta,
        }
    }

    pub fn nome(self) -> &'static str {
        match self {
            Self::Aberta => "Abertas",
            Self::Aguardando => "Aguardando",
            Self::Resolvida => "Resolvidas",
        }
    }
}

pub type Visiveis = Rc<Vec<Rc<Conversa>>>;

#[derive(Default)]
pub struct Lista {
    /// Todas as conversas, já na ordem da tela.
    todas: Vec<Rc<Conversa>>,
    visiveis: Visiveis,
    contagem: [usize; 3],
    status: Status,
    busca: String,
}

impl Lista {
    pub fn visiveis(&self) -> &Visiveis {
        &self.visiveis
    }

    pub fn vazia(&self) -> bool {
        self.todas.is_empty()
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn busca(&self) -> &str {
        &self.busca
    }

    /// Quantas conversas da busca atual há em cada status.
    pub fn quantas(&self, status: Status) -> usize {
        self.contagem[status as usize]
    }

    pub fn conversa(&self, jid: &str) -> Option<&Rc<Conversa>> {
        self.todas.iter().find(|c| c.jid == jid)
    }

    pub fn posicao(&self, jid: &str) -> Option<usize> {
        self.visiveis.iter().position(|c| c.jid == jid)
    }

    pub fn substitui(&mut self, conversas: Vec<Conversa>, agora: i64) {
        self.todas = conversas.into_iter().map(Rc::new).collect();
        self.recalcula(agora);
    }

    pub fn atualiza(&mut self, jid: &str, conversa: Option<Conversa>, agora: i64) {
        self.todas.retain(|c| c.jid != jid);
        self.todas.extend(conversa.map(Rc::new));
        self.recalcula(agora);
    }

    pub fn filtra(&mut self, status: Status, agora: i64) {
        self.status = status;
        self.recalcula(agora);
    }

    pub fn procura(&mut self, busca: &str, agora: i64) {
        self.busca = busca.trim().to_string();
        self.recalcula(agora);
    }

    fn recalcula(&mut self, agora: i64) {
        // Fixadas primeiro, a última fixada no topo; o resto por horário, como no app atual.
        self.todas.sort_by_key(|c| (c.fixada_em.is_none(), Reverse(c.fixada_em), Reverse(c.em)));
        let busca = Busca::nova(&self.busca);
        self.contagem = [0; 3];
        let mut visiveis = Vec::new();
        for c in self.todas.iter().filter(|c| busca.acha(c)) {
            // Conversa adiada só volta quando o lembrete vence, a não ser que já esteja resolvida.
            if c.status != Status::Resolvida && c.adiada_ate.is_some_and(|ate| ate > agora) {
                continue;
            }
            self.contagem[c.status as usize] += 1;
            if c.status == self.status {
                visiveis.push(c.clone());
            }
        }
        self.visiveis = Rc::new(visiveis);
    }
}

struct Busca {
    texto: String,
    digitos: String,
}

impl Busca {
    fn nova(busca: &str) -> Self {
        let so_telefone = busca.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || "()+.-".contains(c));
        // Menos de quatro dígitos achariam quase todo telefone.
        let digitos = Some(so_digitos(busca)).filter(|d| so_telefone && d.len() >= 4).unwrap_or_default();
        Self { texto: normaliza(busca), digitos }
    }

    fn acha(&self, c: &Conversa) -> bool {
        self.texto.is_empty() || c.procura.contains(&self.texto) || (!self.digitos.is_empty() && c.digitos.contains(&self.digitos))
    }
}

/// Minúsculas e sem acento: "assuncao" acha "Assunção".
pub fn normaliza(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}

pub fn so_digitos(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Quantas linhas a lista precisa andar para o que está na tela ficar parado quando a ordem muda. `topo` é a
/// primeira linha visível e `quantas` cabem na tela. Vale o deslocamento da maioria: quem subiu não conta.
pub fn deslocamento(antes: &[Rc<Conversa>], depois: &[Rc<Conversa>], topo: usize, quantas: usize) -> isize {
    let lugar: HashMap<&str, usize> = depois.iter().enumerate().map(|(ix, c)| (c.jid.as_str(), ix)).collect();
    let mut votos: Vec<(isize, usize)> = Vec::new();
    for (ix, c) in antes.iter().enumerate().skip(topo).take(quantas) {
        let Some(&novo) = lugar.get(c.jid.as_str()) else { continue };
        let andou = novo as isize - ix as isize;
        match votos.iter_mut().find(|v| v.0 == andou) {
            Some(v) => v.1 += 1,
            None => votos.push((andou, 1)),
        }
    }
    votos.into_iter().reduce(|a, b| if b.1 > a.1 { b } else { a }).map_or(0, |v| v.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversa(n: i64) -> Conversa {
        let nome = format!("Fictício {n}");
        Conversa { jid: n.to_string(), procura: normaliza(&nome), nome, em: 1000 - n, ..Default::default() }
    }

    fn lista(n: i64) -> Lista {
        let mut l = Lista::default();
        l.substitui((0..n).map(conversa).collect(), 0);
        l
    }

    fn jids(l: &Lista) -> Vec<&str> {
        l.visiveis().iter().map(|c| c.jid.as_str()).collect()
    }

    #[test]
    fn mensagem_nova_sobe_so_a_propria_linha() {
        let mut l = lista(6);
        let antes = l.visiveis().clone();
        l.atualiza("4", Some(Conversa { em: 2000, nao_lidas: 1, ..conversa(4) }), 0);
        assert_eq!(jids(&l), ["4", "0", "1", "2", "3", "5"]);
        assert_eq!(l.visiveis()[0].nao_lidas, 1);
        for c in antes.iter().filter(|c| c.jid != "4") {
            assert!(l.visiveis().iter().any(|d| Rc::ptr_eq(c, d)), "a conversa {} não podia mudar", c.jid);
        }
        // No topo nada desce; com a lista rolada, o que está na tela anda uma linha para continuar parado.
        assert_eq!(deslocamento(&antes, l.visiveis(), 1, 3), 1);
        assert_eq!(deslocamento(&antes, l.visiveis(), 5, 3), 0);
    }

    #[test]
    fn mensagem_nova_passa_abaixo_das_fixadas() {
        let mut l = lista(3);
        l.atualiza("2", Some(Conversa { fixada_em: Some(10), ..conversa(2) }), 0);
        l.atualiza("1", Some(Conversa { fixada_em: Some(20), ..conversa(1) }), 0);
        l.atualiza("9", Some(Conversa { em: 9000, ..conversa(9) }), 0);
        assert_eq!(jids(&l), ["1", "2", "9", "0"]);
    }

    #[test]
    fn conversa_arquivada_sai_da_lista() {
        let mut l = lista(3);
        l.atualiza("1", None, 0);
        assert_eq!(jids(&l), ["0", "2"]);
        assert!(l.conversa("1").is_none());
    }

    #[test]
    fn filtro_de_status_e_contagem() {
        let mut l = lista(4);
        l.atualiza("1", Some(Conversa { status: Status::Aguardando, ..conversa(1) }), 0);
        l.atualiza("2", Some(Conversa { status: Status::Resolvida, adiada_ate: Some(50), ..conversa(2) }), 0);
        l.atualiza("3", Some(Conversa { adiada_ate: Some(50), ..conversa(3) }), 0);
        assert_eq!(Status::TODOS.map(|s| l.quantas(s)), [1, 1, 1]);
        l.filtra(Status::Resolvida, 0);
        assert_eq!(jids(&l), ["2"]);
        // Passado o horário, a adiada volta.
        l.filtra(Status::Aberta, 60);
        assert_eq!(jids(&l), ["0", "3"]);
    }

    #[test]
    fn busca_por_nome_sem_acento_e_por_telefone() {
        let mut l = lista(3);
        l.atualiza("2", Some(Conversa { nome: "Assunção".into(), procura: normaliza("Assunção"), digitos: "551239111007".into(), ..conversa(2) }), 0);
        for busca in ["assuncao", "  ASSUNÇÃO ", "(12) 3911-1007", "1007"] {
            l.procura(busca, 0);
            assert_eq!(jids(&l), ["2"], "{busca}");
        }
        for busca in ["zzz", "100", "1007 assuncao"] {
            l.procura(busca, 0);
            assert!(l.visiveis().is_empty(), "{busca}");
        }
        l.procura("", 0);
        assert_eq!(l.visiveis().len(), 3);
    }
}
