//! Sounds of a table (`GameStg/SoundN` streams) and their re-encoding to Ogg Opus.
//!
//! The rules (which sound gets which fix, bitrates, downmix) follow VPX's own table audit
//! (src/core/TableAudit.cpp), so that the fixed table no longer reports:
//! - "sound 'x' is used for playfield physical sound but has multiple channels (not mono)."
//! - "sound 'x' is not stored in the 'Ogg Opus' format, ..."

use anyhow::{Context, Result, anyhow, bail};
use std::io::Cursor;

/// First file format version storing the sound output target, volume, pan and fade
const NEW_SOUND_FORMAT_VERSION: i32 = 1031;
/// sizeof(WavFmt), the packed WAVEFORMATEX VPX stores for WAV sounds instead of their RIFF header
const WAV_FMT_SIZE: usize = 18;

pub struct SoundStream {
    pub name: Vec<u8>,
    pub path: Vec<u8>,
    dummy: Vec<u8>,
    /// The sound file (WAV sounds rebuilt with their RIFF header, as VPX does on load)
    pub data: Vec<u8>,
    /// Settings after the data (output target, volume, pan, ...), kept as is
    tail: Vec<u8>,
    pub backglass: bool,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn i32(&mut self) -> Result<i32> {
        let b = self.data.get(self.pos..self.pos + 4).ok_or_else(|| anyhow!(tr!("sound stream too short", "Sound-Stream zu kurz", "flux sonore trop court")))?;
        self.pos += 4;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let b = self.data.get(self.pos..self.pos + len).ok_or_else(|| anyhow!(tr!("sound stream too short", "Sound-Stream zu kurz", "flux sonore trop court")))?;
        self.pos += len;
        Ok(b)
    }
    fn sized(&mut self) -> Result<&'a [u8]> {
        let len = self.i32()?;
        if len < 0 {
            bail!(tr!("sound stream damaged", "Sound-Stream beschädigt", "flux sonore endommagé"));
        }
        self.bytes(len as usize)
    }
}

fn has_extension(path: &[u8], ext: &str) -> bool {
    let p = String::from_utf8_lossy(path).to_lowercase();
    p.ends_with(ext)
}

impl SoundStream {
    pub fn parse(stream: &[u8], file_version: i32) -> Result<Self> {
        let mut r = Reader { data: stream, pos: 0 };
        let name = r.sized()?.to_vec();
        let path = r.sized()?.to_vec();
        let dummy = r.sized()?.to_vec();

        // Same detection as VPX's Sound::CreateFromStream: does the data fit as raw file or as WavFmt + PCM?
        let settings = if file_version >= NEW_SOUND_FORMAT_VERSION { 1 + 4 * 4 } else { 1 };
        let start = r.pos;
        let available = stream.len().saturating_sub(start + settings);
        let fills = |offset: usize| {
            stream.get(start + offset..start + offset + 4).is_some_and(|b| {
                let len = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                len >= 0 && offset + 4 + len as usize == available
            })
        };
        let (raw_fits, wav_fits) = (fills(0), fills(WAV_FMT_SIZE));
        let stored_as_wav = if raw_fits == wav_fits { has_extension(&path, ".wav") } else { wav_fits };

        let data = if stored_as_wav {
            let fmt = r.bytes(WAV_FMT_SIZE)?;
            let pcm = r.sized()?;
            let mut wav = Vec::with_capacity(44 + pcm.len());
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&((36 + pcm.len()) as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&fmt[..16]); // WAVEFORMATEX without cbSize
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
            wav.extend_from_slice(pcm);
            wav
        } else {
            r.sized()?.to_vec()
        };
        let tail = stream[r.pos..].to_vec();

        let backglass = if file_version >= NEW_SOUND_FORMAT_VERSION {
            tail.first().copied().unwrap_or(0) == 1
        } else {
            tail.first().copied().unwrap_or(0) != 0
                || String::from_utf8_lossy(&name).to_lowercase().contains("bgout_")
                || String::from_utf8_lossy(&path).eq_ignore_ascii_case("* Backglass Output *")
        };
        Ok(Self { name, path, dummy, data, tail, backglass })
    }

    /// Data and settings: equal for two sounds that only differ in name and path
    pub fn content_key(&self) -> Vec<u8> {
        let mut key = self.data.clone();
        key.extend_from_slice(&self.tail);
        key.extend_from_slice(&(self.data.len() as u64).to_le_bytes());
        key
    }

    pub fn display_name(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }

