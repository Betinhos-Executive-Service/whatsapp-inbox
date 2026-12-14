//! A parte que fala com a placa de som (`cpal`): achar dispositivos e montar
//! fluxos. Tudo que falha aqui vira `Err`, nunca pânico.

use anyhow::{Context, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, SupportedStreamConfig};
use inbox_core::call_audio::AudioDevice;

pub fn log(msg: impl std::fmt::Display) {
    eprintln!("[áudio] {msg}");
}

fn device_id(device: &Device) -> Option<String> {
    device.id().ok().map(|id| id.to_string())
}

fn device_name(device: &Device) -> String {
    match device.description() {
        Ok(d) => d.name().to_owned(),
        Err(_) => device_id(device).unwrap_or_else(|| "Dispositivo sem nome".into()),
    }
}

/// Saídas disponíveis, com id estável (`host:id` do `cpal`) e nome legível.
pub fn outputs() -> Vec<AudioDevice> {
    let host = cpal::default_host();
    match host.output_devices() {
        Ok(devices) => devices
            .filter_map(|d| {
                let id = device_id(&d)?;
                let name = listed_name(&id, device_name(&d))?;
                Some(AudioDevice { id, name })
            })
            .collect(),
        Err(e) => {
            log(format!("não deu para listar as saídas: {e}"));
            Vec::new()
        }
    }
}

/// No Linux o ALSA lista ~50 entradas (plugins, `hw:`, `dmix:`, HDMI repetido): só uma por placa
/// (`sysdefault:`) vai para o seletor. O `default` (PipeWire/Pulse decide a saída) é o mesmo que
/// `find_output(None)`: a tela já o mostra como "Padrão do sistema" (`id: null`).
fn listed_name(id: &str, name: String) -> Option<String> {
    match id.strip_prefix("alsa:") {
        None => Some(name),
        Some(rest) if rest.starts_with("sysdefault:") => Some(name),
        Some(_) => None,
    }
}

/// A saída escolhida (`None` = padrão do sistema).
pub fn find_output(id: Option<&str>) -> anyhow::Result<Device> {
    let host = cpal::default_host();
    let Some(id) = id else {
        return host
            .default_output_device()
            .ok_or_else(|| anyhow!("nenhuma saída de áudio padrão"));
    };
    let found = match id.parse::<cpal::DeviceId>() {
        Ok(parsed) => host.device_by_id(&parsed),
        Err(_) => None,
    };
    found
        .or_else(|| {
            host.output_devices()
                .ok()?
                .find(|d| device_id(d).as_deref() == Some(id))
        })
        .ok_or_else(|| anyhow!("saída de áudio não encontrada: {id}"))
}

pub fn default_input() -> anyhow::Result<Device> {
    cpal::default_host()
        .default_input_device()
        .ok_or_else(|| anyhow!("nenhum microfone padrão"))
}

pub fn output_config(device: &Device) -> anyhow::Result<SupportedStreamConfig> {
    device
        .default_output_config()
        .context("formato da saída de áudio")
}

pub fn input_config(device: &Device) -> anyhow::Result<SupportedStreamConfig> {
    device
        .default_input_config()
        .context("formato do microfone")
}

/// Monta e liga um fluxo de saída; `fill` recebe o buffer em `f32`
/// intercalado e o fluxo converte para o formato do aparelho.
pub fn play(
    device: &Device,
    config: &SupportedStreamConfig,
    fill: impl FnMut(&mut [f32]) + Send + 'static,
) -> anyhow::Result<Stream> {
    let stream = match config.sample_format() {
        SampleFormat::F32 => output::<f32>(device, config, fill),
        SampleFormat::I16 => output::<i16>(device, config, fill),
        SampleFormat::I32 => output::<i32>(device, config, fill),
        SampleFormat::U16 => output::<u16>(device, config, fill),
        SampleFormat::U8 => output::<u8>(device, config, fill),
        other => Err(anyhow!("formato de saída não suportado: {other}")),
    }?;
    stream.play().context("ligar a saída de áudio")?;
    Ok(stream)
}

fn output<T>(
    device: &Device,
    config: &SupportedStreamConfig,
    mut fill: impl FnMut(&mut [f32]) + Send + 'static,
) -> anyhow::Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut buf: Vec<f32> = Vec::new();
    device
        .build_output_stream(
            config.config(),
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                buf.clear();
                buf.resize(out.len(), 0.0);
                fill(&mut buf);
                for (o, s) in out.iter_mut().zip(&buf) {
                    *o = T::from_sample(*s);
                }
            },
            |e| log(format!("erro na saída: {e}")),
            None,
        )
        .context("abrir a saída de áudio")
}

/// Monta e liga um fluxo de entrada; `take` recebe cada bloco em `f32`
/// intercalado.
pub fn record(
    device: &Device,
    config: &SupportedStreamConfig,
    take: impl FnMut(&[f32]) + Send + 'static,
) -> anyhow::Result<Stream> {
    let stream = match config.sample_format() {
        SampleFormat::F32 => input::<f32>(device, config, take),
        SampleFormat::I16 => input::<i16>(device, config, take),
        SampleFormat::I32 => input::<i32>(device, config, take),
        SampleFormat::U16 => input::<u16>(device, config, take),
        SampleFormat::U8 => input::<u8>(device, config, take),
        other => Err(anyhow!("formato de microfone não suportado: {other}")),
    }?;
    stream.play().context("ligar o microfone")?;
    Ok(stream)
}

fn input<T>(
    device: &Device,
    config: &SupportedStreamConfig,
    mut take: impl FnMut(&[f32]) + Send + 'static,
) -> anyhow::Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut buf: Vec<f32> = Vec::new();
    device
        .build_input_stream(
            config.config(),
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                buf.clear();
                buf.extend(data.iter().map(|s| s.to_sample::<f32>()));
                take(&buf);
            },
            |e| log(format!("erro no microfone: {e}")),
            None,
        )
        .context("abrir o microfone")
}

#[cfg(test)]
mod tests {
    use super::listed_name;

    #[test]
    fn alsa_so_padrao_e_uma_por_placa() {
        let n = |id: &str| listed_name(id, "Placa".into());
        // O padrão é a opção fixa da tela (`id: null`); listado aqui sairia em dobro.
        assert_eq!(n("alsa:default"), None);
        assert_eq!(n("alsa:sysdefault:CARD=PCH").as_deref(), Some("Placa"));
        for id in ["alsa:hw:CARD=0,DEV=0", "alsa:plughw:CARD=1,DEV=3", "alsa:dmix:CARD=NVidia,DEV=3", "alsa:hdmi:CARD=NVidia,DEV=0", "alsa:pulse", "alsa:null", "alsa:speex"] {
            assert_eq!(n(id), None, "{id}");
        }
        assert_eq!(n("wasapi:{0.0.0.00000000}.{abc}").as_deref(), Some("Placa"));
    }
}
