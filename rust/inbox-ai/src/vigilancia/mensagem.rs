//! Texto dos avisos da vigilância (porte de `server/vigilancia/mensagem.ts`).

use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::tipos::{Avaliacao, Nivel};
use crate::http::{self, Retry, Transport};
use crate::js::{fmt_num, hora, normalize_numbers, trim};
use crate::pricing::TokenUsage;

pub const MODELO: &str = "claude-opus-5-5";
const MAX_LINHAS: usize = 12;
pub const SEM_CHAVE: &str = "Chave da API da Anthropic não configurada.";

pub const SISTEMA: &str = r#"Você redige avisos curtos para o grupo de operação da Betinhos Executive Service (transporte executivo) no WhatsApp.
Receberá, em JSON, os fatos de uma ordem de serviço (OS) e o nível de risco já decidido pelo sistema. Não reavalie o risco nem invente dados: use só o que está nos fatos.
Formato WhatsApp: primeira linha em *negrito* com o emoji do nível e o número da OS; depois marcadores "•" com cliente/passageiro, motorista/placa, embarque (horário e endereço) e a situação do carro (onde está, previsão de chegada, folga ou atraso em minutos). Termine com uma frase curta do que a operação deve fazer agora (ex.: ligar para o motorista, avisar o cliente, escalar outro carro).
Níveis e emojis: atraso ⚠️ "Risco de atraso"; atencao 🕒 "Atenção"; sem_sinal 📵 "Sem sinal"; parado 🛑 "Carro parado"; sem_programacao ❗ "Sem programação"; ok ✅ "Normalizou".
Tom humano, preciso e seguro. Sem saudação, sem introdução, sem explicar o que você é. Horários no formato HH:MM (fuso de São Paulo já aplicado nos fatos). Quando "semTransito" for true, diga que o tempo é sem trânsito. No máximo 6 linhas. Responda só com a mensagem."#;

fn titulo(n: Nivel) -> &'static str {
    match n {
        Nivel::Atraso => "*⚠️ Risco de atraso — ",
        Nivel::Atencao => "*🕒 Atenção — ",
        Nivel::SemSinal => "*📵 Sem sinal — ",
        Nivel::Parado => "*🛑 Carro parado — ",
        Nivel::SemProgramacao => "*❗ Sem programação — ",
        Nivel::Ok => "*✅ Normalizou — ",
    }
}

fn ou<'a>(v: &'a Option<String>, padrao: &'a str) -> &'a str {
    v.as_deref().unwrap_or(padrao)
}

/// Mensagem fixa com os mesmos fatos, usada quando a API não responde.
pub fn template_reserva(av: &Avaliacao) -> String {
    let (nivel, f) = (av.nivel, &av.fatos);
    let mut linhas = vec![
        format!("{}{}*", titulo(nivel), f.os),
        format!("• Cliente: {} · Passageiro: {}", ou(&f.cliente, "—"), ou(&f.passageiros, "—")),
        format!("• Motorista: {} · Placa {}", ou(&f.motorista, "—"), ou(&f.placa, "—")),
        format!("• Embarque {} em {}", hora(f.saida_at), ou(&f.embarque, "endereço não informado")),
    ];
    let transito = if f.sem_transito { "sem trânsito" } else { "com trânsito" };
    let interroga = |n: Option<String>| n.unwrap_or_else(|| "?".into());
    if nivel == Nivel::SemSinal && let Some(p) = &f.posicao {
        linhas.push(format!("• Última posição em {}, sem atualizar há {} min", ou(&p.endereco, "local desconhecido"), p.minutos_sem_atualizar));
    } else if nivel == Nivel::Parado && let Some(p) = &f.posicao {
        linhas.push(format!(
            "• Carro em {}, parado há {} min a {} km do embarque",
            ou(&p.endereco, "local desconhecido"),
            interroga(f.parado_ha_min.map(|m| m.to_string())),
            interroga(f.distancia_km.map(fmt_num))
        ));
    } else if nivel == Nivel::SemProgramacao {
        let falta = if f.motorista.as_deref().is_none_or(str::is_empty) && f.placa.as_deref().is_none_or(str::is_empty) {
            "motorista e veículo"
        } else if f.motorista.as_deref().is_none_or(str::is_empty) {
            "motorista"
        } else {
            "veículo"
        };
        linhas.push(format!("• Faltam {} min e a OS está sem {falta}", f.faltam_min));
    } else if let (Some(chegada), Some(folga), Some(p)) = (f.chegada_at, f.folga_min, &f.posicao) {
        let texto = if folga < 0 { format!("{} min de atraso", -folga) } else { format!("{folga} min de folga") };
        linhas.push(format!("• Carro em {}, previsão {} ({texto}, {transito})", ou(&p.endereco, "local desconhecido"), hora(chegada)));
    }
    linhas.join("\n")
}

