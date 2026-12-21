//! Colors and colored widgets: the look of VPX Optimizer (dark brushed metal, pinball colors),
//! a light look (light brushed metal, darker pinball colors), or blue or green anodized metal, chosen at the top right.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Shape, Stroke, Vec2, epaint::Mesh, pos2, vec2};
use crate::batch::{Lang, tr};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The look of the user interface
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Dark,
    Light,
    Blue,
    Green,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Dark, Look::Light, Look::Blue, Look::Green];

    pub fn code(self) -> &'static str {
        match self {
            Look::Dark => "dark",
            Look::Light => "light",
            Look::Blue => "blue",
            Look::Green => "green",
        }
    }

    pub fn from_code(code: &str) -> Option<Look> {
        let code = code.trim().to_lowercase();
        Look::ALL.into_iter().find(|l| l.code() == code)
    }

    pub fn name(self, lang: Lang) -> &'static str {
        match self {
            Look::Dark => tr(lang, "Dark", "Dunkel", "Sombre"),
            Look::Light => tr(lang, "Light", "Hell", "Clair"),
            Look::Blue => tr(lang, "Blue", "Blau", "Bleu"),
            Look::Green => tr(lang, "Green", "Grün", "Vert"),
        }
    }

    fn palette(self) -> &'static Palette {
        match self {
            Look::Dark => &DARK,
            Look::Light => &LIGHT,
            Look::Blue => &BLUE,
            Look::Green => &GREEN,
        }
    }
}

/// The current look, as its place in Look::ALL
static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn get() -> Look {
    Look::ALL[CURRENT.load(Ordering::Relaxed)]
}

/// The colors of one look
struct Palette {
    cyan: Color32,
    orange: Color32,
    pink: Color32,
    yellow: Color32,
    green: Color32,
    teal: Color32,
    button: Color32,
    red: Color32,
    gray: Color32,
    text: Color32,
    /// Names (tables, folders): white on dark, nearly black on light
    strong: Color32,
    /// The background of a card
    card: Color32,
    /// The background of an input field, of the drop zone
    field: Color32,
    /// The background of windows and menus
    window: Color32,
    faint: Color32,
    selection: Color32,
    /// Separators and the edges of windows
    border: Color32,
    /// Background and edge of buttons and fields: at rest, hovered, pressed, open
    widgets: [(Color32, Color32); 4],
}

const DARK: Palette = Palette {
    cyan: Color32::from_rgb(0x1f, 0xe5, 0xff),
    orange: Color32::from_rgb(0xff, 0x9f, 0x1c),
    pink: Color32::from_rgb(0xff, 0x2f, 0x92),
    yellow: Color32::from_rgb(0xff, 0xf0, 0x4d),
    green: Color32::from_rgb(0x39, 0xf2, 0x8b),
    teal: Color32::from_rgb(0x2e, 0xd6, 0xa8),
    button: Color32::from_rgb(0x7d, 0xf5, 0x9b),
    red: Color32::from_rgb(0xff, 0x55, 0x5f),
    gray: Color32::from_rgb(0x9c, 0xac, 0xa3),
    text: Color32::from_rgb(0xdc, 0xe6, 0xe0),
    strong: Color32::WHITE,
    // the metal shines through a little (premultiplied)
    card: Color32::from_rgba_premultiplied(0x05, 0x0c, 0x08, 0xc8),
    field: Color32::from_rgb(0x0b, 0x1d, 0x15),
    window: Color32::from_rgb(0x07, 0x16, 0x10),
    faint: Color32::from_rgb(0x0d, 0x1c, 0x16),
    selection: Color32::from_rgb(0x1f, 0x6b, 0x47),
    border: Color32::from_rgb(0x1f, 0x4a, 0x36),
    widgets: [
        (Color32::from_rgb(0x12, 0x35, 0x26), Color32::from_rgb(0x2f, 0x7d, 0x55)),
        (Color32::from_rgb(0x1c, 0x52, 0x39), Color32::from_rgb(0x7d, 0xf5, 0x9b)),
        (Color32::from_rgb(0x27, 0x70, 0x4d), Color32::from_rgb(0x7d, 0xf5, 0x9b)),
        (Color32::from_rgb(0x12, 0x35, 0x26), Color32::from_rgb(0x7d, 0xf5, 0x9b)),
    ],
};

