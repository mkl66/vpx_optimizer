//! Images of a table (`GameStg/ImageN` streams, BIFF records) and their re-encoding to WebP.
//!
//! Follows VPX's table audit (TableAudit::ImageFixes / EncodeImage): an LDR image whose path
//! does not end in '.webp' is re-encoded to WebP, lossless (checked to give exactly the same
//! pixels) or, for a JPEG source, lossy at the JPEG's estimated quality. The result is only
//! kept if it is smaller (unless forced).

use anyhow::{Result, anyhow, bail};

const fn fid(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}
const NAME: u32 = fid(b"NAME");
const PATH: u32 = fid(b"PATH");
const JPEG: u32 = fid(b"JPEG");
const SIZE: u32 = fid(b"SIZE");
const DATA: u32 = fid(b"DATA");
const ENDB: u32 = fid(b"ENDB");
const LINK: u32 = fid(b"LINK");
const BITS: u32 = fid(b"BITS");
const MD5H: u32 = fid(b"MD5H");
const WDTH: u32 = fid(b"WDTH");
const HGHT: u32 = fid(b"HGHT");

struct Field {
    tag: u32,
    payload: Vec<u8>,
    /// Sub object fields (for JPEG, up to and including its ENDB)
    children: Option<Vec<Field>>,
}

pub struct ImageStream {
    fields: Vec<Field>,
}

fn read_fields(data: &[u8], pos: &mut usize, nested: bool) -> Result<Vec<Field>> {
    let mut fields = Vec::new();
    while *pos + 8 <= data.len() {
        let size = i32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
        let tag = u32::from_le_bytes(data[*pos + 4..*pos + 8].try_into().unwrap());
        if size < 4 || *pos + 4 + size as usize > data.len() {
            bail!(tr!("image stream damaged", "Bild-Stream beschädigt", "flux d'image endommagé"));
        }
        let payload = data[*pos + 8..*pos + 4 + size as usize].to_vec();
        *pos += 4 + size as usize;
        if tag == BITS && !nested {
            // Legacy bitmap: raw compressed data follows without BIFF framing, the rest is not parsed
            fields.push(Field { tag, payload, children: None });
            *pos = data.len();
            return Ok(fields);
        }
        let children = if tag == JPEG && payload.is_empty() { Some(read_fields(data, pos, true)?) } else { None };
        fields.push(Field { tag, payload, children });
        if tag == ENDB {
            return Ok(fields);
        }
    }
    if nested {
        bail!(tr!("image stream damaged (ENDB missing)", "Bild-Stream beschädigt (ENDB fehlt)", "flux d'image endommagé (ENDB manquant)"));
    }
    Ok(fields)
}

fn write_fields(fields: &[Field], out: &mut Vec<u8>) {
    for f in fields {
        out.extend_from_slice(&((f.payload.len() + 4) as i32).to_le_bytes());
        out.extend_from_slice(&f.tag.to_le_bytes());
        out.extend_from_slice(&f.payload);
        if let Some(children) = &f.children {
            write_fields(children, out);
        }
    }
}

fn string_payload(s: &[u8]) -> Vec<u8> {
    let mut p = (s.len() as i32).to_le_bytes().to_vec();
    p.extend_from_slice(s);
    p
}

fn as_string(payload: &[u8]) -> &[u8] {
    payload.get(4..).unwrap_or(&[])
}

