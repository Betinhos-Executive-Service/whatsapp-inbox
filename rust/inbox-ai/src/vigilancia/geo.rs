//! Geocodificação (Nominatim) e rotas (TomTom, com OSRM de reserva); porte de `server/vigilancia/geo.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::tipos::{Coord, Rota};
use crate::js::{collapse_ws, encode_uri_component, now_ms, round, trim};

const UA: &str = "betinhos-whatsapp-inbox-vigilancia/1.0";
const INTERVALO_NOMINATIM_MS: u64 = 1100;
const REPETIR_FALHA_MS: i64 = 60 * 60_000;
const REPETIR_ERRO_MS: i64 = 5 * 60_000;
const TIMEOUT: Duration = Duration::from_millis(15_000);

/// Cache permanente dos acertos (o `Store` em produção).
pub trait GeoCache: Send + Sync {
    fn get(&self, endereco: &str) -> Result<Option<Coord>, String>;
    fn set(&self, endereco: &str, coord: Coord, at: i64) -> Result<(), String>;
}

impl GeoCache for inbox_core::Store {
    fn get(&self, endereco: &str) -> Result<Option<Coord>, String> {
        self.geocache_get(endereco).map_err(|e| e.to_string())
    }
    fn set(&self, endereco: &str, coord: Coord, at: i64) -> Result<(), String> {
        self.geocache_set(endereco, coord, at).map_err(|e| e.to_string())
    }
}

#[async_trait]
pub trait Geocodificar: Send + Sync {
    async fn localizar(&self, endereco: &str) -> Result<Option<Coord>, String>;
}

#[async_trait]
pub trait Rotear: Send + Sync {
    async fn rota(&self, origem: Coord, destino: Coord) -> Option<Rota>;
}

enum Busca {
    Achou(Coord),
    Nada,
    Erro,
}

/// Mensagem do `fetch` do Node para falha de transporte.
pub(crate) fn fetch_error(e: &reqwest::Error) -> String {
    if e.is_timeout() { "The operation was aborted due to timeout".into() } else { "fetch failed".into() }
}

/// Nominatim (1 req/s) com cache dos acertos e memória das falhas (60 min sem resultado, 5 min em erro).
/// Endereço com ` - ` sem resultado tenta de novo só com o texto antes do último ` - `.
pub struct Geocodificador {
    client: Client,
    cache: Arc<dyn GeoCache>,
    /// Chave do endereço -> instante (ms) até o qual não deve ser consultado de novo.
    falhas: Mutex<HashMap<String, i64>>,
    /// Fila serial: a espera de 1,1 s vale entre todas as chamadas concorrentes. Guarda a última consulta (ms).
    fila: tokio::sync::Mutex<Option<i64>>,
    pub base_url: String,
    pub intervalo_ms: u64,
}

impl Geocodificador {
    pub fn new(client: Client, cache: Arc<dyn GeoCache>) -> Self {
        Self { client, cache, falhas: Mutex::new(HashMap::new()), fila: tokio::sync::Mutex::new(None), base_url: "https://nominatim.openstreetmap.org".into(), intervalo_ms: INTERVALO_NOMINATIM_MS }
    }

    fn adiado(&self, chave: &str) -> bool {
        self.falhas.lock().unwrap().get(chave).is_some_and(|&ate| now_ms() < ate)
    }

    pub async fn localizar(&self, endereco: &str) -> Result<Option<Coord>, String> {
        let chave = collapse_ws(trim(endereco));
        if chave.is_empty() {
            return Ok(None);
        }
        if let Some(c) = self.cache.get(&chave)? {
            return Ok(Some(c));
        }
        if self.adiado(&chave) {
            return Ok(None);
        }
        let mut ultima = self.fila.lock().await;
        self.consultar(&chave, &mut ultima).await
    }

    async fn consultar(&self, chave: &str, ultima: &mut Option<i64>) -> Result<Option<Coord>, String> {
        if let Some(c) = self.cache.get(chave)? {
            return Ok(Some(c));
        }
        if self.adiado(chave) {
            return Ok(None);
        }
        let mut busca = self.buscar(chave, ultima).await;
        let reduzido = chave.rfind(" - ").filter(|&i| i > 0).map(|i| trim(&chave[..i]).to_string()).unwrap_or_default();
        if matches!(busca, Busca::Nada) && !reduzido.is_empty() {
            busca = self.buscar(&reduzido, ultima).await;
        }
        match busca {
            Busca::Erro => {
                self.falhas.lock().unwrap().insert(chave.to_string(), now_ms() + REPETIR_ERRO_MS);
                Ok(None)
            }
            Busca::Nada => {
                self.falhas.lock().unwrap().insert(chave.to_string(), now_ms() + REPETIR_FALHA_MS);
                Ok(None)
            }
            Busca::Achou(c) => {
                self.cache.set(chave, c, now_ms())?;
                Ok(Some(c))
            }
        }
    }