const LIGHT: Palette = Palette {
    cyan: Color32::from_rgb(0x00, 0x6f, 0x9e),
    orange: Color32::from_rgb(0xb8, 0x55, 0x00),
    pink: Color32::from_rgb(0xc0, 0x12, 0x6a),
    yellow: Color32::from_rgb(0x7a, 0x60, 0x00),
    green: Color32::from_rgb(0x0f, 0x7a, 0x3e),
    teal: Color32::from_rgb(0x2b, 0xb8, 0x90),
    button: Color32::from_rgb(0x7d, 0xe0, 0x98),
    red: Color32::from_rgb(0xc6, 0x28, 0x28),
    gray: Color32::from_rgb(0x4c, 0x58, 0x52),
    text: Color32::from_rgb(0x1e, 0x28, 0x23),
    strong: Color32::from_rgb(0x0a, 0x0f, 0x0c),
    card: Color32::from_rgb(0xfb, 0xfd, 0xfc),
    field: Color32::from_rgb(0xee, 0xf5, 0xf1),
    window: Color32::WHITE,
    faint: Color32::from_rgb(0xe8, 0xef, 0xeb),
    selection: Color32::from_rgb(0xa6, 0xe3, 0xbe),
    border: Color32::from_rgb(0xb4, 0xd0, 0xc0),
    widgets: [
        (Color32::from_rgb(0xe2, 0xf2, 0xe8), Color32::from_rgb(0x8c, 0xc0, 0xa2)),
        (Color32::from_rgb(0xcf, 0xee, 0xdb), Color32::from_rgb(0x2f, 0x9e, 0x5c)),
        (Color32::from_rgb(0xb5, 0xe5, 0xc7), Color32::from_rgb(0x2f, 0x9e, 0x5c)),
        (Color32::from_rgb(0xe2, 0xf2, 0xe8), Color32::from_rgb(0x2f, 0x9e, 0x5c)),
    ],
};

/// Blue anodized aluminium
const BLUE: Palette = Palette {
    cyan: Color32::from_rgb(0x5f, 0xe3, 0xff),
    orange: Color32::from_rgb(0xff, 0xb3, 0x47),
    pink: Color32::from_rgb(0xff, 0x8a, 0xc0),
    yellow: Color32::from_rgb(0xff, 0xe8, 0x66),
    green: Color32::from_rgb(0x5c, 0xf2, 0xa6),
    teal: Color32::from_rgb(0x3f, 0xb8, 0xf0),
    button: Color32::from_rgb(0x8f, 0xd0, 0xff),
    red: Color32::from_rgb(0xff, 0x8a, 0x90),
    gray: Color32::from_rgb(0xb0, 0xc3, 0xdb),
    text: Color32::from_rgb(0xe2, 0xec, 0xfa),
    strong: Color32::WHITE,
    card: Color32::from_rgba_premultiplied(0x04, 0x0e, 0x20, 0xc0),
    field: Color32::from_rgb(0x0a, 0x1f, 0x3d),
    window: Color32::from_rgb(0x08, 0x18, 0x2f),
    faint: Color32::from_rgb(0x0f, 0x23, 0x40),
    selection: Color32::from_rgb(0x1f, 0x5a, 0x9c),
    border: Color32::from_rgb(0x2a, 0x54, 0x88),
    widgets: [
        (Color32::from_rgb(0x14, 0x35, 0x60), Color32::from_rgb(0x3a, 0x78, 0xb8)),
        (Color32::from_rgb(0x1d, 0x4c, 0x86), Color32::from_rgb(0x8f, 0xd0, 0xff)),
        (Color32::from_rgb(0x27, 0x63, 0xa8), Color32::from_rgb(0x8f, 0xd0, 0xff)),
        (Color32::from_rgb(0x14, 0x35, 0x60), Color32::from_rgb(0x8f, 0xd0, 0xff)),
    ],
};

