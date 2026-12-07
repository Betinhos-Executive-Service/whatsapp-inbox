//! Posição da frota na Infleet (GraphQL); porte de `server/vigilancia/infleet.ts`.

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde_json::{Value, json};

use super::geo::fetch_error;
use super::tipos::Posicao;
use crate::js::{normalize_numbers, parse_iso, slice};

const ENDPOINT: &str = "https://api.infleet.com.br/v1/graphql";
const CAMPOS: &str = "id plate displayName driver { id name } location { latitude longitude address speed ignition fixTime }";
const PAGINA: usize = 100;
const MAX_PAGINAS: usize = 50;
const TIMEOUT: Duration = Duration::from_millis(15_000);

#[async_trait]
pub trait FrotaFonte: Send + Sync {
    async fn frota(&self) -> Result<HashMap<String, Posicao>, String>;
}

pub fn normalizar_placa(s: Option<&str>) -> String {
    s.unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase()
}

pub struct InfleetCliente {
    client: Client,
    token: String,
    pub endpoint: String,
}

impl InfleetCliente {
    pub fn new(client: Client, token: impl Into<String>) -> Self {
        Self { client, token: token.into(), endpoint: ENDPOINT.into() }
    }

    /// Consulta de uma página (separada para o teste de paridade).
    pub fn consulta() -> String {
        format!("query($offset:Int){{ listVehicles(limit:{PAGINA}, offset:$offset){{ {CAMPOS} }} }}")
    }

    /// Posição atual de toda a frota, indexada pela placa normalizada. Veículos sem posição ficam de fora.
    pub async fn frota(&self) -> Result<HashMap<String, Posicao>, String> {
        let mut frota = HashMap::new();
        for pagina in 0..MAX_PAGINAS {
            let d = self.gql(&Self::consulta(), json!({ "offset": pagina * PAGINA })).await?;
            let lista = d.get("listVehicles").and_then(Value::as_array).cloned().unwrap_or_default();
            for v in &lista {
                let placa = v.get("plate").and_then(Value::as_str).filter(|p| !p.is_empty());
                let l = v.get("location").filter(|l| l.is_object());
                let (Some(placa), Some(l)) = (placa, l) else { continue };
                let Some(fix_at) = l.get("fixTime").and_then(Value::as_str).and_then(parse_iso) else { continue };
                frota.insert(
                    normalizar_placa(Some(placa)),
                    Posicao {
                        placa: placa.to_string(),
                        lat: l.get("latitude").and_then(Value::as_f64).unwrap_or(f64::NAN),
                        lon: l.get("longitude").and_then(Value::as_f64).unwrap_or(f64::NAN),
                        endereco: l.get("address").and_then(Value::as_str).map(String::from),
                        velocidade_kmh: l.get("speed").and_then(Value::as_f64).unwrap_or(0.0),
                        ignicao: l.get("ignition").and_then(Value::as_bool).unwrap_or(false),
                        fix_at,
                        motorista: v.pointer("/driver/name").and_then(Value::as_str).map(String::from),
                    },
                );
            }
            if lista.len() < PAGINA {
                return Ok(frota);
            }
        }
        Err("Infleet: paginação excedeu 50 páginas".into())
    }

    async fn gql(&self, query: &str, variables: Value) -> Result<Value, String> {
        let res = self
            .client
            .post(&self.endpoint)
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", self.token))
            .body(json!({ "query": query, "variables": variables }).to_string())
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| fetch_error(&e))?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or_else(|_| json!({}));
        let errors = body.get("errors").filter(|e| !matches!(e, Value::Null | Value::Bool(false)));
        let data = body.get("data").filter(|d| !matches!(d, Value::Null | Value::Bool(false)));
        if !status.is_success() || errors.is_some() || data.is_none() {
            let texto = normalize_numbers(errors.cloned().unwrap_or_else(|| body.clone())).to_string();
            return Err(format!("Infleet HTTP {}: {}", status.as_u16(), slice(&texto, 300)));
        }
        Ok(data.unwrap().clone())
    }
}

#[async_trait]
impl FrotaFonte for InfleetCliente {
    async fn frota(&self) -> Result<HashMap<String, Posicao>, String> {
        InfleetCliente::frota(self).await
    }
}
