//! The backglass of a table (.directb2s, XML with the images as base64): its PNG images are compressed
//! again without loss. Size, pixels and color settings stay, and they stay PNG, as the B2S server
//! reads no WebP.

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use rayon::prelude::*;

/// The start of a base64 PNG in an attribute
const START: &str = "=\"iVBORw0KGgo";
const BREAKS: [&str; 2] = ["&#xD;&#xA;", "&#xA;"];
/// Chunks that say how to show the pixels, and are kept
const KEPT: [&[u8; 4]; 5] = [b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"pHYs"];

pub struct Backglass {
    pub xml: Vec<u8>,
    pub images: usize,
    pub smaller: usize,
}

/// The chunks of a PNG file: type and whole chunk
fn chunks(png: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 8;
    while let Some(length) = png.get(pos..pos + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize) {
        let Some(chunk) = png.get(pos..pos + 12 + length) else { break };
        out.push((&chunk[4..8], chunk));
        pos += 12 + length;
    }
    out
}

/// The same picture in a smaller PNG, if there is one
fn recompress(png: &[u8]) -> Option<Vec<u8>> {
    let old = chunks(png);
    if old.iter().any(|(t, _)| *t == b"acTL") {
        return None; // animated
    }
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    let mut encoded = Vec::new();
    image.write_with_encoder(PngEncoder::new_with_quality(&mut encoded, CompressionType::Best, FilterType::Adaptive)).ok()?;
    let back = image::load_from_memory_with_format(&encoded, image::ImageFormat::Png).ok()?;
    if back.color() != image.color() || back.as_bytes() != image.as_bytes() {
        return None;
    }
    let mut out = encoded[..8].to_vec();
    for (kind, chunk) in chunks(&encoded) {
        out.extend_from_slice(chunk);
        if kind == b"IHDR" {
            old.iter().filter(|(t, _)| KEPT.iter().any(|k| *k == *t)).for_each(|(_, c)| out.extend_from_slice(c));
        }
    }
    (out.len() < png.len()).then_some(out)
}

/// The attribute value (base64, maybe broken into lines) with a smaller image
fn rewrite(value: &str) -> Option<String> {
    let line_break = BREAKS.into_iter().find(|b| value.contains(b));
    let width = line_break.and_then(|b| value.find(b)).unwrap_or(0);
    let mut plain = value.to_string();
    for b in BREAKS {
        plain = plain.replace(b, "");
    }
    plain.retain(|c| !c.is_ascii_whitespace());
    let smaller = STANDARD.encode(recompress(&STANDARD.decode(plain).ok()?)?);
    Some(match line_break {
        Some(b) if width > 0 => {
            let lines: Vec<&str> = smaller.as_bytes().chunks(width).map(|c| std::str::from_utf8(c).unwrap()).collect();
            let mut text = lines.join(b);
            if value.ends_with(b) {
                text.push_str(b);
            }
            text
        }
        _ => smaller,
    })
}

pub fn optimize(xml: &[u8]) -> Result<Backglass> {
    let text = std::str::from_utf8(xml).context("the .directb2s file is not UTF-8")?;
    let mut values = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find(START) {
        let start = from + found + 2;
        let Some(length) = text[start..].find('"') else { break };
        values.push(start..start + length);
        from = start + length;
    }
    let new: Vec<Option<String>> = values.par_iter().map(|r| rewrite(&text[r.clone()])).collect();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (range, value) in values.iter().zip(&new) {
        if let Some(value) = value {
            out.push_str(&text[last..range.start]);
            out.push_str(value);
            last = range.end;
        }
    }
    out.push_str(&text[last..]);
    Ok(Backglass { images: values.len(), smaller: new.iter().filter(|v| v.is_some()).count(), xml: out.into_bytes() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_get_smaller_and_stay_the_same() {
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(200, 100, |x, y| image::Rgba([x as u8, y as u8, 0, 255])));
        let mut png = Vec::new();
        image.write_with_encoder(PngEncoder::new_with_quality(&mut png, CompressionType::Uncompressed, FilterType::NoFilter)).unwrap();
        let encoded = STANDARD.encode(&png);
        let lines: Vec<&str> = encoded.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap()).collect();
        let xml = format!("<a>\r\n <BackglassImage Value=\"{}\" />\r\n</a>\r\n", lines.join("&#xD;&#xA;"));
        let result = optimize(xml.as_bytes()).unwrap();
        assert_eq!((result.images, result.smaller), (1, 1));
        let new = String::from_utf8(result.xml).unwrap();
        assert!(new.len() < xml.len() && new.ends_with("\" />\r\n</a>\r\n"));
        let value = new.split('"').nth(1).unwrap().replace("&#xD;&#xA;", "");
        let back = image::load_from_memory(&STANDARD.decode(value).unwrap()).unwrap();
        assert_eq!(back.as_bytes(), image.as_bytes());
    }
}
