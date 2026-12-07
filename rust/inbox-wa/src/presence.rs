//! Porte de `server/presence.ts`: presença do contato reduzida a um estado só.

use inbox_core::wa::PresenceState;

/// Estado bruto de um participante (`lastKnownPresence`, `lastSeen` em segundos).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RawPresence {
    pub state: Option<PresenceState>,
    pub last_seen: Option<i64>,
}

/// Individual: o estado mais "vivo" (gravando > digitando > online > offline). Grupo: só digitando ou gravando.
pub fn presence_of<'a>(list: impl IntoIterator<Item = &'a RawPresence> + Clone, is_group: bool) -> (Option<PresenceState>, Option<i64>) {
    use PresenceState::*;
    let allowed: &[PresenceState] = if is_group { &[Recording, Composing] } else { &[Recording, Composing, Available, Unavailable] };
    let state = allowed.iter().copied().find(|s| list.clone().into_iter().any(|p| p.state == Some(*s)));
    let seen = if is_group { None } else { list.into_iter().find_map(|p| p.last_seen.filter(|n| *n > 0)) };
    (state, seen.map(|s| s * 1000))
}
