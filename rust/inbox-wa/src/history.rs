//! Porte de `server/history.ts`: ordem do histórico, "ao vivo" e horário de chegada.

use std::sync::atomic::{AtomicI64, Ordering};

/// Lote do histórico em ordem cronológica: reverte (empates do mais antigo ao mais novo) e ordena estável.
pub fn chronological<T>(mut list: Vec<T>, at: impl Fn(&T) -> i64) -> Vec<T> {
    list.reverse();
    list.sort_by_key(|m| at(m));
    list
}

/// Conta como "ao vivo" a que chegou agora ou, ainda que antiga, é mais nova que tudo o que a conversa tem.
pub fn is_live_arrival(live: bool, at: i64, last_at: Option<i64>, window_ms: i64, now: i64) -> bool {
    if !live {
        return false;
    }
    if now - at < window_ms {
        return true;
    }
    at >= last_at.unwrap_or(0)
}

static LAST_SKEW_WARN_AT: AtomicI64 = AtomicI64::new(0);

/// Horário em ms a partir do carimbo em segundos, nunca depois de `now` (relógio adiantado de quem enviou).
pub fn arrival_at(seconds: i64, now: i64) -> i64 {
    let ms = seconds.saturating_mul(1000);
    if ms == 0 {
        return now;
    }
    if ms <= now {
        return ms;
    }
    let last = LAST_SKEW_WARN_AT.load(Ordering::Relaxed);
    if ms - now >= 60_000 && now - last >= 60_000 && LAST_SKEW_WARN_AT.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        eprintln!(
            "Mensagem com horário {} min no futuro; confira o relógio deste computador e do celular do contato. Gravada com o horário atual.",
            ((ms - now) as f64 / 60_000.0 + 0.5).floor() as i64
        );
    }
    now
}