impl ImageStream {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut pos = 0;
        Ok(Self { fields: read_fields(data, &mut pos, false)? })
    }

    fn top(&self, tag: u32) -> Option<&Field> {
        self.fields.iter().find(|f| f.tag == tag)
    }
    fn binary(&self) -> Option<&[Field]> {
        self.top(JPEG).and_then(|f| f.children.as_deref())
    }

    pub fn name(&self) -> Vec<u8> {
        self.top(NAME).map(|f| as_string(&f.payload).to_vec()).unwrap_or_default()
    }
    /// The path the audit checks (the binary's path, which the table PATH mirrors)
    pub fn path(&self) -> Vec<u8> {
        self.binary()
            .and_then(|c| c.iter().find(|f| f.tag == PATH))
            .or_else(|| self.top(PATH))
            .map(|f| as_string(&f.payload).to_vec())
            .unwrap_or_default()
    }
    pub fn is_linked(&self) -> bool {
        self.top(LINK).is_some()
    }
    pub fn is_legacy_bits(&self) -> bool {
        self.top(BITS).is_some()
    }
    pub fn file_data(&self) -> Option<&[u8]> {
        self.binary()?.iter().find(|f| f.tag == DATA).map(|f| f.payload.as_slice())
    }

    /// Everything but the name and the path: equal for two images stored twice
    pub fn content_key(&self) -> Vec<u8> {
        fn add(fields: &[Field], out: &mut Vec<u8>) {
            for f in fields.iter().filter(|f| f.tag != NAME && f.tag != PATH) {
                out.extend_from_slice(&f.tag.to_le_bytes());
                out.extend_from_slice(&(f.payload.len() as u32).to_le_bytes());
                out.extend_from_slice(&f.payload);
                if let Some(children) = &f.children {
                    add(children, out);
                }
            }
        }
        let mut out = Vec::new();
        add(&self.fields, &mut out);
        out
    }

    /// Stores a new pixel size (for a scaled down image)
    pub fn set_size(&mut self, width: u32, height: u32) {
        for f in &mut self.fields {
            match f.tag {
                WDTH => f.payload = (width as i32).to_le_bytes().to_vec(),
                HGHT => f.payload = (height as i32).to_le_bytes().to_vec(),
                _ => {}
            }
        }
    }

    /// The stream with the image file replaced by 'data' stored at 'path'
    pub fn serialize_with(mut self, data: Vec<u8>, path: &[u8]) -> Vec<u8> {
        let hash = crate::md5::md5(&data).to_vec();
        for f in &mut self.fields {
            if f.tag == MD5H {
                f.payload = hash.clone();
            }
            if f.tag == PATH {
                f.payload = string_payload(path);
            }
            if let Some(children) = &mut f.children {
                for c in children.iter_mut() {
                    match c.tag {
                        PATH => c.payload = string_payload(path),
                        MD5H => c.payload = hash.clone(),
                        SIZE => c.payload = (data.len() as i32).to_le_bytes().to_vec(),
                        _ => {}
                    }
                }
                if let Some(c) = children.iter_mut().find(|c| c.tag == DATA) {
                    c.payload = data.clone();
                }
            }
        }
        let mut out = Vec::with_capacity(data.len() + 512);
        write_fields(&self.fields, &mut out);
        out
    }
}

// ---------------------------------------------------------------------------------------------

pub fn is_hdr(path: &[u8], data: &[u8]) -> bool {
    let p = String::from_utf8_lossy(path).to_lowercase();
    p.ends_with(".exr") || p.ends_with(".hdr") || data.starts_with(&[0x76, 0x2f, 0x31, 0x01]) || data.starts_with(b"#?RADIANCE") || data.starts_with(b"#?RGBE")
}

pub fn is_jpeg(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8])
}

pub struct Encoded {
    pub data: Vec<u8>,
    pub lossy_quality: Option<i32>,
}

/// Decodes an image file (the formats of the image crate, plus Photoshop PSD which FreeImage, and so VPX, reads)
fn decode(data: &[u8]) -> Result<image::DynamicImage> {
    if data.starts_with(b"8BPS") {
        let psd = psd::Psd::from_bytes(data).map_err(|e| anyhow!(tr!("PSD cannot be decoded ({e})", "PSD nicht dekodierbar ({e})", "PSD impossible à décoder ({e})")))?;
        let rgba = image::RgbaImage::from_raw(psd.width(), psd.height(), psd.rgba()).ok_or_else(|| anyhow!(tr!("PSD has an invalid size", "PSD hat ungültige Größe", "le PSD a une taille invalide")))?;
        return Ok(image::DynamicImage::ImageRgba8(rgba));
    }
    image::load_from_memory(data).map_err(|e| anyhow!(tr!("image cannot be decoded ({e})", "Bild nicht dekodierbar ({e})", "image impossible à décoder ({e})")))
}