    /// Uma chamada à Nominatim respeitando o intervalo desde a anterior.
    async fn buscar(&self, texto: &str, ultima: &mut Option<i64>) -> Busca {
        if ultima.is_some_and(|u| ((now_ms() - u) as f64) < self.intervalo_ms as f64) {
            tokio::time::sleep(Duration::from_millis(self.intervalo_ms)).await;
        }
        *ultima = Some(now_ms());
        let url = format!("{}/search?format=json&limit=1&countrycodes=br&q={}", self.base_url.trim_end_matches('/'), encode_uri_component(texto));
        let res = match self.client.get(url).header("User-Agent", UA).timeout(TIMEOUT).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => return Busca::Erro,
        };
        let Ok(json) = res.json::<Value>().await else { return Busca::Erro };
        let Some(lista) = json.as_array() else { return Busca::Erro };
        let num = |v: Option<&Value>| match v {
            Some(Value::String(s)) => trim(s).parse::<f64>().ok(),
            Some(Value::Number(n)) => n.as_f64(),
            _ => None,
        };
        match lista.first() {
            Some(hit) => match (num(hit.get("lat")), num(hit.get("lon"))) {
                (Some(lat), Some(lon)) if lat.is_finite() && lon.is_finite() => Busca::Achou(Coord { lat, lon }),
                _ => Busca::Nada,
            },
            None => Busca::Nada,
        }
    }
}

#[async_trait]
impl Geocodificar for Geocodificador {
    async fn localizar(&self, endereco: &str) -> Result<Option<Coord>, String> {
        Geocodificador::localizar(self, endereco).await
    }
}

/// TomTom (trânsito ao vivo) quando há chave; OSRM público (sem trânsito) de reserva.
pub struct Roteador {
    client: Client,
    tomtom_key: Option<String>,
    pub tomtom_base: String,
    pub osrm_base: String,
}

impl Roteador {
    pub fn new(client: Client, tomtom_key: Option<String>) -> Self {
        Self { client, tomtom_key: tomtom_key.filter(|k| !k.is_empty()), tomtom_base: "https://api.tomtom.com".into(), osrm_base: "https://router.project-osrm.org".into() }
    }

    pub async fn rota(&self, origem: Coord, destino: Coord) -> Option<Rota> {
        if let Some(key) = &self.tomtom_key
            && let Ok(r) = self.tomtom(origem, destino, key).await
        {
            return Some(r);
        }
        self.osrm(origem, destino).await.ok()
    }

    async fn json(&self, url: String, com_ua: bool, nome: &str) -> Result<Value, String> {
        let mut req = self.client.get(url).timeout(TIMEOUT);
        if com_ua {
            req = req.header("User-Agent", UA);
        }
        let res = req.send().await.map_err(|e| fetch_error(&e))?;
        if !res.status().is_success() {
            return Err(format!("{nome} HTTP {}", res.status().as_u16()));
        }
        res.json::<Value>().await.map_err(|e| e.to_string())
    }

    /// URL do TomTom (separada para o teste de paridade).
    pub fn url_tomtom(&self, o: Coord, d: Coord, chave: &str) -> String {
        format!(
            "{}/routing/1/calculateRoute/{},{}:{},{}/json?key={}&traffic=true&travelMode=car&routeRepresentation=summaryOnly",
            self.tomtom_base.trim_end_matches('/'),
            crate::js::fmt_num(o.lat),
            crate::js::fmt_num(o.lon),
            crate::js::fmt_num(d.lat),
            crate::js::fmt_num(d.lon),
            encode_uri_component(chave)
        )
    }

    async fn tomtom(&self, o: Coord, d: Coord, chave: &str) -> Result<Rota, String> {
        let j = self.json(self.url_tomtom(o, d, chave), false, "TomTom").await?;
        let s = j.pointer("/routes/0/summary").ok_or("TomTom sem rota")?;
        let t = s.get("travelTimeInSeconds").and_then(Value::as_f64).unwrap_or(f64::NAN);
        let l = s.get("lengthInMeters").and_then(Value::as_f64).unwrap_or(f64::NAN);
        Ok(Rota { minutos: round(t / 60.0) as i64, km: round(l / 100.0) / 10.0, sem_transito: false })
    }

    async fn osrm(&self, o: Coord, d: Coord) -> Result<Rota, String> {
        let url = format!(
            "{}/route/v1/driving/{},{};{},{}?overview=false",
            self.osrm_base.trim_end_matches('/'),
            crate::js::fmt_num(o.lon),
            crate::js::fmt_num(o.lat),
            crate::js::fmt_num(d.lon),
            crate::js::fmt_num(d.lat)
        );
        let j = self.json(url, true, "OSRM").await?;
        let r = if j.get("code").and_then(Value::as_str) == Some("Ok") { j.pointer("/routes/0") } else { None }.ok_or("OSRM sem rota")?;
        let dur = r.get("duration").and_then(Value::as_f64).unwrap_or(f64::NAN);
        let dist = r.get("distance").and_then(Value::as_f64).unwrap_or(f64::NAN);
        Ok(Rota { minutos: round(dur / 60.0) as i64, km: round(dist / 100.0) / 10.0, sem_transito: true })
    }
}

#[async_trait]
impl Rotear for Roteador {
    async fn rota(&self, origem: Coord, destino: Coord) -> Option<Rota> {
        Roteador::rota(self, origem, destino).await
    }
}

