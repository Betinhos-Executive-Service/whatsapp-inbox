//! Escritor de zip mínimo (porta de `server/zip.ts`): entradas com deflate cru (ou armazenadas quando não
//! comprimem), nomes em UTF-8 (bit 11), sem ZIP64.
//!
//! Diferenças em relação ao TS: o deflate do `flate2` pode gerar bytes diferentes do zlib do Node (o conteúdo
//! descompactado é idêntico; o critério store-vs-deflate é o mesmo); a data/hora DOS usa o fuso fixo -03:00
//! (o Node usa o fuso local da máquina, que aqui é o de São Paulo).

use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;

/// Data e hora civis de um instante (ms desde a época) no fuso fixo -03:00 (Brasília, sem horário de verão):
/// `(ano, mês, dia, hora, minuto, segundo)`.
pub(crate) fn civil_br(ms: i64) -> (i64, u32, u32, u32, u32, u32) {
    let secs = ms.div_euclid(1000) - 3 * 3600;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400) as u32;
    // Dias desde 1970-01-01 para ano/mês/dia (algoritmo civil_from_days de Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Data e hora no formato DOS: `(data, hora)`.
fn dos_date_time(ms: i64) -> (u16, u16) {
    let (year, month, day, hour, minute, second) = civil_br(ms);
    let year = year.max(1980) as u32;
    let date = ((year - 1980) << 9) | (month << 5) | day;
    let time = (hour << 11) | (minute << 5) | (second >> 1);
    (date as u16, time as u16)
}

fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    // Escrever num Vec não falha.
    enc.write_all(data).expect("escrita em memória");
    enc.finish().expect("escrita em memória")
}

/// Monta o zip em memória a partir de `(nome, bytes)`. Arquivos já comprimidos (jpg, mp4, ogg) vão
/// armazenados; o resto, com deflate. `now_ms` é a data/hora gravada em todas as entradas.
pub(crate) fn zip_sync<N: AsRef<str>, D: AsRef<[u8]>>(entries: &[(N, D)], now_ms: i64) -> Vec<u8> {
    let (date, time) = dos_date_time(now_ms);
    let mut locals: Vec<u8> = Vec::new();
    let mut centrals: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let name = name.as_ref().as_bytes();
        let data = data.as_ref();
        let crc = crc32fast::hash(data);
        let deflated = deflate_raw(data);
        let store = deflated.len() >= data.len();
        let payload: &[u8] = if store { data } else { &deflated };
        let method: u16 = if store { 0 } else { 8 };
        let offset = locals.len() as u32;

        locals.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        locals.extend_from_slice(&20u16.to_le_bytes()); // versão mínima
        locals.extend_from_slice(&0x0800u16.to_le_bytes()); // bit 11: nome em UTF-8
        locals.extend_from_slice(&method.to_le_bytes());
        locals.extend_from_slice(&time.to_le_bytes());
        locals.extend_from_slice(&date.to_le_bytes());
        locals.extend_from_slice(&crc.to_le_bytes());
        locals.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        locals.extend_from_slice(&(data.len() as u32).to_le_bytes());
        locals.extend_from_slice(&(name.len() as u16).to_le_bytes());
        locals.extend_from_slice(&0u16.to_le_bytes()); // extra
        locals.extend_from_slice(name);
        locals.extend_from_slice(payload);

        centrals.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        centrals.extend_from_slice(&20u16.to_le_bytes()); // feita por
        centrals.extend_from_slice(&20u16.to_le_bytes()); // versão mínima
        centrals.extend_from_slice(&0x0800u16.to_le_bytes());
        centrals.extend_from_slice(&method.to_le_bytes());
        centrals.extend_from_slice(&time.to_le_bytes());
        centrals.extend_from_slice(&date.to_le_bytes());
        centrals.extend_from_slice(&crc.to_le_bytes());
        centrals.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        centrals.extend_from_slice(&(data.len() as u32).to_le_bytes());
        centrals.extend_from_slice(&(name.len() as u16).to_le_bytes());
        centrals.extend_from_slice(&0u16.to_le_bytes()); // extra
        centrals.extend_from_slice(&0u16.to_le_bytes()); // comentário
        centrals.extend_from_slice(&0u16.to_le_bytes()); // disco
        centrals.extend_from_slice(&0u16.to_le_bytes()); // atributos internos
        centrals.extend_from_slice(&0u32.to_le_bytes()); // atributos externos
        centrals.extend_from_slice(&offset.to_le_bytes());
        centrals.extend_from_slice(name);
    }
    let mut out = locals;
    let central_offset = out.len() as u32;
    let central_size = centrals.len() as u32;
    out.extend_from_slice(&centrals);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Lê as entradas de um zip gerado por `zip_sync` (para testes): nome e bytes originais.