/// Whether the data is a WebP file
pub fn is_webp(data: &[u8]) -> bool {
    data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

/// Re-encodes an image (WebP) as PNG, for FlexDMD which cannot read WebP. The pixels stay the same.
pub fn encode_png(data: &[u8]) -> Result<Vec<u8>> {
    let image = decode(data)?;
    let rgba = image.to_rgba8();
    let image = if rgba.pixels().all(|p| p.0[3] == 255) { image::DynamicImage::ImageRgb8(image.to_rgb8()) } else { image::DynamicImage::ImageRgba8(rgba) };
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| anyhow!(tr!("PNG encoding failed ({e})", "PNG-Kodierung fehlgeschlagen ({e})", "échec de l'encodage PNG ({e})")))?;
    Ok(out.into_inner())
}

/// Re-encodes an HDR image (Radiance .hdr, ...) to EXR with PIZ compression: half floats when no value exceeds
/// the half float range, else 32 bit floats (VPX's EncodeImage for HDR images)
pub fn encode_exr(data: &[u8]) -> Result<Vec<u8>> {
    use exr::prelude::*;
    let image = decode(data)?;
    let has_alpha = image.color().has_alpha();
    let rgba = image.to_rgba32f();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let to_half = rgba.as_raw().iter().all(|v| !v.is_finite() || v.abs() <= 65504.0);
    let encoding = Encoding { compression: Compression::PIZ, ..Encoding::FAST_LOSSLESS };
    let px = |x: usize, y: usize| rgba.get_pixel(x as u32, y as u32).0;
    let mut out = std::io::Cursor::new(Vec::new());
    let written = match (to_half, has_alpha) {
        (true, false) => Image::from_layer(Layer::new((w, h), LayerAttributes::default(), encoding, SpecificChannels::rgb(|Vec2(x, y)| {
            let p = px(x, y);
            (f16::from_f32(p[0]), f16::from_f32(p[1]), f16::from_f32(p[2]))
        })))
        .write()
        .to_buffered(&mut out),
        (true, true) => Image::from_layer(Layer::new((w, h), LayerAttributes::default(), encoding, SpecificChannels::rgba(|Vec2(x, y)| {
            let p = px(x, y);
            (f16::from_f32(p[0]), f16::from_f32(p[1]), f16::from_f32(p[2]), f16::from_f32(p[3]))
        })))
        .write()
        .to_buffered(&mut out),
        (false, false) => Image::from_layer(Layer::new((w, h), LayerAttributes::default(), encoding, SpecificChannels::rgb(|Vec2(x, y)| {
            let p = px(x, y);
            (p[0], p[1], p[2])
        })))
        .write()
        .to_buffered(&mut out),
        (false, true) => Image::from_layer(Layer::new((w, h), LayerAttributes::default(), encoding, SpecificChannels::rgba(|Vec2(x, y)| {
            let p = px(x, y);
            (p[0], p[1], p[2], p[3])
        })))
        .write()
        .to_buffered(&mut out),
    };
    written.map_err(|e| anyhow!(tr!("EXR encoding failed ({e})", "EXR-Kodierung fehlgeschlagen ({e})", "échec de l'encodage EXR ({e})")))?;
    let out = out.into_inner();
    let check = image::load_from_memory_with_format(&out, image::ImageFormat::OpenExr).map_err(|e| anyhow!(tr!("created EXR cannot be decoded ({e})", "erzeugtes EXR nicht dekodierbar ({e})", "l'EXR créé ne peut pas être décodé ({e})")))?;
    if check.width() as usize != w || check.height() as usize != h {
        bail!(tr!("created EXR has the wrong size", "erzeugtes EXR hat falsche Größe", "l'EXR créé a une mauvaise taille"));
    }
    Ok(out)
}

