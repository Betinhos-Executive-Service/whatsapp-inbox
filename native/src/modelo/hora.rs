//! Datas no horário de São Paulo; sem horário de verão desde 2019.
use chrono::{DateTime, FixedOffset};

fn data(ms: i64) -> DateTime<FixedOffset> {
    let fuso = FixedOffset::west_opt(3 * 3600).expect("fuso fixo válido");
    DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&fuso)
}

pub fn hora(ms: i64) -> String {
    data(ms).format("%H:%M").to_string()
}

pub fn no_mesmo_dia(a: i64, b: i64) -> bool {
    data(a).date_naive() == data(b).date_naive()
}

pub fn dia(ms: i64, agora: i64) -> String {
    let d = data(ms).date_naive();
    match (data(agora).date_naive() - d).num_days() {
        0 => "Hoje".into(),
        1 => "Ontem".into(),
        _ => d.format("%d/%m/%Y").to_string(),
    }
}

pub fn hora_da_lista(ms: i64, agora: i64) -> String {
    if no_mesmo_dia(ms, agora) { hora(ms) } else { dia(ms, agora) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horas_em_sao_paulo() {
        // 01/01/2027 01:30 UTC ainda é 31/12/2026 22:30 em São Paulo.
        let ms = 1_798_767_000_000;
        assert_eq!(hora_da_lista(ms, ms + 60_000), "22:30");
        assert_eq!(hora_da_lista(ms, ms + 2 * 3_600_000), "Ontem");
        assert_eq!(hora_da_lista(ms, ms + 48 * 3_600_000), "31/12/2026");
    }
}