    /// The stream with the sound data replaced by an Ogg Opus file (stored raw, as VPX does for non WAV files)
    pub fn serialize_with(&self, opus: &[u8]) -> Vec<u8> {
        let path = replace_extension(&self.path, &self.name, ".opus");
        let mut out = Vec::with_capacity(opus.len() + path.len() + self.name.len() + 64);
        for field in [&self.name, &path, &self.dummy] {
            out.extend_from_slice(&(field.len() as i32).to_le_bytes());
            out.extend_from_slice(field);
        }
        out.extend_from_slice(&(opus.len() as i32).to_le_bytes());
        out.extend_from_slice(opus);
        out.extend_from_slice(&self.tail);
        out
    }
}

/// 'path' with its extension replaced (VPX's PathWithExtension), or the asset name + extension if empty
pub fn replace_extension(path: &[u8], name: &[u8], ext: &str) -> Vec<u8> {
    if path.is_empty() {
        let mut p = name.to_vec();
        p.extend_from_slice(ext.as_bytes());
        return p;
    }
    let file_start = path.iter().rposition(|&c| c == b'\\' || c == b'/').map_or(0, |i| i + 1);
    let stem_end = path[file_start..]
        .iter()
        .rposition(|&c| c == b'.')
        .filter(|&i| i > 0)
        .map_or(path.len(), |i| file_start + i);
    let mut p = path[..stem_end].to_vec();
    p.extend_from_slice(ext.as_bytes());
    p
}

// ---------------------------------------------------------------------------------------------
// Decoding

pub struct Pcm {
    pub channels: usize,
    pub rate: u32,
    /// Interleaved samples
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate.max(1) as f64
    }
}

pub fn is_ogg_opus(data: &[u8]) -> bool {
    data.len() > 36 && data.starts_with(b"OggS") && {
        let first = 27 + data[26] as usize;
        data.get(first..first + 8) == Some(b"OpusHead")
    }
}

/// Channel count of an Ogg Opus file from its header, without decoding
pub fn opus_channels(data: &[u8]) -> Option<usize> {
    if !is_ogg_opus(data) {
        return None;
    }
    let first = 27 + data[26] as usize;
    data.get(first + 9).map(|&c| c as usize)
}

pub fn decode(data: &[u8]) -> Result<Pcm> {
    if is_ogg_opus(data) { decode_ogg_opus(data) } else { decode_symphonia(data) }
}

fn decode_symphonia(data: &[u8]) -> Result<Pcm> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let mss = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| anyhow!(tr!("unknown audio format ({e})", "unbekanntes Audioformat ({e})", "format audio inconnu ({e})")))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| anyhow!(tr!("no audio track", "keine Audiospur", "pas de piste audio")))?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| anyhow!(tr!("no audio parameters", "keine Audioparameter", "pas de paramètres audio")))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| anyhow!(tr!("unsupported codec ({e})", "nicht unterstützter Codec ({e})", "codec non pris en charge ({e})")))?;
    let track_id = track.id;

    let mut pcm = Pcm { channels: 0, rate: 0, samples: Vec::new() };
    let mut buf: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::IoError(_)) => break, // Truncated file: keep what was decoded
            Err(e) => bail!(tr!("decoding error ({e})", "Dekodierfehler ({e})", "erreur de décodage ({e})")),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let spec = audio.spec();
                pcm.channels = spec.channels().count();
                pcm.rate = spec.rate();
                buf.resize(audio.samples_interleaved(), 0.0);
                audio.copy_to_slice_interleaved(&mut buf);
                pcm.samples.extend_from_slice(&buf);
            }
            Err(Error::DecodeError(_)) => (),
            Err(e) => bail!(tr!("decoding error ({e})", "Dekodierfehler ({e})", "erreur de décodage ({e})")),
        }
    }
    if pcm.channels == 0 || pcm.rate == 0 || pcm.samples.is_empty() {
        bail!(tr!("no audio data", "keine Audiodaten", "pas de données audio"));
    }
    Ok(pcm)
}