#[cfg(test)]
pub(crate) fn unzip_sync(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let u16_at = |p: usize| u16::from_le_bytes([zip[p], zip[p + 1]]) as usize;
    let u32_at = |p: usize| u32::from_le_bytes([zip[p], zip[p + 1], zip[p + 2], zip[p + 3]]);
    let mut out = Vec::new();
    let mut p = 0;
    while p + 30 <= zip.len() && u32_at(p) == 0x0403_4b50 {
        let method = u16_at(p + 8);
        let crc = u32_at(p + 14);
        let size = u32_at(p + 18) as usize;
        let name_len = u16_at(p + 26);
        let extra_len = u16_at(p + 28);
        let name = String::from_utf8(zip[p + 30..p + 30 + name_len].to_vec()).unwrap();
        let start = p + 30 + name_len + extra_len;
        let payload = &zip[start..start + size];
        let data = if method == 8 {
            let mut v = Vec::new();
            flate2::read::DeflateDecoder::new(payload).read_to_end(&mut v).unwrap();
            v
        } else {
            payload.to_vec()
        };
        assert_eq!(crc32fast::hash(&data), crc, "CRC inválido em {name}");
        out.push((name, data));
        p = start + size;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-10-09 08:30:20 em -03:00.
    const NOW: i64 = 1_791_545_420_000;

    #[test]
    fn civil_do_fuso_fixo() {
        assert_eq!(civil_br(NOW), (2026, 10, 9, 8, 30, 20));
        // Virada de ano: 2024-01-01 02:59:59 UTC ainda é 2023-12-31 23:59:59 em -03:00.
        assert_eq!(civil_br(1_704_077_999_000), (2023, 12, 31, 23, 59, 59));
        assert_eq!(civil_br(0), (1969, 12, 31, 21, 0, 0));
    }

    #[test]
    fn ida_e_volta_com_deflate_e_store() {
        let texto = "olá mundo, ação! ".repeat(200).into_bytes();
        let aleatorio: Vec<u8> = (0..64u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let entries = vec![("Conversa ç.txt".to_string(), texto.clone()), ("IMG-1.jpg".to_string(), aleatorio.clone()), ("vazio.bin".to_string(), Vec::new())];
        let zip = zip_sync(&entries, NOW);
        // Texto repetitivo vai com deflate (método 8); o que não comprime e o vazio, armazenados (método 0).
        assert_eq!(u16::from_le_bytes([zip[8], zip[9]]), 8);
        assert_eq!(u16::from_le_bytes([zip[6], zip[7]]), 0x0800);
        let lidas = unzip_sync(&zip);
        assert_eq!(lidas, entries);
        // Registro final: duas contagens de entradas.
        let fim = &zip[zip.len() - 22..];
        assert_eq!(&fim[..4], &0x0605_4b50u32.to_le_bytes());
        assert_eq!(u16::from_le_bytes([fim[10], fim[11]]), 3);
    }

    #[test]
    fn data_e_hora_dos() {
        let zip = zip_sync(&[("a.txt", b"oi".to_vec())], NOW);
        let time = u16::from_le_bytes([zip[10], zip[11]]);
        let date = u16::from_le_bytes([zip[12], zip[13]]);
        assert_eq!(date, ((2026 - 1980) << 9) | (10 << 5) | 9);
        assert_eq!(time, (8 << 11) | (30 << 5) | 10);
    }

    #[test]
    fn bytes_iguais_ao_ts_quando_armazenado() {
        // Saída de `zipSync` do TS (TZ=America/Sao_Paulo) para duas entradas que não comprimem.
        let esperado = "504b0304140000080000ca43495dd62439ec04000000040000000f000000436f6e766572736120c3a72e747874010203fa504b0304140000080000ca43495d0000000000000000000000000100000062504b01021400140000080000ca43495dd62439ec04000000040000000f0000000000000000000000000000000000436f6e766572736120c3a72e747874504b01021400140000080000ca43495d00000000000000000000000001000000000000000000000000003100000062504b050600000000020002006c000000500000000000";
        let zip = zip_sync(&[("Conversa ç.txt", vec![1u8, 2, 3, 250]), ("b", Vec::new())], NOW);
        let hex: String = zip.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, esperado);
    }
}
