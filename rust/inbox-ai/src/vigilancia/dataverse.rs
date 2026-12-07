//! Consulta das OS no Dataverse (somente leitura); porte de `server/vigilancia/dataverse.ts`.

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::geo::fetch_error;
use super::tipos::OsVigiada;
use crate::js::{iso, now_ms, parse_iso, slice, trim};

#[derive(Clone, Debug)]
pub struct DataverseConfig {
    pub url: String,
    pub tenant_id: String,
    pub client_id: String,
    pub client_secret: String,
}

/// Cancelado, Cancelado com Ressalvas, Concluído.
const STATUS_FORA: [i64; 3] = [202410002, 202410010, 202410008];
const SELECT_OS: &str = "cr40f_reservadeveculosid,cr40f_id,cr40f_dataehorriodesada,cr40f_endereodesada,cr40f_passageirosetelefonedecontato,cr40f_status,_cr40f_veiculo_value";
const EXPAND_OS: &str = "cr40f_Motorista($select=cr40f_nomecompleto,new_apelido),cr40f_Cliente($select=cr40f_nomedocliente)";
const TIMEOUT: Duration = Duration::from_millis(15_000);

#[async_trait]
pub trait OsFonte: Send + Sync {
    async fn os_na_janela(&self, agora: i64, janela_min: f64) -> Result<Vec<OsVigiada>, String>;
}

/// Primeira linha de `cr40f_endereodesada` sem o `N. Nome - ` do passageiro.
pub fn extrair_embarque(texto: Option<&str>) -> Option<String> {
    let linha = texto.unwrap_or("").split('\n').map(|l| trim(l.strip_suffix('\r').unwrap_or(l))).find(|l| !l.is_empty())?;
    let digitos = linha.bytes().take_while(u8::is_ascii_digit).count();
    if digitos == 0 || !linha[digitos..].starts_with('.') {
        return Some(linha.to_string());
    }
    let resto = &linha[digitos + 1..];
    let sem_numero = resto.trim_start_matches(crate::js::is_js_space);
    let r = match sem_numero.find(" - ") {
        Some(i) => &sem_numero[i + 3..],
        None => sem_numero,
    };
    let r = trim(r);
    (!r.is_empty()).then(|| r.to_string())
}

pub fn montar_consulta_os(agora: i64, janela_min: f64) -> String {
    let ini = iso(agora);
    let fim = iso(agora + (janela_min * 60_000.0) as i64);
    let mut filtro = vec![format!("cr40f_dataehorriodesada ge {ini}"), format!("cr40f_dataehorriodesada lt {fim}")];
    filtro.extend(STATUS_FORA.iter().map(|s| format!("cr40f_status ne {s}")));
    format!("cr40f_reservadeveculos?$select={SELECT_OS}&$expand={EXPAND_OS}&$filter={}&$orderby=cr40f_dataehorriodesada asc", filtro.join(" and "))
}

pub struct DataverseCliente {
    client: Client,
    cfg: DataverseConfig,
    token_cache: tokio::sync::Mutex<Option<(String, i64)>>,
    /// Só para testes: troca `https://login.microsoftonline.com`.
    pub login_base: String,
}

impl DataverseCliente {
    pub fn new(client: Client, cfg: DataverseConfig) -> Self {
        Self { client, cfg, token_cache: tokio::sync::Mutex::new(None), login_base: "https://login.microsoftonline.com".into() }
    }

