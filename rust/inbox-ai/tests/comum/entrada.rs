// Monta a entrada das regras (`EntradaAvaliacao`) a partir do JSON do fixture.

use inbox_ai::vigilancia::tipos::{ConfigRegras, Coord, EntradaAvaliacao, OsVigiada, Parada, Posicao, Rota};
use serde_json::Value;

fn s(v: &Value) -> Option<String> {
    v.as_str().map(String::from)
}

pub struct Entrada {
    pub os: OsVigiada,
    pub posicao: Option<Posicao>,
    pub rota: Option<Rota>,
    pub embarque: Option<Coord>,
    pub parada: Option<Parada>,
    pub agora: i64,
    pub cfg: ConfigRegras,
}

impl Entrada {
    pub fn de(v: &Value) -> Self {
        let o = &v["os"];
        let p = &v["posicao"];
        let r = &v["rota"];
        let c = &v["cfg"];
        Self {
            os: OsVigiada {
                id: o["id"].as_str().unwrap().into(),
                numero: s(&o["numero"]),
                saida_at: o["saidaAt"].as_i64().unwrap(),
                endereco: s(&o["endereco"]),
                cliente: s(&o["cliente"]),
                passageiros: s(&o["passageiros"]),
                motorista: s(&o["motorista"]),
                placa: s(&o["placa"]),
            },
            posicao: (!p.is_null()).then(|| Posicao {
                placa: p["placa"].as_str().unwrap().into(),
                lat: p["lat"].as_f64().unwrap(),
                lon: p["lon"].as_f64().unwrap(),
                endereco: s(&p["endereco"]),
                velocidade_kmh: p["velocidadeKmh"].as_f64().unwrap(),
                ignicao: p["ignicao"].as_bool().unwrap(),
                fix_at: p["fixAt"].as_i64().unwrap(),
                motorista: s(&p["motorista"]),
            }),
            rota: (!r.is_null()).then(|| Rota { minutos: r["minutos"].as_i64().unwrap(), km: r["km"].as_f64().unwrap(), sem_transito: r["semTransito"].as_bool().unwrap() }),
            embarque: (!v["embarque"].is_null()).then(|| Coord { lat: v["embarque"]["lat"].as_f64().unwrap(), lon: v["embarque"]["lon"].as_f64().unwrap() }),
            parada: (!v["parada"].is_null()).then(|| Parada { lat: v["parada"]["lat"].as_f64().unwrap(), lon: v["parada"]["lon"].as_f64().unwrap(), desde_at: v["parada"]["desdeAt"].as_i64().unwrap() }),
            agora: v["agora"].as_i64().unwrap(),
            cfg: ConfigRegras {
                margem_min: c["margemMin"].as_f64().unwrap(),
                rota_ate_min: c["rotaAteMin"].as_f64().unwrap(),
                parado_ate_min: c["paradoAteMin"].as_f64().unwrap(),
                parado_dist_km: c["paradoDistKm"].as_f64().unwrap(),
                parado_min: c["paradoMin"].as_f64().unwrap(),
                sem_sinal_min: c["semSinalMin"].as_f64().unwrap(),
            },
        }
    }

    pub fn como_ref(&self) -> EntradaAvaliacao<'_> {
        EntradaAvaliacao { os: &self.os, posicao: self.posicao.as_ref(), rota: self.rota, embarque: self.embarque, parada: self.parada, agora: self.agora, cfg: self.cfg }
    }
}
