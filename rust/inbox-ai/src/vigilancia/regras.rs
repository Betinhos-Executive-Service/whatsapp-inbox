//! Regras de risco da vigilância (porte de `server/vigilancia/regras.ts`).

use super::tipos::*;
use crate::js::round;

const MIN: i64 = 60_000;
const R_TERRA_KM: f64 = 6371.0;

/// Distância em linha reta (haversine), em km.
pub fn distancia_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let rad = |g: f64| g * std::f64::consts::PI / 180.0;
    let d_lat = rad(b.0 - a.0);
    let d_lon = rad(b.1 - a.1);
    let h = (d_lat / 2.0).sin().powi(2) + rad(a.0).cos() * rad(b.0).cos() * (d_lon / 2.0).sin().powi(2);
    2.0 * R_TERRA_KM * h.sqrt().asin()
}

/// Atualiza desde quando o carro está parado: reinicia se andou mais de 50 m, tem velocidade ou ignição ligada.
pub fn marcar_parada(anterior: Option<Parada>, atual: &Posicao) -> Parada {
    let andando = atual.velocidade_kmh > 0.0 || atual.ignicao;
    let moveu = anterior.map(|a| distancia_km((a.lat, a.lon), (atual.lat, atual.lon)) > 0.05).unwrap_or(true);
    match anterior {
        Some(a) if !andando && !moveu => a,
        _ => Parada { lat: atual.lat, lon: atual.lon, desde_at: atual.fix_at },
    }
}

/// Só avisa quando o nível muda; `ok` sem alerta anterior e `atencao` logo depois de `atraso` não avisam.
pub fn deve_enviar(anterior: Option<Nivel>, atual: Nivel) -> bool {
    if anterior == Some(atual) {
        return false;
    }
    if atual == Nivel::Ok && anterior.is_none() {
        return false;
    }
    if atual == Nivel::Atencao && anterior == Some(Nivel::Atraso) {
        return false;
    }
    true
}

pub fn avaliar(e: &EntradaAvaliacao) -> Avaliacao {
    let EntradaAvaliacao { os, posicao, rota, embarque, parada, agora, cfg } = e;
    let agora = *agora;
    let faltam_min = round((os.saida_at - agora) as f64 / MIN as f64) as i64;
    let distancia = match (posicao, embarque) {
        (Some(p), Some(emb)) => Some(round(distancia_km((p.lat, p.lon), (emb.lat, emb.lon)) * 10.0) / 10.0),
        _ => None,
    };
    let chegada_at = rota.map(|r| agora + r.minutos * MIN);
    let folga_min = chegada_at.map(|c| round((os.saida_at - c) as f64 / MIN as f64) as i64);
    let parado_ha_min = match (posicao, parada) {
        (Some(p), Some(pa)) if p.velocidade_kmh == 0.0 && !p.ignicao => Some(round((agora - pa.desde_at) as f64 / MIN as f64) as i64),
        _ => None,
    };
    let fatos = Fatos {
        os: os.numero.clone().unwrap_or_else(|| os.id.clone()),
        cliente: os.cliente.clone(),
        passageiros: os.passageiros.clone(),
        motorista: os.motorista.clone(),
        placa: os.placa.clone(),
        embarque: os.endereco.clone(),
        saida_at: os.saida_at,
        faltam_min,
        posicao: posicao.map(|p| PosicaoFato {
            endereco: p.endereco.clone(),
            minutos_sem_atualizar: round((agora - p.fix_at) as f64 / MIN as f64) as i64,
            velocidade_kmh: p.velocidade_kmh,
        }),
        distancia_km: distancia,
        trajeto_min: rota.map(|r| r.minutos),
        chegada_at,
        folga_min,
        sem_transito: rota.map(|r| r.sem_transito).unwrap_or(false),
        parado_ha_min,
    };
    Avaliacao { os_id: os.id.clone(), nivel: nivel(&fatos, cfg), fatos }
}

fn nivel(f: &Fatos, cfg: &ConfigRegras) -> Nivel {
    if f.motorista.as_deref().is_none_or(str::is_empty) || f.placa.as_deref().is_none_or(str::is_empty) {
        return Nivel::SemProgramacao;
    }
    if f.distancia_km.is_some_and(|d| d <= cfg.parado_dist_km) {
        return Nivel::Ok;
    }
    let perto_da_hora = (f.faltam_min as f64) <= cfg.parado_ate_min;
    let longe = f.distancia_km.is_some_and(|d| d > cfg.parado_dist_km);
    if perto_da_hora && longe && let Some(p) = &f.posicao {
        // `parado` antes de `sem_sinal`: com a ignição desligada o rastreador para de renovar o `fixTime`.
        if f.parado_ha_min.is_some_and(|m| (m as f64) > cfg.parado_min) {
            return Nivel::Parado;
        }
        if (p.minutos_sem_atualizar as f64) > cfg.sem_sinal_min {
            return Nivel::SemSinal;
        }
    }
    if let Some(folga) = f.folga_min {
        if folga < 0 {
            return Nivel::Atraso;
        }
        if (folga as f64) < cfg.margem_min {
            return Nivel::Atencao;
        }
    }
    Nivel::Ok
}
