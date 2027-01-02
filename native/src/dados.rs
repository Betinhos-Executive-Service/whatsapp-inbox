//! Leitura do `inbox.db` do app atual, sempre em modo somente leitura.
use crate::modelo::conversa::{Entrega, Mensagem, Pagina};
use crate::modelo::lista::{Status, normaliza, so_digitos};
use anyhow::Result;
use inbox_core::schema::{CHAT_BASE_SELECT, MESSAGE_COLUMNS, NOT_LOCKED};
use inbox_core::store::{decorate, person_name, query_rows, to_chat};
use inbox_core::types::Chat;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, ToSql, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Default)]
pub struct Conversa {
    pub jid: String,
    pub nome: String,
    pub resumo: String,
    pub em: i64,
    pub nao_lidas: i64,
    pub marcada_nao_lida: bool,
    pub status: Status,
    pub fixada_em: Option<i64>,
    pub adiada_ate: Option<i64>,
    pub foto: Option<PathBuf>,
    /// Nome em minúsculas e sem acento, para a busca.
    pub procura: String,
    /// Telefone só com dígitos, para a busca.
    pub digitos: String,
}

impl Conversa {
    /// Tem mensagem não lida ou foi marcada assim de propósito?
    pub fn nao_lida(&self) -> bool {
        self.nao_lidas > 0 || self.marcada_nao_lida
    }
}

#[derive(Debug, PartialEq)]
pub enum Falha {
    /// Outro Inbox (o app atual ou outro nativo) segura a pasta.
    JaAberto,
    Ausente,
    Ocupado,
    ComSenha,
    Outra(String),
}

impl From<rusqlite::Error> for Falha {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Falha::Ocupado,
            _ => Falha::Outra(e.to_string()),
        }
    }
}

impl From<anyhow::Error> for Falha {
    fn from(e: anyhow::Error) -> Self {
        e.downcast::<rusqlite::Error>().map_or_else(|e| Falha::Outra(e.to_string()), Falha::from)
    }
}