fn decode_ogg_opus(data: &[u8]) -> Result<Pcm> {
    let mut reader = ogg::PacketReader::new(Cursor::new(data));
    let head = reader.read_packet()?.ok_or_else(|| anyhow!(tr!("empty Ogg stream", "leerer Ogg-Stream", "flux Ogg vide")))?;
    let h = &head.data;
    if h.len() < 19 || &h[..8] != b"OpusHead" {
        bail!(tr!("no Opus header", "kein Opus-Header", "pas d'en-tête Opus"));
    }
    let channels = h[9] as usize;
    let pre_skip = u16::from_le_bytes([h[10], h[11]]) as usize;
    if h[18] != 0 || !(1..=2).contains(&channels) {
        bail!(tr!("Opus with {channels} channels / mapping {} not supported", "Opus mit {channels} Kanälen / Mapping {} nicht unterstützt", "Opus avec {channels} canaux / mapping {} non pris en charge", h[18]));
    }
    let mut decoder = opus::Decoder::new(48000, if channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo })?;
    let mut samples = Vec::new();
    let mut out = vec![0f32; 5760 * channels];
    let mut last_granule = 0u64;
    let mut index = 0;
    while let Some(packet) = reader.read_packet()? {
        index += 1;
        if index == 1 {
            continue; // OpusTags
        }
        let n = decoder.decode_float(&packet.data, &mut out, false)?;
        samples.extend_from_slice(&out[..n * channels]);
        last_granule = packet.absgp_page();
    }
    // Drop the pre-skip, and the padding of the last frame (the final granule position gives the real length)
    let decoded = samples.len() / channels;
    let skip = pre_skip.min(decoded);
    let wanted = (last_granule as usize).saturating_sub(pre_skip).min(decoded - skip);
    let samples = samples[skip * channels..(skip + wanted) * channels].to_vec();
    if samples.is_empty() {
        bail!(tr!("no audio data", "keine Audiodaten", "pas de données audio"));
    }
    Ok(Pcm { channels, rate: 48000, samples })
}

// ---------------------------------------------------------------------------------------------
// Source analysis (TableAudit::AnalyzeSoundFile)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    Unknown,
    Lossless,
    Mp3,
    OggLossy,
}

pub struct SourceInfo {
    pub codec: Codec,
    pub bitrate: i32,
    pub bits_per_sample: i32,
}

pub fn analyze(data: &[u8], seconds: f64) -> SourceInfo {
    let mut info = SourceInfo { codec: Codec::Unknown, bitrate: 0, bits_per_sample: 0 };
    let size = data.len();
    if size < 16 {
        return info;
    }
    let le16 = |p: usize| u16::from_le_bytes([data[p], data[p + 1]]) as usize;
    let le32 = |p: usize| u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) as usize;
    let mut payload = 0usize;
    if &data[..4] == b"RIFF" && &data[8..12] == b"WAVE" {
        let mut pos = 12;
        while pos + 8 <= size {
            let chunk = le32(pos + 4);
            if &data[pos..pos + 4] == b"fmt " && pos + 10 <= size {
                let mut format = le16(pos + 8);
                if format == 0xFFFE && chunk >= 26 && pos + 34 <= size {
                    format = le16(pos + 32);
                }
                if format == 1 || format == 3 {
                    info.codec = Codec::Lossless;
                }
                if pos + 24 <= size {
                    info.bits_per_sample = le16(pos + 22) as i32;
                }
                return info;
            }
            pos += 8 + chunk + (chunk & 1);
        }
        return info;
    }
    if &data[..4] == b"fLaC" {
        info.codec = Codec::Lossless;
        if size >= 22 {
            info.bits_per_sample = ((((data[20] & 1) << 4) | (data[21] >> 4)) + 1) as i32;
        }
        return info;
    }
    if &data[..4] == b"OggS" {
        let first = 27 + data[26] as usize;
        if first + 8 <= size && &data[first..first + 5] == b"\x7FFLAC" {
            info.codec = Codec::Lossless;
        } else if first + 8 <= size && (&data[first..first + 7] == b"\x01vorbis" || &data[first..first + 8] == b"OpusHead") {
            info.codec = Codec::OggLossy;
        }
        if info.codec != Codec::OggLossy {
            return info;
        }
        let mut pos = 0;
        while pos + 27 <= size && &data[pos..pos + 4] == b"OggS" {
            let segments = data[pos + 26] as usize;
            if pos + 27 + segments > size {
                break;
            }
            let body: usize = data[pos + 27..pos + 27 + segments].iter().map(|&b| b as usize).sum();
            if data[pos + 6..pos + 14].iter().any(|&b| b != 0) {
                payload += body;
            }
            pos += 27 + segments + body;
        }
    } else {
        let mut start = 0;
        let mut end = size;
        if &data[..3] == b"ID3" {
            start = 10
                + (((data[6] & 0x7F) as usize) << 21 | ((data[7] & 0x7F) as usize) << 14 | ((data[8] & 0x7F) as usize) << 7 | (data[9] & 0x7F) as usize)
                + if data[5] & 0x10 != 0 { 10 } else { 0 };
        }
        if size >= 128 && &data[size - 128..size - 125] == b"TAG" {
            end = size - 128;
        }
        if start + 2 > end || data[start] != 0xFF || (data[start + 1] & 0xE0) != 0xE0 {
            return info;
        }
        info.codec = Codec::Mp3;
        payload = end - start;
    }
    if seconds > 0.0 {
        info.bitrate = (payload as f64 * 8.0 / seconds) as i32;
    }
    info
}

