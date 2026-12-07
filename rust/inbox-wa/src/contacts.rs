//! Porte de `server/contacts.ts`: cartões de contato (vCard) recebidos e enviados.

use inbox_core::js::js_trim;
use serde::Serialize;
use whatsapp_rust::waproto::whatsapp as wa;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Phone {
    pub number: String,
    pub wa: Option<String>,
}

/// `ContactCard` do contacts.ts (o JSON gravado em `contacts`).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    pub phones: Vec<Phone>,
}

fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\'
            && let Some(&n) = it.peek()
            && matches!(n, ',' | ';' | '\\' | 'n' | 'N')
        {
            it.next();
            out.push(if n == 'n' || n == 'N' { ' ' } else { n });
            continue;
        }
        out.push(c);
    }
    js_trim(&out).to_owned()
}

/// Primeiro `waid=<dígitos>` do cabeçalho (sem diferenciar maiúsculas).
fn waid(head: &str) -> Option<String> {
    let lower = head.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("waid=") {
        let start = from + i + 5;
        let digits: String = lower[start..].chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            return Some(digits);
        }
        from = start;
    }
    None
}

/// Tira o prefixo `itemN.` (sem diferenciar maiúsculas).
fn strip_item(key: &str) -> &str {
    let b = key.as_bytes();
    if b.len() > 5 && key.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("item")) {
        let digits = b[4..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && b.get(4 + digits) == Some(&b'.') {
            return &key[5 + digits..];
        }
    }
    key
}

/// Lê nome e telefones do vCard. `wa` = número com WhatsApp (só dígitos).
pub fn parse_vcard(vcard: &str, fallback_name: &str) -> Card {
    // Linhas dobradas (começam com espaço ou tab) continuam a anterior.
    let unfolded = vcard.replace("\r\n ", "").replace("\r\n\t", "").replace("\n ", "").replace("\n\t", "");
    let mut name = String::new();
    let mut structured = String::new();
    let mut phones = Vec::new();
    for line in unfolded.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(colon) = line.find(':') else { continue };
        let (head, value) = (&line[..colon], &line[colon + 1..]);
        let key = strip_item(head.split(';').next().unwrap_or("")).to_uppercase();
        match key.as_str() {
            "FN" => name = unescape(value),
            "N" => structured = value.split(';').filter(|p| !p.is_empty()).rev().map(unescape).collect::<Vec<_>>().join(" "),
            "TEL" => {
                let number = js_trim(value);
                if !number.is_empty() {
                    phones.push(Phone { number: number.to_owned(), wa: waid(head) });
                }
            }
            _ => {}
        }
    }
    let name = [name.as_str(), structured.as_str(), fallback_name, phones.first().map(|p| p.number.as_str()).unwrap_or("")]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Contato")
        .to_owned();
    Card { name, phones }
}

fn escape(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 4);
    for c in v.chars() {
        match c {
            '\\' | ',' | ';' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

/// vCard 3.0 no formato que o WhatsApp reconhece (waid liga o botão "Conversar").
pub fn build_vcard(name: &str, phone: &str) -> String {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    format!("BEGIN:VCARD\nVERSION:3.0\nFN:{}\nTEL;type=CELL;type=VOICE;waid={digits}:+{digits}\nEND:VCARD", escape(name))
}

/// Contatos da mensagem (um ou vários); None se não for mensagem de contato.
pub fn extract_contacts(c: &wa::Message) -> Option<Vec<Card>> {
    if let Some(one) = c.contact_message.as_option()
        && let Some(v) = one.vcard.as_deref().filter(|v| !v.is_empty())
    {
        return Some(vec![parse_vcard(v, one.display_name.as_deref().unwrap_or(""))]);
    }
    let many = &c.contacts_array_message.as_option()?.contacts;
    let list: Vec<Card> = many
        .iter()
        .filter_map(|x| x.vcard.as_deref().filter(|v| !v.is_empty()).map(|v| parse_vcard(v, x.display_name.as_deref().unwrap_or(""))))
        .collect();
    (!list.is_empty()).then_some(list)
}
