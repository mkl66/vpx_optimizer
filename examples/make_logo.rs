//! Draws the logo (a pinball squeezed in a screw press) and writes assets/logo.png and assets/logo.ico:
//! cargo run --release --example make_logo

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, Rgba, RgbaImage, imageops};

type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn hex(c: u32) -> Rgb {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

/// Signed distance to a rounded rectangle
fn rounded(x: f32, y: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32) -> f32 {
    let qx = (x - (x0 + x1) / 2.0).abs() - (x1 - x0) / 2.0 + r;
    let qy = (y - (y0 + y1) / 2.0).abs() - (y1 - y0) / 2.0 + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn segment(x: f32, y: f32, (ax, ay, bx, by): (f32, f32, f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

/// A metal bar: bright edge, color gradient, dark lower rim
fn metal(x: f32, y: f32, rect: (f32, f32, f32, f32), r: f32, light: u32, dark: u32, vertical: bool) -> Option<Rgb> {
    let d = rounded(x, y, rect, r);
    if d > 0.0 {
        return None;
    }
    if d > -7.0 {
        return Some(mix(hex(dark), [0.0; 3], 0.45));
    }
    // Position across the bar: 0 lit side, 1 shadow side
    let t = if vertical { (x - rect.0) / (rect.2 - rect.0) } else { (y - rect.1) / (rect.3 - rect.1) };
    let base = mix(hex(light), hex(dark), t);
    let shine = (-((t - 0.25) / 0.09).powi(2)).exp();
    Some(mix(base, [255.0; 3], shine * 0.65))
}

const BALL: (f32, f32, f32, f32) = (512.0, 590.0, 238.0, 202.0);

/// The chrome ball, squeezed flat by the press
fn ball(x: f32, y: f32) -> Option<Rgb> {
    let (cx, cy, rx, ry) = BALL;
    let (u, v) = ((x - cx) / rx, (y - cy) / ry);
    let r2 = u * u + v * v;
    if r2 > 1.0 {
        return None;
    }
    let nz = (1.0 - r2).sqrt();
    let (reflect_x, reflect_y) = (2.0 * nz * u, 2.0 * nz * v);
    // Mirrored surroundings: bright sky above, a dark horizon, a colored floor below
    let horizon = reflect_y + 0.12 * (reflect_x * 3.0).sin();
    let mut c = if horizon < 0.02 {
        mix(hex(0x6f8fd0), hex(0xf4fbff), (-horizon * 1.5).min(1.0))
    } else {
        mix(hex(0x160d33), hex(0x8a5cf0), (horizon - 0.05) * 1.1)
    };
    // Reflections of the orange plate above, the magenta plate below and the cyan columns
    c = mix(c, hex(0xffa21f), (-v - 0.62) * 3.0 * (1.0 - u.abs()));
    c = mix(c, hex(0xff2f92), (v - 0.55) * 2.4 * (1.0 - u.abs() * 0.7));
    c = mix(c, hex(0x1fe5ff), (u.abs() - 0.68) * 2.6 * (1.0 - v.abs()));
    // Rim and highlights
    c = mix(c, hex(0x0b0820), (r2 - 0.86) * 6.0);
    let spot = |px: f32, py: f32, s: f32| (-(((u - px).powi(2) + (v - py).powi(2)) / (s * s))).exp();
    c = mix(c, [255.0; 3], spot(-0.36, -0.40, 0.17) * 1.2);
    c = mix(c, [255.0; 3], spot(0.42, 0.34, 0.08) * 0.8);
    Some(c)
}

fn pixel(x: f32, y: f32) -> Option<Rgb> {
    // Tile with a gradient border
    let tile = rounded(x, y, (24.0, 24.0, 1000.0, 1000.0), 200.0);
    if tile > 0.0 {
        return None;
    }
    if tile > -18.0 {
        return Some(mix(hex(0x1fe5ff), hex(0xff2f92), (x + y - 200.0) / 1650.0));
    }
    let glow = (-((x - 512.0).powi(2) + (y - 590.0).powi(2)) / 90000.0).exp();
    let mut c = mix(mix(hex(0x1c0f3f), hex(0x04040a), y / 1000.0), hex(0x6a1fb0), glow * 0.75);

    // Columns and top beam of the press
    for rect in [(150.0, 190.0, 222.0, 900.0), (802.0, 190.0, 874.0, 900.0)] {
        if let Some(m) = metal(x, y, rect, 20.0, 0x5cf2ff, 0x1259c9, true) {
            c = m;
        }
    }
    if let Some(m) = metal(x, y, (118.0, 158.0, 906.0, 252.0), 30.0, 0x6af5ff, 0x1662d4, false) {
        c = m;
    }
    for bx in [186.0, 838.0] {
        let d = (x - bx).hypot(y - 205.0);
        if d < 22.0 {
            c = mix(hex(0xfff3a0), hex(0xc98500), d / 22.0);
        }
    }
    // Spindle with thread
    if let Some(m) = metal(x, y, (468.0, 100.0, 556.0, 338.0), 8.0, 0xf2f4ff, 0x6c7394, true) {
        c = m;
        if y > 254.0 && ((y + (x - 468.0) * 0.35) / 26.0).fract() < 0.34 {
            c = mix(c, [0.0; 3], 0.45);
        }
    }
    // Hand wheel
    if let Some(m) = metal(x, y, (330.0, 76.0, 694.0, 122.0), 23.0, 0xff8a5c, 0xd1123f, false) {
        c = m;
    }
    for kx in [330.0, 694.0, 512.0] {
        let d = (x - kx).hypot(y - 99.0);
        if d < 44.0 {
            let shine = (-((x - kx + 13.0).powi(2) + (y - 85.0).powi(2)) / 180.0).exp();
            c = mix(mix(hex(0xff7a4d), hex(0x9c0730), d / 44.0), [255.0; 3], shine);
        }
    }
    // Press plates and base
    if let Some(m) = metal(x, y, (240.0, 320.0, 784.0, 394.0), 18.0, 0xffe14a, 0xf26a00, false) {
        c = m;
    }
    if let Some(m) = metal(x, y, (240.0, 786.0, 784.0, 860.0), 18.0, 0xff62b0, 0xb3086a, false) {
        c = m;
    }
    if let Some(m) = metal(x, y, (108.0, 858.0, 916.0, 946.0), 28.0, 0x6af5ff, 0x1662d4, false) {
        c = m;
    }
    // Sparks of the pressure
    let sparks = [
        (278.0, 500.0, 244.0, 466.0),
        (264.0, 590.0, 236.0, 590.0),
        (278.0, 680.0, 244.0, 714.0),
    ];
    for (ax, ay, bx, by) in sparks {
        if segment(x, y, (ax, ay, bx, by)) < 11.0 || segment(x, y, (1024.0 - ax, ay, 1024.0 - bx, by)) < 11.0 {
            c = hex(0xfff04d);
        }
    }
    if let Some(b) = ball(x, y) {
        c = b;
    }
    Some(c)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const BIG: u32 = 2048;
    let big = RgbaImage::from_fn(BIG, BIG, |px, py| {
        let s = 1024.0 / BIG as f32;
        match pixel((px as f32 + 0.5) * s, (py as f32 + 0.5) * s) {
            Some(c) => Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255]),
            None => Rgba([0, 0, 0, 0]),
        }
    });
    // Scaled with premultiplied alpha, so that the transparent corners leave no dark fringe
    let scaled = |size: u32| {
        let mut pre = image::Rgba32FImage::from_fn(BIG, BIG, |x, y| {
            let p = big.get_pixel(x, y).0;
            let a = p[3] as f32 / 255.0;
            Rgba([p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a])
        });
        pre = imageops::resize(&pre, size, size, imageops::FilterType::CatmullRom);
        RgbaImage::from_fn(size, size, |x, y| {
            let p = pre.get_pixel(x, y).0;
            let a = p[3].clamp(0.0, 1.0);
            let un = |v: f32| if a > 0.0 { (v / a * 255.0).clamp(0.0, 255.0) as u8 } else { 0 };
            Rgba([un(p[0]), un(p[1]), un(p[2]), (a * 255.0).round() as u8])
        })
    };
    std::fs::create_dir_all("assets")?;
    scaled(512).save("assets/logo.png")?;
    let frames = [16, 24, 32, 48, 64, 128, 256]
        .into_iter()
        .map(|s| IcoFrame::as_png(scaled(s).as_raw(), s, s, ExtendedColorType::Rgba8))
        .collect::<Result<Vec<_>, _>>()?;
    IcoEncoder::new(std::fs::File::create("assets/logo.ico")?).encode_images(&frames)?;
    Ok(())
}