// ---------------------------------------------------------------------------------------------
// Fix decision and encoding (TableAudit::SoundFixes)

pub fn opus_encode_rate(source_rate: u32) -> u32 {
    match source_rate {
        0..=8000 => 8000,
        8001..=12000 => 12000,
        12001..=16000 => 16000,
        16001..=24000 => 24000,
        _ => 48000,
    }
}

fn opus_max_bitrate(channels: usize, encode_rate: u32) -> i32 {
    let bitrate = if channels == 1 { 96000 } else { 128000 };
    match encode_rate {
        48000.. => bitrate,
        24000.. => bitrate * 3 / 4,
        16000.. => bitrate * 5 / 8,
        _ => bitrate / 2,
    }
}

fn opus_bitrate(channels: usize, source_channels: usize, encode_rate: u32, source: &SourceInfo) -> i32 {
    let max = opus_max_bitrate(channels, encode_rate);
    if source.bitrate <= 0 {
        return max;
    }
    let mut bitrate = source.bitrate as f64 * if source.codec == Codec::Mp3 { 0.8 } else { 1.0 };
    if channels == 1 && source_channels > 1 {
        bitrate *= 0.75;
    }
    (bitrate as i32).clamp(24000.min(max), max)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixKind {
    /// Playfield sound with several channels: downmix to mono (an error in VPX)
    Mono,
    /// Not Ogg Opus, lossless or high bitrate source: re-encode (an info in VPX), only if smaller
    Compact,
}

pub struct Plan {
    pub kind: FixKind,
    pub channels: usize,
    pub bitrate: i32,
    pub source_channels: usize,
    pub source_rate: u32,
    pub codec: Codec,
    pub source_bitrate: i32,
    /// VPX also reports the sound as not stored in the compact Ogg Opus format
    pub compact: bool,
}

/// The fix VPX's audit would offer for this sound, if any
pub fn plan(sound: &SoundStream, pcm: &Pcm) -> Option<Plan> {
    let channels = pcm.channels;
    let source = analyze(&sound.data, pcm.seconds());
    let encode_rate = opus_encode_rate(pcm.rate);
    let base = |kind, out_channels| Plan {
        kind,
        channels: out_channels,
        bitrate: opus_bitrate(out_channels, channels, encode_rate, &source),
        source_channels: channels,
        source_rate: pcm.rate,
        codec: source.codec,
        source_bitrate: source.bitrate,
        compact: false,
    };
    let out_channels = channels.min(2);
    let lossless = source.codec == Codec::Lossless;
    let low_quality = pcm.rate <= 11025 || (source.bits_per_sample > 0 && source.bits_per_sample <= 8);
    let compact = !is_ogg_opus(&sound.data)
        && !low_quality
        && (lossless || (source.codec != Codec::Unknown && source.bitrate >= opus_max_bitrate(out_channels, encode_rate) * 3 / 2));
    let mut plan = if channels > 1 && !sound.backglass {
        base(FixKind::Mono, 1)
    } else if compact {
        base(FixKind::Compact, out_channels)
    } else {
        return None;
    };
    plan.compact = compact;
    Some(plan)
}

fn resample(samples: &[f32], channels: usize, from: u32, to: u32) -> Result<Vec<f32>> {
    use rubato::audioadapter_buffers::direct::InterleavedSlice;
    use rubato::{Fft, FixedSync, Resampler};
    if from == to {
        return Ok(samples.to_vec());
    }
    let frames = samples.len() / channels;
    let mut resampler = Fft::<f32>::new(from as usize, to as usize, 1024, channels, FixedSync::Input)?;
    let input = InterleavedSlice::new(samples, channels, frames)?;
    Ok(resampler.process_all(&input, frames, None)?.take_data())
}

/// Encodes 'pcm' as Ogg Opus with 'channels' output channels (EncodeSoundToOggOpus of VPX)
pub fn encode_ogg_opus(pcm: &Pcm, channels: usize, bitrate: i32) -> Result<Vec<u8>> {
    let src_ch = pcm.channels;
    let frames = pcm.frames();
    // Channel mixing: mono is the sum of the channels (VPX averages then scales by the channel count to keep loudness)
    let mut mixed = Vec::with_capacity(frames * channels);
    for f in 0..frames {
        let frame = &pcm.samples[f * src_ch..(f + 1) * src_ch];
        if channels == 1 {
            mixed.push(frame.iter().sum::<f32>());
        } else if src_ch == 1 {
            mixed.extend_from_slice(&[frame[0], frame[0]]);
        } else {
            mixed.extend_from_slice(&frame[..2]);
        }
    }
    // A sum beyond full scale would clip: the whole sound gets quieter instead
    let peak = mixed.iter().fold(0f32, |p, v| p.max(v.abs()));
    if channels == 1 && peak > 1.0 {
        // a little headroom, as the lossy codec overshoots
        mixed.iter_mut().for_each(|v| *v *= 0.98 / peak);
    }
    let rate = opus_encode_rate(pcm.rate);
    let pcm_out = resample(&mixed, channels, pcm.rate, rate).with_context(|| tr!("resampling failed", "Resampling fehlgeschlagen", "échec du rééchantillonnage"))?;

    let mut encoder = opus::Encoder::new(rate, if channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo }, opus::Application::Audio)?;
    encoder.set_bitrate(opus::Bitrate::Bits(bitrate))?;
    let lookahead = encoder.get_lookahead()? as u64;
    let to48k = (48000 / rate) as u64;

    let mut out = Vec::new();
    {
        use ogg::writing::{PacketWriteEndInfo, PacketWriter};
        const SERIAL: u32 = 0x5650_5853;
        let mut writer = PacketWriter::new(&mut out);
        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1);
        head.push(channels as u8);
        head.extend_from_slice(&((lookahead * to48k) as u16).to_le_bytes());
        head.extend_from_slice(&pcm.rate.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]); // Output gain, mapping family 0
        writer.write_packet(head, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
        let vendor = b"VPX Optimizer";
        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes());
        writer.write_packet(tags, SERIAL, PacketWriteEndInfo::EndPage, 0)?;

        let frame_samples = (rate / 50) as usize;
        let chunk = frame_samples * channels;
        let mut input = vec![0f32; chunk];
        let mut packet = vec![0u8; 8192];
        // The encoder delays by 'lookahead' samples: as much silence follows, so that the end of the sound
        // comes out too; the last granule position cuts off what is beyond it
        let end_granule = (lookahead + (pcm_out.len() / channels) as u64) * to48k;
        let length = pcm_out.len() + lookahead as usize * channels;
        let mut pos = 0;
        let mut granule = 0;
        while pos < length {
            input.fill(0.0);
            let count = chunk.min(pcm_out.len().saturating_sub(pos));
            if count > 0 {
                input[..count].copy_from_slice(&pcm_out[pos..pos + count]);
            }
            pos += chunk;
            granule += frame_samples as u64 * to48k;
            let len = encoder.encode_float(&input, &mut packet)?;
            let end = if pos >= length { PacketWriteEndInfo::EndStream } else { PacketWriteEndInfo::NormalPacket };
            writer.write_packet(packet[..len].to_vec(), SERIAL, end, granule.min(end_granule))?;
        }
    }
    // Check that the result decodes, as VPX does before storing it
    let check = decode_ogg_opus(&out).with_context(|| tr!("created Opus file cannot be decoded", "erzeugte Opus-Datei nicht dekodierbar", "le fichier Opus créé ne peut pas être décodé"))?;
    if check.channels != channels {
        bail!(tr!("created Opus file has the wrong channel count", "erzeugte Opus-Datei hat falsche Kanalzahl", "le fichier Opus créé a un mauvais nombre de canaux"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_the_end_is_lost() {
        for frames in [48000, 47900, 48500] {
            let pcm = Pcm { channels: 1, rate: 48000, samples: (0..frames).map(|i| (i as f32 * 0.05).sin() * 0.5).collect() };
            let back = decode(&encode_ogg_opus(&pcm, 1, 96000).unwrap()).unwrap();
            assert_eq!(back.frames(), frames);
        }
    }

    #[test]
    fn downmix_does_not_clip() {
        let samples: Vec<f32> = (0..48000).flat_map(|i| { let v = (i as f32 * 0.05).sin() * 0.9; [v, v] }).collect();
        let back = decode(&encode_ogg_opus(&Pcm { channels: 2, rate: 48000, samples }, 1, 96000).unwrap()).unwrap();
        let full = back.samples.iter().filter(|v| v.abs() > 0.999).count();
        assert!(full < back.samples.len() / 100, "{full} samples at full scale");
    }
}
