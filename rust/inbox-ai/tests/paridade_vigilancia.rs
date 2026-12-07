//! Paridade das regras, da geografia e da mensagem de reserva da vigilância com o TypeScript
//! (`server/vigilancia/regras.ts` e `mensagem.ts`). Esperados: `bench/ai-fixtures.ts`.

mod comum;

use comum::entrada::Entrada;
use comum::*;
use inbox_ai::vigilancia::mensagem::template_reserva;
use inbox_ai::vigilancia::regras::{avaliar, deve_enviar, distancia_km, marcar_parada};
use inbox_ai::vigilancia::tipos::{Avaliacao, Nivel, Parada};
use serde_json::{Value, json};

fn avaliacao_json(a: &Avaliacao) -> Value {
    let f = &a.fatos;
    json!({
        "osId": a.os_id,
        "nivel": a.nivel.as_str(),
        "fatos": {
            "os": f.os, "cliente": f.cliente, "passageiros": f.passageiros, "motorista": f.motorista, "placa": f.placa,
            "embarque": f.embarque, "saidaAt": f.saida_at, "faltamMin": f.faltam_min,
            "posicao": f.posicao.as_ref().map(|p| json!({ "endereco": p.endereco, "minutosSemAtualizar": p.minutos_sem_atualizar, "velocidadeKmh": p.velocidade_kmh })),
            "distanciaKm": f.distancia_km, "trajetoMin": f.trajeto_min, "chegadaAt": f.chegada_at, "folgaMin": f.folga_min,
            "semTransito": f.sem_transito, "paradoHaMin": f.parado_ha_min,
        },
    })
}

fn nivel(v: &Value) -> Option<Nivel> {
    v.as_str().and_then(Nivel::parse)
}

#[test]
fn avaliar_e_mensagem_de_reserva() {
    let exp = expected();
    let cs = cases();
    let esperados = exp["vigilancia"]["avaliar"].as_array().unwrap();
    let entradas = cs["avaliar"].as_array().unwrap();
    assert_eq!(esperados.len(), entradas.len());
    let mut f = vec![];
    let mut por_nivel = std::collections::BTreeMap::<&str, usize>::new();
    for (i, (e, entrada)) in esperados.iter().zip(entradas).enumerate() {
        let av = avaliar(&Entrada::de(entrada).como_ref());
        *por_nivel.entry(av.nivel.as_str()).or_default() += 1;
        f.extend(diff(&e["av"], &avaliacao_json(&av), &format!("avaliar #{i}")));
        f.extend(diff(&e["template"], &json!(template_reserva(&av)), &format!("template #{i}")));
        if f.len() > 5 {
            break;
        }
    }
    assert!(f.is_empty(), "{}", f.join("\n---\n"));
    // A grade precisa cobrir todos os níveis, senão a paridade não prova nada.
    for n in ["ok", "sem_programacao", "sem_sinal", "parado", "atraso", "atencao"] {
        assert!(por_nivel.contains_key(n), "a grade não gerou o nível {n}: {por_nivel:?}");
    }
}

#[test]
fn deve_enviar_tabela_completa() {
    let exp = expected();
    for c in exp["vigilancia"]["deveEnviar"].as_array().unwrap() {
        let (a, b) = (nivel(&c["anterior"]), nivel(&c["atual"]).unwrap());
        assert_eq!(deve_enviar(a, b), c["envia"].as_bool().unwrap(), "{:?} -> {:?}", c["anterior"], c["atual"]);
    }
}

#[test]
fn distancias_haversine() {
    let exp = expected();
    for c in exp["vigilancia"]["distancias"].as_array().unwrap() {
        let p = |v: &Value| (v[0].as_f64().unwrap(), v[1].as_f64().unwrap());
        let km = distancia_km(p(&c["a"]), p(&c["b"]));
        assert_eq!(km, c["km"].as_f64().unwrap(), "{} {}", c["a"], c["b"]);
    }
}

#[test]
fn marcar_parada_reinicia_so_quando_anda() {
    let exp = expected();
    for c in exp["vigilancia"]["paradas"].as_array().unwrap() {
        let ant = (!c["anterior"].is_null()).then(|| Parada { lat: c["anterior"]["lat"].as_f64().unwrap(), lon: c["anterior"]["lon"].as_f64().unwrap(), desde_at: c["anterior"]["desdeAt"].as_i64().unwrap() });
        let entrada = json!({
            "os": { "id": "x", "saidaAt": 0, "numero": null, "endereco": null, "cliente": null, "passageiros": null, "motorista": null, "placa": null },
            "posicao": c["atual"], "rota": null, "embarque": null, "parada": null, "agora": 0,
            "cfg": { "margemMin": 10, "rotaAteMin": 60, "paradoAteMin": 30, "paradoDistKm": 1, "paradoMin": 10, "semSinalMin": 10 },
        });
        let pos = Entrada::de(&entrada).posicao.unwrap();
        let r = marcar_parada(ant, &pos);
        let obtido = json!({ "lat": r.lat, "lon": r.lon, "desdeAt": r.desde_at });
        assert!(same(&c["resultado"], &obtido), "esperado {} obtido {}", c["resultado"], obtido);
    }
}

#[test]
fn hora_em_sao_paulo() {
    let exp = expected();
    for c in exp["vigilancia"]["hora"].as_array().unwrap() {
        assert_eq!(inbox_ai::js::hora(c["t"].as_i64().unwrap()), c["texto"].as_str().unwrap());
    }
}