/// Re-encodes an image file to WebP (see the module doc)
pub fn encode_webp(data: &[u8]) -> Result<Encoded> {
    let lossy = is_jpeg(data);
    let image = decode(data)?;
    let (w, h) = (image.width(), image.height());
    let rgba = image.to_rgba8();
    let opaque = rgba.pixels().all(|p| p.0[3] == 255);

    let mut config = webp::WebPConfig::new().map_err(|_| anyhow!(tr!("libwebp configuration failed", "libwebp-Konfiguration fehlgeschlagen", "échec de la configuration de libwebp")))?;
    config.method = 4;
    let quality = if lossy { Some(match estimate_jpeg_quality(data) { 0 => 75, q => q }) } else { None };
    if let Some(q) = quality {
        config.lossless = 0;
        config.quality = q as f32;
    } else {
        config.lossless = 1;
        config.quality = 50.0; // Lossless: the encoding effort; 50 is about a quarter faster than 75 for 0.1 % more bytes
        config.exact = 1; // Keep the colors of fully transparent pixels (seen through filtering at alpha edges)
    }
    let rgb;
    let encoder = if opaque {
        rgb = image.to_rgb8();
        webp::Encoder::from_rgb(rgb.as_raw(), w, h)
    } else {
        webp::Encoder::from_rgba(rgba.as_raw(), w, h)
    };
    let out = encoder.encode_advanced(&config).map_err(|e| anyhow!(tr!("WebP encoding failed ({e:?})", "WebP-Kodierung fehlgeschlagen ({e:?})", "échec de l'encodage WebP ({e:?})")))?.to_vec();

    // Verify: lossless must give exactly the same pixels, lossy must at least decode
    let decoded = webp::Decoder::new(&out).decode().ok_or_else(|| anyhow!(tr!("created WebP cannot be decoded", "erzeugtes WebP nicht dekodierbar", "le WebP créé ne peut pas être décodé")))?;
    if decoded.width() != w || decoded.height() != h {
        bail!(tr!("created WebP has the wrong size", "erzeugtes WebP hat falsche Größe", "le WebP créé a une mauvaise taille"));
    }
    if quality.is_none() {
        let back = decoded.to_image().to_rgba8();
        if back.as_raw() != rgba.as_raw() {
            bail!(tr!("lossless WebP would change pixels", "verlustfreies WebP würde Pixel verändern", "le WebP sans perte modifierait des pixels"));
        }
    }
    Ok(Encoded { data: out, lossy_quality: quality })
}

/// Width and height of an image file
pub fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.starts_with(b"8BPS") {
        let psd = psd::Psd::from_bytes(data).ok()?;
        return Some((psd.width(), psd.height()));
    }
    image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// Scales an image down so that no side is longer than 'max', and encodes it in the format of its
/// kind: EXR for HDR images, lossy WebP for a lossy source, else lossless WebP.
/// Returns the file, its extension and the new size.
pub fn shrink(data: &[u8], hdr: bool, max: u32) -> Result<(Vec<u8>, &'static str, (u32, u32))> {
    use image::{DynamicImage, imageops::FilterType};
    let image = decode(data)?;
    let (w, h) = (image.width(), image.height());
    let scale = max as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * scale).round() as u32).clamp(1, max), ((h as f64 * scale).round() as u32).clamp(1, max));
    // Colors are weighted by their opacity, else the hidden ones of transparent pixels bleed into the edges
    let alpha = image.color().has_alpha();
    let mut pixels = image.to_rgba32f();
    if alpha {
        for p in pixels.pixels_mut() {
            let a = p.0[3];
            p.0[..3].iter_mut().for_each(|c| *c *= a);
        }
    }
    let mut small = image::imageops::resize(&pixels, nw, nh, FilterType::Lanczos3);
    if alpha {
        for p in small.pixels_mut() {
            let a = p.0[3];
            p.0[..3].iter_mut().for_each(|c| *c = if a > 0.0 { (*c / a).max(0.0) } else { 0.0 });
        }
    }
    let small = DynamicImage::ImageRgba32F(small);
    if hdr {
        let small = if alpha { small } else { DynamicImage::ImageRgb32F(small.to_rgb32f()) };
        let mut file = std::io::Cursor::new(Vec::new());
        small.write_to(&mut file, image::ImageFormat::OpenExr).map_err(|e| anyhow!("EXR: {e}"))?;
        return Ok((encode_exr(&file.into_inner())?, ".exr", (nw, nh)));
    }
    let small = if alpha { DynamicImage::ImageRgba8(small.to_rgba8()) } else { DynamicImage::ImageRgb8(small.to_rgb8()) };
    let quality = if is_jpeg(data) {
        Some(match estimate_jpeg_quality(data) { 0 => 75, q => q })
    } else if is_webp(data) && data.windows(4).any(|c| c == b"VP8 ") {
        Some(90)
    } else {
        None
    };
    let rgba = small.to_rgba8();
    let mut config = webp::WebPConfig::new().map_err(|_| anyhow!("libwebp configuration failed"))?;
    config.method = 4;
    match quality {
        Some(q) => config.quality = q as f32,
        None => {
            config.lossless = 1;
            config.quality = 50.0;
            config.exact = 1;
        }
    }
    let rgb;
    let encoder = if alpha {
        webp::Encoder::from_rgba(rgba.as_raw(), nw, nh)
    } else {
        rgb = small.to_rgb8();
        webp::Encoder::from_rgb(rgb.as_raw(), nw, nh)
    };
    let out = encoder.encode_advanced(&config).map_err(|e| anyhow!(tr!("WebP encoding failed ({e:?})", "WebP-Kodierung fehlgeschlagen ({e:?})", "échec de l'encodage WebP ({e:?})")))?.to_vec();
    Ok((out, ".webp", (nw, nh)))
}