/// Texto da mensagem do usuário enviada ao Claude: os fatos em JSON com indentação de 1 espaço.
pub fn fatos_json(av: &Avaliacao) -> String {
    let f = &av.fatos;
    let opt_s = |v: &Option<String>| v.as_ref().map_or(Value::Null, |s| json!(s));
    let mut o = Map::new();
    o.insert("nivel".into(), json!(av.nivel.as_str()));
    o.insert("os".into(), json!(f.os));
    o.insert("cliente".into(), opt_s(&f.cliente));
    o.insert("passageiros".into(), opt_s(&f.passageiros));
    o.insert("motorista".into(), opt_s(&f.motorista));
    o.insert("placa".into(), opt_s(&f.placa));
    o.insert("embarque".into(), opt_s(&f.embarque));
    o.insert("saidaAt".into(), json!(f.saida_at));
    o.insert("faltamMin".into(), json!(f.faltam_min));
    o.insert(
        "posicao".into(),
        f.posicao.as_ref().map_or(Value::Null, |p| json!({ "endereco": opt_s(&p.endereco), "minutosSemAtualizar": p.minutos_sem_atualizar, "velocidadeKmh": p.velocidade_kmh })),
    );
    o.insert("distanciaKm".into(), f.distancia_km.map_or(Value::Null, |d| json!(d)));
    o.insert("trajetoMin".into(), f.trajeto_min.map_or(Value::Null, |d| json!(d)));
    o.insert("chegadaAt".into(), f.chegada_at.map_or(Value::Null, |d| json!(d)));
    o.insert("folgaMin".into(), f.folga_min.map_or(Value::Null, |d| json!(d)));
    o.insert("semTransito".into(), json!(f.sem_transito));
    o.insert("paradoHaMin".into(), f.parado_ha_min.map_or(Value::Null, |d| json!(d)));
    o.insert("saida".into(), json!(hora(f.saida_at)));
    o.insert("chegadaPrevista".into(), f.chegada_at.map_or(Value::Null, |c| json!(hora(c))));
    let v = normalize_numbers(Value::Object(o));
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    v.serialize(&mut ser).expect("json");
    String::from_utf8(buf).expect("utf8")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Redacao {
    pub texto: String,
    pub usage: Option<TokenUsage>,
    pub reserva: bool,
    pub erro: Option<String>,
}

#[derive(Clone)]
pub struct Redator {
    client: Client,
    api_key: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// Só para testes; padrão `ANTHROPIC_BASE_URL` ou a API oficial.
    pub api_base: Option<String>,
    pub retry: Retry,
    pub timeout: Duration,
}

impl Redator {
    pub fn new(client: Client, api_key: Arc<dyn Fn() -> Option<String> + Send + Sync>) -> Self {
        Self { client, api_key, api_base: None, retry: Retry::anthropic(1), timeout: Duration::from_millis(20_000) }
    }

    /// Corpo enviado à API de mensagens (separado para o teste de paridade).
    pub fn corpo(av: &Avaliacao) -> Value {
        json!({
            "model": MODELO,
            "max_tokens": 1024,
            "cache_control": { "type": "ephemeral" },
            "system": SISTEMA,
            "messages": [{ "role": "user", "content": fatos_json(av) }],
            "output_config": { "effort": "low" },
            "fallbacks": "default",
        })
    }

    pub async fn redigir(&self, av: &Avaliacao) -> Redacao {
        let reserva = template_reserva(av);
        let Some(key) = (self.api_key)().filter(|k| !k.is_empty()) else {
            return Redacao { texto: reserva, usage: None, reserva: true, erro: Some(SEM_CHAVE.into()) };
        };
        let falha = |usage: Option<TokenUsage>, erro: String| Redacao { texto: reserva.clone(), usage, reserva: true, erro: Some(erro) };
        let base = self.api_base.clone().or_else(|| std::env::var("ANTHROPIC_BASE_URL").ok().filter(|v| !v.is_empty())).unwrap_or_else(|| "https://api.anthropic.com".into());
        let url = format!("{}/v1/messages?beta=true", base.trim_end_matches('/'));
        let body = Self::corpo(av).to_string();
        let reply = http::send(
            || {
                self.client
                    .post(&url)
                    .header("x-api-key", &key)
                    .header("anthropic-version", "2023-06-01")
                    .header("anthropic-beta", "server-side-fallback-2026-07-01")
                    .header("content-type", "application/json")
                    .header("accept", "application/json")
                    .body(body.clone())
            },
            self.timeout,
            self.retry,
        )
        .await;
        let reply = match reply {
            Ok(r) => r,
            Err(Transport::Timeout) => return falha(None, "Request timed out.".into()),
            Err(Transport::Connection) => return falha(None, "Connection error.".into()),
        };
        if !reply.ok() {
            return falha(None, http::anthropic_error(reply.status, &reply.body));
        }
        let res: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
        let n = |k: &str| res.pointer(&format!("/usage/{k}")).and_then(Value::as_f64).unwrap_or(0.0) as i64;
        let cached = n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        let usage = TokenUsage { input_tokens: n("input_tokens") + cached, output_tokens: n("output_tokens"), cached_tokens: n("cache_read_input_tokens") };
        if res.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
            return falha(Some(usage), "O Claude recusou redigir o aviso.".into());
        }
        let texto: String = res
            .get("content")
            .and_then(Value::as_array)
            .map(|c| c.iter().map(|b| if b.get("type").and_then(Value::as_str) == Some("text") { b.get("text").and_then(Value::as_str).unwrap_or("") } else { "" }).collect())
            .unwrap_or_default();
        let texto = trim(&texto).to_string();
        if texto.is_empty() {
            return falha(Some(usage), "O Claude não respondeu.".into());
        }
        if texto.split('\n').count() > MAX_LINHAS {
            return falha(Some(usage), "Resposta longa demais.".into());
        }
        Redacao { texto, usage: Some(usage), reserva: false, erro: None }
    }
}