/// Green anodized aluminium
const GREEN: Palette = Palette {
    cyan: Color32::from_rgb(0x7d, 0xea, 0xff),
    orange: Color32::from_rgb(0xff, 0xb8, 0x4d),
    pink: Color32::from_rgb(0xff, 0x9a, 0xcb),
    yellow: Color32::from_rgb(0xff, 0xf0, 0x6a),
    green: Color32::from_rgb(0x6d, 0xff, 0x9e),
    teal: Color32::from_rgb(0x35, 0xd3, 0x9a),
    button: Color32::from_rgb(0xa6, 0xf5, 0x8c),
    red: Color32::from_rgb(0xff, 0x9a, 0x90),
    gray: Color32::from_rgb(0xb0, 0xcb, 0xb8),
    text: Color32::from_rgb(0xe4, 0xf4, 0xe8),
    strong: Color32::WHITE,
    card: Color32::from_rgba_premultiplied(0x03, 0x18, 0x0c, 0xc0),
    field: Color32::from_rgb(0x08, 0x29, 0x1a),
    window: Color32::from_rgb(0x06, 0x20, 0x0f),
    faint: Color32::from_rgb(0x0d, 0x2e, 0x19),
    selection: Color32::from_rgb(0x2a, 0x8a, 0x4c),
    border: Color32::from_rgb(0x2c, 0x6a, 0x42),
    widgets: [
        (Color32::from_rgb(0x12, 0x45, 0x2a), Color32::from_rgb(0x3f, 0x9a, 0x5c)),
        (Color32::from_rgb(0x1b, 0x60, 0x39), Color32::from_rgb(0xa6, 0xf5, 0x8c)),
        (Color32::from_rgb(0x25, 0x7a, 0x4a), Color32::from_rgb(0xa6, 0xf5, 0x8c)),
        (Color32::from_rgb(0x12, 0x45, 0x2a), Color32::from_rgb(0xa6, 0xf5, 0x8c)),
    ],
};

fn pal() -> &'static Palette {
    get().palette()
}

pub fn cyan() -> Color32 { pal().cyan }
pub fn orange() -> Color32 { pal().orange }
pub fn pink() -> Color32 { pal().pink }
pub fn yellow() -> Color32 { pal().yellow }
pub fn green() -> Color32 { pal().green }
pub fn teal() -> Color32 { pal().teal }
/// The color of every button
pub fn button_color() -> Color32 { pal().button }
pub fn red() -> Color32 { pal().red }
pub fn gray() -> Color32 { pal().gray }
pub fn text() -> Color32 { pal().text }
/// Names of tables and folders
pub fn strong() -> Color32 { pal().strong }

const LOGO: &[u8] = include_bytes!("../../assets/logo.png");

/// The logo as RGBA pixels: width, height, data
pub fn logo_rgba() -> (u32, u32, Vec<u8>) {
    let img = image::load_from_memory(LOGO).expect("embedded logo").to_rgba8();
    (img.width(), img.height(), img.into_raw())
}

/// Sets the look of the whole program
pub fn apply(ctx: &egui::Context, look: Look) {
    CURRENT.store(Look::ALL.iter().position(|l| *l == look).unwrap_or(0), Ordering::Relaxed);
    let p = pal();
    // blue and green are dark looks, too
    let light = look == Look::Light;
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    // the window itself has the metal as its background
    v.panel_fill = if light { Color32::from_rgb(0xf1, 0xf4, 0xf2) } else { Color32::BLACK };
    v.window_fill = p.window;
    v.faint_bg_color = p.faint;
    v.selection.bg_fill = p.selection;
    v.extreme_bg_color = p.field;
    v.hyperlink_color = p.cyan;
    v.selection.stroke = Stroke::new(1.0, p.cyan);
    let radius = CornerRadius::same(7);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    for (state, (fill, line)) in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open].into_iter().zip(p.widgets) {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, line);
        state.corner_radius = radius;
    }
    if light {
        w.inactive.fg_stroke = Stroke::new(1.0, p.text);
        w.hovered.fg_stroke = Stroke::new(1.5, p.strong);
        w.active.fg_stroke = Stroke::new(1.5, p.strong);
        w.open.fg_stroke = Stroke::new(1.0, p.strong);
    }
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 4.0);
    });
}