    pub async fn os_na_janela(&self, agora: i64, janela_min: f64) -> Result<Vec<OsVigiada>, String> {
        let linhas = self.get(&montar_consulta_os(agora, janela_min)).await?;
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        let mut ids_veiculo: Vec<String> = Vec::new();
        for l in &linhas {
            if let Some(v) = s(l, "_cr40f_veiculo_value").filter(|v| !v.is_empty())
                && !ids_veiculo.contains(&v)
            {
                ids_veiculo.push(v);
            }
        }
        let mut placas: HashMap<String, Option<String>> = HashMap::new();
        if !ids_veiculo.is_empty() {
            let filtro = ids_veiculo.iter().map(|id| format!("cr40f_veiculosid eq {id}")).collect::<Vec<_>>().join(" or ");
            for v in self.get(&format!("cr40f_veiculos?$select=cr40f_veiculosid,cr40f_placa&$filter={filtro}")).await? {
                if let Some(id) = s(&v, "cr40f_veiculosid") {
                    placas.insert(id, s(&v, "cr40f_placa"));
                }
            }
        }
        Ok(linhas
            .iter()
            .map(|l| {
                let motorista = l.get("cr40f_Motorista").filter(|m| m.is_object()).map(|m| s(m, "new_apelido").filter(|a| !a.is_empty()).or_else(|| s(m, "cr40f_nomecompleto"))).unwrap_or(None);
                let veiculo = s(l, "_cr40f_veiculo_value").filter(|v| !v.is_empty());
                OsVigiada {
                    id: s(l, "cr40f_reservadeveculosid").unwrap_or_default(),
                    numero: s(l, "cr40f_id"),
                    saida_at: s(l, "cr40f_dataehorriodesada").and_then(|d| parse_iso(&d)).unwrap_or(0),
                    endereco: extrair_embarque(s(l, "cr40f_endereodesada").as_deref()),
                    cliente: l.pointer("/cr40f_Cliente/cr40f_nomedocliente").and_then(Value::as_str).map(String::from),
                    passageiros: s(l, "cr40f_passageirosetelefonedecontato"),
                    motorista,
                    placa: veiculo.and_then(|v| placas.get(&v).cloned().flatten()).filter(|p| !p.is_empty()),
                }
            })
            .collect())
    }

    async fn get(&self, consulta: &str) -> Result<Vec<Value>, String> {
        let token = self.token().await?;
        let res = self
            .client
            .get(format!("{}/api/data/v9.2/{consulta}", self.cfg.url))
            .header("authorization", format!("Bearer {token}"))
            .header("accept", "application/json")
            .header("odata-maxversion", "4.0")
            .header("odata-version", "4.0")
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| fetch_error(&e))?;
        if !res.status().is_success() {
            let status = res.status().as_u16();
            let corpo = res.text().await.unwrap_or_default();
            return Err(format!("Dataverse HTTP {status}: {}", slice(&corpo, 300)));
        }
        let j: Value = res.json().await.map_err(|e| e.to_string())?;
        Ok(j.get("value").and_then(Value::as_array).cloned().unwrap_or_default())
    }

    async fn token(&self) -> Result<String, String> {
        let mut cache = self.token_cache.lock().await;
        if let Some((valor, expira)) = cache.as_ref()
            && *expira > now_ms()
        {
            return Ok(valor.clone());
        }
        let form = [("grant_type", "client_credentials"), ("client_id", self.cfg.client_id.as_str()), ("client_secret", self.cfg.client_secret.as_str()), ("scope", &format!("{}/.default", self.cfg.url))];
        let res = self
            .client
            .post(format!("{}/{}/oauth2/v2.0/token", self.login_base, self.cfg.tenant_id))
            .form(&form)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| fetch_error(&e))?;
        if !res.status().is_success() {
            return Err(format!("Entra ID HTTP {}: token do Dataverse recusado", res.status().as_u16()));
        }
        let j: Value = res.json().await.map_err(|e| e.to_string())?;
        let token = j.get("access_token").and_then(Value::as_str).unwrap_or("").to_string();
        let expira = j.get("expires_in").and_then(Value::as_f64).unwrap_or(0.0);
        *cache = Some((token.clone(), now_ms() + ((expira - 60.0) * 1000.0) as i64));
        Ok(token)
    }
}

#[async_trait]
impl OsFonte for DataverseCliente {
    async fn os_na_janela(&self, agora: i64, janela_min: f64) -> Result<Vec<OsVigiada>, String> {
        DataverseCliente::os_na_janela(self, agora, janela_min).await
    }
}