/// Pasta da conta ativa: `accounts.json` do app ou, sem ele, a pasta `data` de sempre.
pub fn pasta_da_conta(usuario: &Path) -> PathBuf {
    let registro = std::fs::read_to_string(usuario.join("accounts.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    registro
        .and_then(|r| {
            let contas = r["accounts"].as_array()?;
            let conta = contas.iter().find(|a| a["id"] == r["active"]).or(contas.first())?;
            Some(PathBuf::from(conta["dataDir"].as_str()?))
        })
        .unwrap_or_else(|| usuario.join("data"))
}

pub fn pasta_do_usuario() -> PathBuf {
    std::env::var_os("INBOX_USER_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("WhatsApp Inbox"))
}

fn abre(pasta: &Path) -> Result<Connection, Falha> {
    let arquivo = pasta.join("inbox.db");
    if !arquivo.exists() {
        return Err(Falha::Ausente);
    }
    let conn = Connection::open_with_flags(arquivo, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(Duration::from_millis(250))?;
    Ok(conn)
}

/// Trancadas e arquivadas ficam fora da lista, como no app atual.
const NA_LISTA: &str = "c.last_at > 0 and c.archived = 0 and c.jid not in (select jid from locked_jids)";

/// O protótipo não tem a tela de senha; sem ela, não mostra dados de quem protegeu o app.
pub fn sem_senha(usuario: &Path) -> Result<(), Falha> {
    if usuario.join(inbox_server::lock::FILE).exists() { Err(Falha::ComSenha) } else { Ok(()) }
}

/// Todas as conversas da lista; quem ordena é o `modelo`.
pub fn conversas(usuario: &Path, pasta: &Path) -> Result<Vec<Conversa>, Falha> {
    sem_senha(usuario)?;
    let conn = abre(pasta)?;
    let mut fotos: HashMap<String, String> = conn
        .prepare("select jid, file from photos where file is not null")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut stmt = conn.prepare(&format!("{CHAT_BASE_SELECT} where {NA_LISTA}"))?;
    let linhas = stmt.query_map([], to_chat)?;
    linhas
        .map(|chat| {
            let chat = chat?;
            let foto = fotos.remove(&chat.jid);
            Ok(monta(pasta, chat, foto))
        })
        .collect()
}

/// Uma conversa só, para a mudança que não relê a lista; `None` se ela saiu da lista.
pub fn conversa(pasta: &Path, jid: &str) -> Result<Option<Conversa>, Falha> {
    let conn = abre(pasta)?;
    let chat = conn.query_row(&format!("{CHAT_BASE_SELECT} where {NA_LISTA} and c.jid = ?"), [jid], to_chat).optional()?;
    let foto = conn.query_row("select file from photos where jid = ? and file is not null", [jid], |r| r.get(0)).optional()?;
    Ok(chat.map(|c| monta(pasta, c, foto)))
}

fn monta(pasta: &Path, c: Chat, foto: Option<String>) -> Conversa {
    let texto = uma_linha(&c.last_text.unwrap_or_default().chars().take(200).collect::<String>());
    let nome = uma_linha(&c.name);
    Conversa {
        foto: foto.map(|f| pasta.join("photos").join(f)),
        resumo: if c.last_from_me && !texto.is_empty() { format!("Você: {texto}") } else { texto },
        procura: normaliza(&nome),
        nome,
        digitos: so_digitos(c.phone.as_deref().unwrap_or_default()),
        jid: c.jid,
        em: c.last_at,
        nao_lidas: c.unread,
        marcada_nao_lida: c.marked_unread,
        status: Status::do_banco(&c.status),
        fixada_em: c.pinned_at,
        adiada_ate: c.snoozed_until,
    }
}

pub const PAGINA: i64 = 80;

/// Que parte da conversa ler.
#[derive(Clone)]
pub enum Trecho {
    Ultimas(i64),
    /// Uma página antes da mensagem `id`.
    Antes { em: i64, id: String },
    Desde(i64),
}

pub fn mensagens(pasta: &Path, jid: &str, trecho: &Trecho) -> Result<Pagina, Falha> {
    let conn = abre(pasta)?;
    let consulta = |filtro: &str, valores: &[&dyn ToSql]| {
        let sql = format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ?1 and {NOT_LOCKED} {filtro} order by at desc, rowid desc limit ?2");
        query_rows(&conn, &sql, valores)
    };
    let (linhas, limite) = match trecho {
        Trecho::Ultimas(quantas) => (consulta("", params![jid, quantas])?, *quantas),
        Trecho::Antes { em, id } => {
            let filtro = "and at <= ?3 and (at < ?3 or rowid < (select rowid from messages where chat_jid = ?1 and id = ?4))";
            (consulta(filtro, params![jid, PAGINA, em, id])?, PAGINA)
        }
        // Limite negativo: sem limite.
        Trecho::Desde(em) => (consulta("and at >= ?3", params![jid, -1, em])?, -1),
    };
    let tem_mais = linhas.len() as i64 == limite;
    let grupo = jid.ends_with("@g.us");
    // Num grupo, poucas pessoas assinam quase tudo.
    let mut nomes: HashMap<String, String> = HashMap::new();
    let mut mensagens = Vec::new();
    for m in decorate(&conn, jid, linhas)?.into_iter().rev() {
        let autor = match m.sender.filter(|_| grupo && !m.from_me) {
            Some(quem) if !nomes.contains_key(&quem) => {
                let nome = person_name(&conn, &quem)?;
                nomes.insert(quem, nome.clone());
                Some(nome)
            }
            Some(quem) => nomes.get(&quem).cloned(),
            None => None,
        };
        mensagens.push(Mensagem {
            id: m.id,
            sistema: m.kind == "system",
            entrega: m.ack.filter(|_| m.from_me && !m.deleted).and_then(Entrega::do_banco),
            minha: m.from_me,
            em: m.at,
            descreve: m.kind != "text",
            texto: if m.text.is_empty() { format!("[{}]", m.kind) } else { m.text },
            autor,
        });
    }
    Ok(Pagina { mensagens, tem_mais })
}

fn uma_linha(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Iniciais do avatar sem foto; mesma regra de `ui/format.ts`.
pub fn iniciais(nome: &str) -> String {
    let limpo: String = nome.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    let partes: Vec<&str> = limpo.split_whitespace().collect();
    let letra = |p: &&str| p.chars().next();
    match partes.as_slice() {
        [] => "#".into(),
        [p] => letra(p).into_iter().flat_map(char::to_uppercase).collect(),
        [p, .., u] => letra(p).into_iter().chain(letra(u)).flat_map(char::to_uppercase).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pasta(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("inbox-nativo-{}-{nome}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn com_banco(nome: &str, sql: &str) -> PathBuf {
        let p = pasta(nome);
        let arquivo = p.join("inbox.db");
        drop(inbox_core::Store::open(arquivo.to_str().unwrap()).unwrap());
        Connection::open(arquivo).unwrap().execute_batch(sql).unwrap();
        p
    }

    #[test]
    fn banco_ausente() {
        let p = pasta("ausente");
        assert_eq!(conversas(&p, &p).err(), Some(Falha::Ausente));
        assert!(!p.join("inbox.db").exists(), "ler não pode criar o banco");
    }

    #[test]
    fn banco_vazio() {
        let p = com_banco("vazio", "");
        assert!(conversas(&p, &p).unwrap().is_empty());
    }

    #[test]
    fn banco_ocupado() {
        let p = com_banco("ocupado", "pragma journal_mode = delete;");
        let dono = Connection::open(p.join("inbox.db")).unwrap();
        dono.execute_batch("begin exclusive").unwrap();
        assert_eq!(conversas(&p, &p).err(), Some(Falha::Ocupado));
        dono.execute_batch("rollback").unwrap();
        assert!(conversas(&p, &p).is_ok());
    }

    #[test]
    fn app_com_senha_nao_mostra_conversas() {
        let p = com_banco("senha", "");
        std::fs::write(p.join("app-lock.json"), "{}").unwrap();
        assert_eq!(conversas(&p, &p).err(), Some(Falha::ComSenha));
    }

    #[test]
    fn trancadas_e_arquivadas_fora_da_lista() {
        let p = com_banco(
            "ordem",
            "insert into chats (jid, saved_name, last_at, last_text, last_from_me, archived, pinned_at) values
               ('1@s.whatsapp.net', 'Antiga', 10, 'oi', 0, 0, null),
               ('2@s.whatsapp.net', 'Nova', 30, 'linha um' || char(10) || 'linha dois', 1, 0, null),
               ('3@s.whatsapp.net', 'Fixada', 5, 'oi', 0, 0, 1),
               ('4@s.whatsapp.net', 'Arquivada', 40, 'oi', 0, 1, null),
               ('5@s.whatsapp.net', 'Trancada', 50, 'segredo', 0, 0, null);
             insert into messages (chat_jid, id, raw_jid, from_me, at, text, kind) values
               ('1@s.whatsapp.net', 'b', '1@s.whatsapp.net', 0, 2, 'segunda', 'text'),
               ('1@s.whatsapp.net', 'a', '1@s.whatsapp.net', 1, 1, 'primeira', 'text'),
               ('5@s.whatsapp.net', 'c', '5@s.whatsapp.net', 0, 1, 'segredo', 'text');
             insert into locked_chats (jid) values ('5@s.whatsapp.net');",
        );
        let lista = conversas(&p, &p).unwrap();
        let mut nomes: Vec<_> = lista.iter().map(|c| c.nome.as_str()).collect();
        nomes.sort_unstable();
        assert_eq!(nomes, ["Antiga", "Fixada", "Nova"]);
        let uma = |jid| conversa(&p, jid).unwrap();
        assert_eq!(uma("2@s.whatsapp.net").unwrap().resumo, "Você: linha um linha dois");
        assert_eq!(uma("3@s.whatsapp.net").unwrap().fixada_em, Some(1));
        assert!(uma("4@s.whatsapp.net").is_none(), "arquivada");
        assert!(uma("5@s.whatsapp.net").is_none(), "trancada");
        let textos = |jid| mensagens(&p, jid, &Trecho::Ultimas(PAGINA)).unwrap().mensagens.into_iter().map(|m| m.texto).collect::<Vec<_>>();
        assert_eq!(textos("1@s.whatsapp.net"), ["primeira", "segunda"]);
        assert!(textos("5@s.whatsapp.net").is_empty());
    }

    #[test]
    fn conversa_lida_por_trechos() {
        let jid = "1@s.whatsapp.net";
        // As três primeiras têm a mesma hora: quem desempata é a ordem de gravação.
        let p = com_banco(
            "trechos",
            &format!(
                "insert into chats (jid, last_at) values ('{jid}', 200);
                 with recursive n(i) as (select 1 union all select i + 1 from n where i < 200)
                 insert into messages (chat_jid, id, raw_jid, from_me, at, text, kind, ack) select '{jid}', 'm' || i, '{jid}', i % 2, max(i, 3), 't', 'text', 4 from n;"
            ),
        );
        let le = |trecho| {
            let p = mensagens(&p, jid, &trecho).unwrap();
            (p.mensagens.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), p.tem_mais)
        };
        let ids = |de: i64, ate: i64| (de..=ate).map(|i| format!("m{i}")).collect::<Vec<_>>();
        assert_eq!(le(Trecho::Ultimas(80)), (ids(121, 200), true));
        assert_eq!(le(Trecho::Antes { em: 121, id: "m121".into() }), (ids(41, 120), true));
        assert_eq!(le(Trecho::Antes { em: 41, id: "m41".into() }), (ids(1, 40), false));
        assert_eq!(le(Trecho::Antes { em: 3, id: "m3".into() }), (ids(1, 2), false));
        assert_eq!(le(Trecho::Desde(199)), (ids(199, 200), false));
        let duas = mensagens(&p, jid, &Trecho::Desde(199)).unwrap().mensagens;
        assert_eq!((duas[0].entrega, duas[1].entrega), (Some(Entrega::Lida), None), "só as minhas têm entrega");
    }

    #[test]
    fn iniciais_do_avatar() {
        for (nome, esperado) in [("Ágata de Souza", "ÁS"), ("🚗 João", "J"), ("🎉", "#"), ("", "#")] {
            assert_eq!(iniciais(nome), esperado, "{nome}");
        }
    }

    #[test]
    fn conta_ativa() {
        let p = pasta("contas");
        assert_eq!(pasta_da_conta(&p), p.join("data"));
        std::fs::write(p.join("accounts.json"), r#"{"accounts":[{"id":"a","dataDir":"A"},{"id":"b","dataDir":"B"}],"active":"b"}"#).unwrap();
        assert_eq!(pasta_da_conta(&p), PathBuf::from("B"));
    }
}