/// TableAudit::EstimateJpegQuality: the libjpeg quality matching the quantization tables, else an estimate (0 if unknown)
pub fn estimate_jpeg_quality(data: &[u8]) -> i32 {
    const STD: [[i32; 64]; 2] = [
        [
            16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68,
            109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
        ],
        [
            17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
            99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        ],
    ];
    const NATURAL: [usize; 64] = [
        0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36,
        29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
    ];
    let size = data.len();
    if size < 4 || !is_jpeg(data) {
        return 0;
    }
    let mut tables = [[0i32; 64]; 2];
    let mut has = [false; 2];
    let mut wide16 = [false; 2];
    let mut pos = 2;
    while pos + 4 <= size {
        if data[pos] != 0xFF {
            return 0;
        }
        let marker = data[pos + 1];
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            pos += 2;
            continue;
        }
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let length = ((data[pos + 2] as usize) << 8) | data[pos + 3] as usize;
        if length < 2 || pos + 2 + length > size {
            return 0;
        }
        if marker == 0xDB {
            let end = pos + 2 + length;
            let mut p = pos + 4;
            while p < end {
                let wide = (data[p] >> 4) != 0;
                let id = (data[p] & 0x0F) as usize;
                p += 1;
                if p + if wide { 128 } else { 64 } > end {
                    return 0;
                }
                for k in 0..64 {
                    if id < 2 {
                        tables[id][NATURAL[k]] = if wide { ((data[p] as i32) << 8) | data[p + 1] as i32 } else { data[p] as i32 };
                    }
                    p += if wide { 2 } else { 1 };
                }
                if id < 2 {
                    has[id] = true;
                    wide16[id] = wide;
                }
            }
        }
        pos += 2 + length;
    }
    if !has[0] {
        return 0;
    }
    let matches = |quality: i32| {
        let scale = if quality < 50 { 5000 / quality } else { 200 - quality * 2 };
        (0..2).all(|t| !has[t] || (0..64).all(|i| tables[t][i] == ((STD[t][i] * scale + 50) / 100).clamp(1, if wide16[t] { 32767 } else { 255 })))
    };
    for q in (1..=100).rev() {
        if matches(q) {
            return q;
        }
    }
    let sum: i32 = tables[0].iter().sum();
    let std_sum: i32 = STD[0].iter().sum();
    let scale = 100.0 * sum as f32 / std_sum as f32;
    let quality = if scale <= 100.0 { (200.0 - scale) * 0.5 } else { 5000.0 / scale };
    (quality.round() as i32).clamp(1, 100)
}

#[cfg(test)]
mod shrink_tests {
    use super::*;

    #[test]
    fn images_are_scaled_to_the_limit() {
        for (hdr, format) in [(false, image::ImageFormat::Png), (true, image::ImageFormat::OpenExr)] {
            let pixels = image::Rgba32FImage::from_fn(300, 100, |x, _| image::Rgba([x as f32 / 300.0, 0.5, 0.25, 1.0]));
            let image = image::DynamicImage::ImageRgba32F(pixels);
            let image = if hdr { image } else { image::DynamicImage::ImageRgba8(image.to_rgba8()) };
            let mut file = std::io::Cursor::new(Vec::new());
            image.write_to(&mut file, format).unwrap();
            let (small, extension, size) = shrink(&file.into_inner(), hdr, 150).unwrap();
            assert_eq!((extension, size), (if hdr { ".exr" } else { ".webp" }, (150, 50)));
            assert_eq!(dimensions(&small), Some((150, 50)));
        }
    }
}