/// Height of every button
const BUTTON_HEIGHT: f32 = 30.0;

/// The outline of a rounded rectangle, clockwise from the top left
fn rounded_points(rect: Rect, r: f32) -> Vec<Pos2> {
    use std::f32::consts::{FRAC_PI_2, PI};
    const SEGMENTS: usize = 6;
    let corners = [
        (rect.left_top() + vec2(r, r), PI),
        (rect.right_top() + vec2(-r, r), PI * 1.5),
        (rect.right_bottom() + vec2(-r, -r), 0.0),
        (rect.left_bottom() + vec2(r, -r), FRAC_PI_2),
    ];
    let mut points = Vec::with_capacity(4 * (SEGMENTS + 1));
    for (center, start) in corners {
        for i in 0..=SEGMENTS {
            points.push(center + Vec2::angled(start + FRAC_PI_2 * i as f32 / SEGMENTS as f32) * r);
        }
    }
    points
}

/// Fills a rounded rectangle with a gradient from 'top' to 'bottom'
fn gradient(painter: &egui::Painter, rect: Rect, r: f32, top: Color32, bottom: Color32) {
    let points = rounded_points(rect, r);
    let n = points.len() as u32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), top.lerp_to_gamma(bottom, 0.5));
    for p in &points {
        mesh.colored_vertex(*p, top.lerp_to_gamma(bottom, ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0)));
    }
    for i in 0..n {
        mesh.add_triangle(0, i + 1, (i + 1) % n + 1);
    }
    painter.add(Shape::mesh(mesh));
}

/// What a button shows
enum Face<'a> {
    Text(&'a str),
    Folder,
}

/// The one look of all buttons: a raised key with light from the top, pressed in while the mouse is down or when selected
fn key(ui: &mut egui::Ui, enabled: bool, selected: bool, face: Face, min_width: f32) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let font = egui::FontId::proportional(15.0);
        let galley = match face {
            Face::Text(text) => Some(ui.painter().layout_no_wrap(text.into(), font, Color32::BLACK)),
            Face::Folder => None,
        };
        let width = galley.as_ref().map_or(BUTTON_HEIGHT + 10.0, |g| g.size().x + 24.0).max(min_width);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, BUTTON_HEIGHT), egui::Sense::click());
        let on = ui.is_enabled();
        let down = on && (selected || response.is_pointer_button_down_on());
        let hover = on && response.hovered();
        let painter = ui.painter();
        let (white, black) = (Color32::WHITE, Color32::BLACK);
        let mut face_color = button_color();
        if hover {
            face_color = face_color.lerp_to_gamma(white, 0.15);
        }
        if !on {
            face_color = face_color.lerp_to_gamma(pal().field, 0.65);
        }
        let radius = 9.0;
        let body = if down { rect.translate(vec2(0.0, 1.0)) } else { rect.translate(vec2(0.0, -1.0)) };
        if !down {
            // the key stands on the metal and throws a shadow
            let shadow = if get() == Look::Light { 70 } else { 150 };
            gradient(painter, rect.translate(vec2(0.0, 2.5)).expand2(vec2(-0.5, 0.0)), radius, Color32::from_black_alpha(shadow / 2), Color32::from_black_alpha(shadow));
        }
        let (top, bottom) = if down {
            (face_color.lerp_to_gamma(black, 0.38), face_color.lerp_to_gamma(black, 0.08))
        } else {
            (face_color.lerp_to_gamma(white, 0.55), face_color.lerp_to_gamma(black, 0.28))
        };
        gradient(painter, body, radius, top, bottom);
        let outline = face_color.lerp_to_gamma(black, 0.7);
        painter.add(Shape::closed_line(rounded_points(body, radius), Stroke::new(1.0, outline)));
        let inner = body.shrink(1.0);
        if down {
            // the shadow of the upper edge falls into the key
            painter.line_segment([inner.left_top() + vec2(radius * 0.7, 0.0), inner.right_top() + vec2(-radius * 0.7, 0.0)], Stroke::new(1.5, Color32::from_black_alpha(110)));
        } else {
            painter.line_segment([inner.left_top() + vec2(radius * 0.7, 0.5), inner.right_top() + vec2(-radius * 0.7, 0.5)], Stroke::new(1.0, Color32::from_white_alpha(170)));
        }
        let ink = if on { black } else { black.gamma_multiply(0.45) };
        let center = body.center() + if down { vec2(0.0, 0.5) } else { Vec2::ZERO };
        match galley {
            Some(g) => {
                // the built-in font has no bold face, so the text is drawn twice, slightly shifted
                let at = center - g.size() / 2.0;
                painter.galley(at, g.clone(), ink);
                painter.galley(at + vec2(0.6, 0.0), g, ink);
            }
            None => folder(painter, center, ink),
        }
        response
    })
    .inner
}

