//! Configuração, patch e montagem do job (porte de `server/vigilancia/index.ts`).

use std::sync::Arc;

use reqwest::Client;
use serde_json::{Value, json};

use super::dataverse::{DataverseCliente, DataverseConfig};
use super::geo::{GeoCache, Geocodificador, Roteador};
use super::infleet::InfleetCliente;
use super::job::{ConfigVigilancia, DepsVigilancia, Enviador, RegistrarUso, ResultadoCiclo, Vigilancia};
use super::mensagem::Redator;
use super::tipos::CONFIG_REGRAS_PADRAO;
use crate::js::{fmt_num, now_ms, trim};

pub const PADRAO_MARGEM_MIN: f64 = 10.0;
pub const PADRAO_JANELA_MIN: f64 = 120.0;
pub const PADRAO_CADENCIA_MIN: f64 = 5.0;

/// Valor numérico positivo do setting, ou o padrão (`Number(v)` finito e maior que 0).
fn numero(v: Option<String>, padrao: f64) -> f64 {
    match v.as_deref().map(trim).and_then(|s| if s.is_empty() { Some(0.0) } else { s.parse::<f64>().ok() }) {
        Some(n) if n.is_finite() && n > 0.0 => n,
        _ => padrao,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Valores {
    pub grupo_jid: Option<String>,
    pub margem_min: f64,
    pub janela_min: f64,
    pub cadencia_min: f64,
    pub ensaio: bool,
}

#[derive(Clone, Debug)]
pub struct ConfigLida {
    pub config: Option<ConfigVigilancia>,
    pub faltando: Vec<String>,
    pub dataverse: Option<DataverseConfig>,
    pub infleet_token: Option<String>,
    pub tomtom_key: Option<String>,
    pub ativa: bool,
    pub valores: Valores,
}

/// `get` lê os settings; `env` lê variáveis de ambiente (têm prioridade, se não vazias).
pub fn ler_config(get: &dyn Fn(&str) -> Option<String>, env: &dyn Fn(&str) -> Option<String>) -> ConfigLida {
    let ou = |chave: &str, env_nome: &str| env(env_nome).filter(|v| !v.is_empty()).or_else(|| get(chave).filter(|v| !v.is_empty()));
    let grupo_jid = get("vigilancia_grupo_jid").filter(|v| !v.is_empty());
    let url = ou("dv_environment_url", "DV_ENVIRONMENT_URL").map(|u| u.trim_end_matches('/').to_string()).filter(|u| !u.is_empty());
    let tenant_id = ou("dv_tenant_id", "DV_TENANT_ID");
    let client_id = ou("dv_client_id", "DV_CLIENT_ID");
    let client_secret = ou("dv_client_secret", "DV_CLIENT_SECRET");
    let infleet_token = ou("infleet_token", "INFLEET_TOKEN");
    let tomtom_key = ou("tomtom_key", "TOMTOM_KEY");
    let faltando: Vec<String> = [
        (grupo_jid.is_none(), "Grupo do WhatsApp"),
        (url.is_none(), "URL do Dataverse"),
        (tenant_id.is_none(), "Tenant ID"),
        (client_id.is_none(), "Client ID"),
        (client_secret.is_none(), "Client Secret"),
        (infleet_token.is_none(), "Token da Infleet"),
    ]
    .into_iter()
    .filter(|(falta, _)| *falta)
    .map(|(_, nome)| nome.to_string())
    .collect();
    let valores = Valores {
        grupo_jid: grupo_jid.clone(),
        margem_min: numero(get("vigilancia_margem_min"), PADRAO_MARGEM_MIN),
        janela_min: numero(get("vigilancia_janela_min"), PADRAO_JANELA_MIN),
        cadencia_min: numero(get("vigilancia_cadencia_min"), PADRAO_CADENCIA_MIN),
        ensaio: get("vigilancia_ensaio").as_deref() == Some("1"),
    };
    let config = faltando.is_empty().then(|| ConfigVigilancia {
        grupo_jid: grupo_jid.clone().unwrap_or_default(),
        janela_min: valores.janela_min,
        cadencia_min: valores.cadencia_min,
        ensaio: valores.ensaio,
        regras: super::tipos::ConfigRegras { margem_min: valores.margem_min, ..CONFIG_REGRAS_PADRAO },
    });
    let dataverse = match (url, tenant_id, client_id, client_secret) {
        (Some(url), Some(tenant_id), Some(client_id), Some(client_secret)) => Some(DataverseConfig { url, tenant_id, client_id, client_secret }),
        _ => None,
    };
    ConfigLida { config, faltando, dataverse, infleet_token, tomtom_key, ativa: get("vigilancia_ativa").as_deref() == Some("1"), valores }
}

/// Campos do `PUT /api/vigilancia`. `Option<Option<_>>`: `None` = ausente, `Some(None)` = `null` (apaga).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatchVigilancia {
    pub ativa: Option<bool>,
    pub grupo_jid: Option<Option<String>>,
    pub margem_min: Option<f64>,
    pub janela_min: Option<f64>,
    pub cadencia_min: Option<f64>,
    pub ensaio: Option<bool>,
    pub dv_environment_url: Option<Option<String>>,
    pub dv_tenant_id: Option<Option<String>>,
    pub dv_client_id: Option<Option<String>>,
    pub dv_client_secret: Option<Option<String>>,
    pub infleet_token: Option<Option<String>>,
    pub tomtom_key: Option<Option<String>>,
}

impl PatchVigilancia {
    /// Lê o corpo JSON (a validação de limites do zod fica na camada HTTP).
    pub fn from_json(v: &Value) -> Self {
        let b = |k: &str| v.get(k).and_then(Value::as_bool);
        let n = |k: &str| v.get(k).and_then(Value::as_f64);
        let s = |k: &str| match v.get(k) {
            Some(Value::Null) => Some(None),
            Some(Value::String(x)) => Some(Some(trim(x).to_string())),
            _ => None,
        };
        Self {
            ativa: b("ativa"),
            grupo_jid: s("grupoJid"),
            margem_min: n("margemMin"),
            janela_min: n("janelaMin"),
            cadencia_min: n("cadenciaMin"),
            ensaio: b("ensaio"),
            dv_environment_url: s("dvEnvironmentUrl"),
            dv_tenant_id: s("dvTenantId"),
            dv_client_id: s("dvClientId"),
            dv_client_secret: s("dvClientSecret"),
            infleet_token: s("infleetToken"),
            tomtom_key: s("tomtomKey"),
        }
    }
}

pub fn aplicar_patch(set: &mut dyn FnMut(&str, Option<&str>), p: &PatchVigilancia) {
    let bool_s = |v: bool| if v { "1" } else { "0" };
    if let Some(v) = p.ativa {
        set("vigilancia_ativa", Some(bool_s(v)));
    }
    if let Some(v) = &p.grupo_jid {
        set("vigilancia_grupo_jid", v.as_deref());
    }
    if let Some(v) = p.margem_min {
        set("vigilancia_margem_min", Some(&fmt_num(v)));
    }
    if let Some(v) = p.janela_min {
        set("vigilancia_janela_min", Some(&fmt_num(v)));
    }
    if let Some(v) = p.cadencia_min {
        set("vigilancia_cadencia_min", Some(&fmt_num(v)));
    }
    if let Some(v) = p.ensaio {
        set("vigilancia_ensaio", Some(bool_s(v)));
    }
    for (chave, v) in [
        ("dv_environment_url", &p.dv_environment_url),
        ("dv_tenant_id", &p.dv_tenant_id),
        ("dv_client_id", &p.dv_client_id),
        ("dv_client_secret", &p.dv_client_secret),
        ("infleet_token", &p.infleet_token),
        ("tomtom_key", &p.tomtom_key),
    ] {
        if let Some(v) = v {
            set(chave, v.as_deref());
        }
    }
}

#[derive(Clone, Debug)]
pub struct StatusVigilancia {
    pub ativa: bool,
    pub em_execucao: bool,
    pub faltando: Vec<String>,
    pub grupo_jid: Option<String>,
    /// `(jid, nome)` dos grupos conhecidos.
    pub grupos: Vec<(String, String)>,
    pub margem_min: f64,
    pub janela_min: f64,
    pub cadencia_min: f64,
    pub ensaio: bool,
    /// Anthropic, Dataverse, Infleet, TomTom configurados.
    pub segredos: (bool, bool, bool, bool),
    pub ultimo: Option<ResultadoCiclo>,
}

impl StatusVigilancia {
    pub fn to_json(&self) -> Value {
        let (anthropic, dataverse, infleet, tomtom) = self.segredos;
        json!({
            "ativa": self.ativa,
            "emExecucao": self.em_execucao,
            "faltando": self.faltando,
            "grupoJid": self.grupo_jid,
            "grupos": self.grupos.iter().map(|(jid, name)| json!({ "jid": jid, "name": name })).collect::<Vec<_>>(),
            "margemMin": crate::js::num(self.margem_min),
            "janelaMin": crate::js::num(self.janela_min),
            "cadenciaMin": crate::js::num(self.cadencia_min),
            "ensaio": self.ensaio,
            "segredos": { "anthropic": anthropic, "dataverse": dataverse, "infleet": infleet, "tomtom": tomtom },
            "ultimo": self.ultimo.as_ref().map(ResultadoCiclo::to_json),
        })
    }
}

/// Monta o job com as dependências reais; `None` quando falta configuração.
pub fn criar_vigilancia(
    client: Client,
    store: Arc<inbox_core::Store>,
    env: &dyn Fn(&str) -> Option<String>,
    anthropic_key: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    enviador: Arc<dyn Enviador>,
    registrar_uso: Option<RegistrarUso>,
    log: Arc<dyn Fn(&str) + Send + Sync>,
) -> Option<Arc<Vigilancia>> {
    let s = store.clone();
    let c = ler_config(&move |k| s.get_setting(k).ok().flatten(), env);
    let (config, dataverse, token) = (c.config?, c.dataverse?, c.infleet_token?);
    let cache: Arc<dyn GeoCache> = store.clone();
    Some(Vigilancia::new(
        DepsVigilancia {
            dataverse: Arc::new(DataverseCliente::new(client.clone(), dataverse)),
            infleet: Arc::new(InfleetCliente::new(client.clone(), token)),
            geocodificador: Arc::new(Geocodificador::new(client.clone(), cache)),
            roteador: Arc::new(Roteador::new(client.clone(), c.tomtom_key)),
            redator: Arc::new(Redator::new(client, anthropic_key)),
            estado: store,
            enviador,
            registrar_uso,
            log,
            agora: Arc::new(now_ms),
        },
        config,
    ))
}
