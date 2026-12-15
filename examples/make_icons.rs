//! Makes assets/logo.png (512 px, shown in the GUI) and assets/logo.ico (the icon of both programs) from
//! assets/logo-1024.png, which is exported from assets/logo.vectorcraft (VectorCraft): cargo run --release --example make_icons

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, Rgba, RgbaImage, imageops};

/// Scaled with premultiplied alpha, so that the transparent corners leave no dark fringe
fn scaled(source: &RgbaImage, size: u32) -> RgbaImage {
    let mut pre = image::Rgba32FImage::from_fn(source.width(), source.height(), |x, y| {
        let p = source.get_pixel(x, y).0;
        let a = p[3] as f32 / 255.0;
        Rgba([p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a])
    });
    pre = imageops::resize(&pre, size, size, imageops::FilterType::Lanczos3);
    RgbaImage::from_fn(size, size, |x, y| {
        let p = pre.get_pixel(x, y).0;
        let a = p[3].clamp(0.0, 1.0);
        let un = |v: f32| if a > 0.0 { (v / a * 255.0).clamp(0.0, 255.0) as u8 } else { 0 };
        Rgba([un(p[0]), un(p[1]), un(p[2]), (a * 255.0).round() as u8])
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = image::open("assets/logo-1024.png")?.to_rgba8();
    scaled(&source, 512).save("assets/logo.png")?;
    let frames = [16, 24, 32, 48, 64, 128, 256]
        .into_iter()
        .map(|s| IcoFrame::as_png(scaled(&source, s).as_raw(), s, s, ExtendedColorType::Rgba8))
        .collect::<Result<Vec<_>, _>>()?;
    IcoEncoder::new(std::fs::File::create("assets/logo.ico")?).encode_images(&frames)?;
    Ok(())
}