/// An open folder, drawn as shapes (the built-in fonts have no such symbol)
fn folder(painter: &egui::Painter, center: Pos2, ink: Color32) {
    let back = Rect::from_center_size(center + vec2(0.0, -1.0), vec2(16.0, 11.0));
    painter.rect_filled(Rect::from_min_size(back.left_top() + vec2(0.0, -2.0), vec2(7.0, 3.0)), 1.5, ink.gamma_multiply(0.85));
    painter.rect_filled(back, 1.5, ink.gamma_multiply(0.85));
    let front = [
        back.left_bottom() + vec2(2.0, 0.0),
        back.left_bottom() + vec2(4.0, -6.0),
        back.right_bottom() + vec2(2.0, -6.0),
        back.right_bottom(),
    ];
    painter.add(Shape::convex_polygon(front.to_vec(), ink, Stroke::NONE));
}

/// The big (stop) button
pub fn action_button(ui: &mut egui::Ui, enabled: bool, text: &str) -> bool {
    key(ui, enabled, false, Face::Text(text), 110.0).clicked()
}

/// A second big button with an explanation shown on hover
pub fn hinted_action_button(ui: &mut egui::Ui, enabled: bool, text: &str, hint: &str) -> bool {
    key(ui, enabled, false, Face::Text(text), 110.0).on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

/// Any other button
pub fn button(ui: &mut egui::Ui, enabled: bool, text: &str) -> bool {
    key(ui, enabled, false, Face::Text(text), 30.0).clicked()
}

/// A tab: pressed in while it is the selected one
pub fn tab_button(ui: &mut egui::Ui, selected: bool, text: &str) -> bool {
    key(ui, true, selected, Face::Text(text), 120.0).clicked()
}

/// The button that opens a file or folder dialog
pub fn folder_button(ui: &mut egui::Ui, enabled: bool, hint: &str) -> bool {
    key(ui, enabled, false, Face::Folder, 0.0).on_hover_text(hint).clicked()
}

/// A toggle switch between two states, each with its label: 'off' on the left, 'on' on the right; the active one is lit
pub fn toggle(ui: &mut egui::Ui, value: &mut bool, off: &str, on: &str, hint: &str) -> egui::Response {
    ui.horizontal(|ui| {
        let label = |ui: &mut egui::Ui, text: &str, active: bool| {
            let rich = RichText::new(text).color(if active { strong() } else { gray() });
            ui.label(if active { rich.strong() } else { rich });
        };
        label(ui, off, !*value);
        let (rect, mut response) = ui.allocate_exact_size(Vec2::new(46.0, 24.0), egui::Sense::click());
        if response.clicked() {
            *value = !*value;
            response.mark_changed();
        }
        let enabled = ui.is_enabled();
        let t = ui.ctx().animate_bool_with_time(response.id, *value, 0.12);
        let painter = ui.painter();
        // the track is a groove: dark inside, the lit state glows in the color of the buttons
        let track = rect.shrink2(vec2(0.0, 2.0));
        let lit = button_color().lerp_to_gamma(Color32::BLACK, 0.35);
        let inside = pal().field.lerp_to_gamma(lit, t);
        gradient(painter, track, track.height() / 2.0, inside.lerp_to_gamma(Color32::BLACK, 0.45), inside);
        painter.add(Shape::closed_line(rounded_points(track, track.height() / 2.0), Stroke::new(1.0, pal().border)));
        // the knob is a raised disc
        let radius = track.height() / 2.0 + 1.0;
        let x = egui::lerp((track.left() + radius - 1.0)..=(track.right() - radius + 1.0), t);
        let center = pos2(x, track.center().y);
        let mut face = button_color();
        if response.hovered() && enabled {
            face = face.lerp_to_gamma(Color32::WHITE, 0.15);
        }
        painter.circle_filled(center + vec2(0.0, 1.5), radius, Color32::from_black_alpha(130));
        let mut mesh = Mesh::default();
        mesh.colored_vertex(center, face.lerp_to_gamma(Color32::BLACK, 0.1));
        const N: u32 = 24;
        for i in 0..N {
            let d = Vec2::angled(std::f32::consts::TAU * i as f32 / N as f32);
            mesh.colored_vertex(center + d * radius, face.lerp_to_gamma(Color32::WHITE, 0.55).lerp_to_gamma(face.lerp_to_gamma(Color32::BLACK, 0.3), d.y * 0.5 + 0.5));
            mesh.add_triangle(0, i + 1, (i + 1) % N + 1);
        }
        painter.add(Shape::mesh(mesh));
        painter.circle_stroke(center, radius, Stroke::new(1.0, face.lerp_to_gamma(Color32::BLACK, 0.7)));
        label(ui, on, *value);
        response.on_hover_text(hint)
    })
    .inner
}

/// A groove engraved into the metal: dark on its upper edge, lit on the lower one
pub fn groove(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), egui::Sense::hover());
    let painter = ui.painter();
    let light = get() == Look::Light;
    let (dark, lit) = if light { (Color32::from_black_alpha(95), Color32::from_white_alpha(230)) } else { (Color32::from_black_alpha(200), Color32::from_white_alpha(80)) };
    let x = rect.x_range();
    let y = rect.top() + 1.0;
    painter.rect_filled(Rect::from_x_y_ranges(x, y..=y + 2.0), 1.0, dark);
    painter.rect_filled(Rect::from_x_y_ranges(x, y + 2.0..=y + 3.2), 0.5, lit);
}

/// A colored frame around a group
pub fn card<R>(ui: &mut egui::Ui, color: Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(pal().card)
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The program name, bold and cyan (the built-in font has no bold face, so it is drawn several times, slightly shifted)
pub fn title(ui: &mut egui::Ui, text: &str) {
    let galley = ui.painter().layout_no_wrap(text.into(), egui::FontId::proportional(30.0), cyan());
    let (rect, _) = ui.allocate_exact_size(galley.size() + Vec2::new(2.0, 1.0), egui::Sense::hover());
    for dx in [0.0, 0.5, 1.0, 1.5] {
        for dy in [0.0, 0.5] {
            ui.painter().galley(rect.min + Vec2::new(dx, dy), galley.clone(), cyan());
        }
    }
}

/// A summary figure: small caption over a big colored value, in a colored frame
pub fn chip(ui: &mut egui::Ui, caption: &str, value: &str, color: Color32) {
    egui::Frame::new()
        .fill(pal().card)
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.7)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(14, 6))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(caption).size(11.0).color(gray()));
                ui.label(RichText::new(value).size(18.0).strong().color(color));
            });
        });
}

/// A chip with two values below each other (tables above, backglasses below). With 'labels' the
/// values are named in front of them; a chip without a caption is lower, its rows line up with the others
pub fn stacked_chip(ui: &mut egui::Ui, caption: &str, labels: Option<[&str; 2]>, values: [&str; 2], color: Color32) {
    let layout = |text: &str, size: f32, color: Color32| ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(size), color);
    let top = layout("Ag", 11.0, gray()).size().y + 2.0;
    let title = (!caption.is_empty()).then(|| layout(caption, 11.0, gray()));
    let names = labels.map(|l| l.map(|t| layout(t, 13.0, gray())));
    let numbers = values.map(|v| layout(v, 18.0, color));
    let row = numbers[0].size().y.max(numbers[1].size().y);
    let names_width = names.as_ref().map_or(0.0, |n| n[0].size().x.max(n[1].size().x) + 10.0);
    let block = names_width + numbers[0].size().x.max(numbers[1].size().x);
    let width = block.max(title.as_ref().map_or(0.0, |t| t.size().x)) + 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, top + 2.0 * row + 12.0), egui::Sense::hover());
    let mut frame = rect;
    if title.is_none() {
        frame.min.y += top;
    }
    let painter = ui.painter();
    painter.rect(frame, CornerRadius::same(10), pal().card, Stroke::new(1.0, color.gamma_multiply(0.7)), egui::StrokeKind::Inside);
    if let Some(t) = title {
        painter.galley(egui::pos2(rect.center().x - t.size().x / 2.0, rect.top() + 6.0), t, gray());
    }
    let left = rect.center().x - block / 2.0;
    for (i, number) in numbers.into_iter().enumerate() {
        let y = rect.top() + 6.0 + top + i as f32 * row;
        if let Some(names) = &names {
            let name = names[i].clone();
            painter.galley(egui::pos2(left, y + (row - name.size().y) / 2.0), name, gray());
        }
        painter.galley(egui::pos2(left + block - number.size().x, y), number, color);
    }
}

/// A bar showing 'fraction' (0..1) with the text next to it
pub fn percent_bar(ui: &mut egui::Ui, fraction: f32, text: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(70.0, 10.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 5.0, pal().field);
        let mut filled = rect;
        filled.set_width(rect.width() * fraction.clamp(0.0, 1.0));
        ui.painter().rect_filled(filled, 5.0, color);
        ui.label(RichText::new(text).color(color));
    });
}

/// The color of a saving: the more the brighter
pub fn saving_color(bytes: f64) -> Color32 {
    const MB: f64 = 1024.0 * 1024.0;
    if bytes >= 50.0 * MB {
        green()
    } else if bytes >= 10.0 * MB {
        yellow()
    } else if bytes >= 0.05 * MB {
        cyan()
    } else {
        gray()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: [f32; 3]) -> f32 {
        let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    }

    fn rgb(c: Color32) -> [f32; 3] {
        [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0)
    }

    #[test]
    fn looks() {
        for look in Look::ALL {
            assert_eq!(Look::from_code(look.code()), Some(look));
        }
        assert_eq!(Look::from_code("pink"), None);
    }

    #[test]
    fn colored_looks_are_readable() {
        for look in [Look::Blue, Look::Green] {
            let p = look.palette();
            // the texts lie on the metal (the log), on a card above it and in windows
            let metal = rgb(crate::metal::tone(look, 0.7));
            let through = 1.0 - p.card.a() as f32 / 255.0;
            let mut card = rgb(p.card);
            for i in 0..3 {
                card[i] += metal[i] * through;
            }
            for (place, back) in [("metal", metal), ("card", card), ("window", rgb(p.window)), ("field", rgb(p.field))] {
                for c in [p.cyan, p.orange, p.pink, p.yellow, p.green, p.red, p.gray, p.text, p.strong] {
                    let contrast = (luminance(rgb(c)) + 0.05) / (luminance(back) + 0.05);
                    assert!(contrast >= 4.5, "{look:?}: {c:?} on {place}: {contrast:.1}");
                }
            }
        }
    }
}
