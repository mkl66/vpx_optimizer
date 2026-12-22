//! A scrollable table whose header line stays at the top.

use eframe::egui::{self, Align2, Color32, Rect, Sense, TextStyle, Vec2, pos2, vec2};

const GAP: f32 = 16.0;
const BAR: f32 = 70.0;
const BAR_GAP: f32 = 8.0;

pub struct Cell {
    text: String,
    color: Color32,
    right: bool,
    /// Fill (0..1) of a bar in front of the text
    bar: Option<f32>,
}

impl Cell {
    pub fn left(text: impl Into<String>, color: Color32) -> Self {
        Self { text: text.into(), color, right: false, bar: None }
    }

    pub fn right(text: impl Into<String>, color: Color32) -> Self {
        Self { right: true, ..Self::left(text, color) }
    }

    pub fn bar(fraction: f32, text: impl Into<String>, color: Color32) -> Self {
        Self { bar: Some(fraction), ..Self::left(text, color) }
    }
}

/// 'headers' are (title, hint); every row has one cell per header
pub fn show(ui: &mut egui::Ui, id: &str, headers: &[(&str, &str)], header_color: Color32, rows: &[Vec<Cell>]) {
    let id = ui.make_persistent_id(id);
    let font = TextStyle::Body.resolve(ui.style());
    let painter = ui.painter().clone();
    let layout = |text: &str, color: Color32| painter.layout_no_wrap(text.to_string(), font.clone(), color);
    let height = layout("Ag", header_color).size().y + 5.0;

    let mut widths: Vec<f32> = headers.iter().map(|h| layout(h.0, header_color).size().x).collect();
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            let bar = if cell.bar.is_some() { BAR + BAR_GAP } else { 0.0 };
            *width = width.max(layout(&cell.text, cell.color).size().x + bar);
        }
    }
    let starts: Vec<f32> = widths
        .iter()
        .scan(0.0, |x, w| {
            let start = *x;
            *x += w + GAP;
            Some(start)
        })
        .collect();
    let total = widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32;

    // The header follows the horizontal scrolling of the rows below (known from the last frame)
    let offset = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let head_painter = ui.painter_at(head);
    for (i, (title, hint)) in headers.iter().enumerate() {
        let at = pos2(head.left() + starts[i] - offset, head.top());
        head_painter.text(at, Align2::LEFT_TOP, title, font.clone(), header_color);
        let area = Rect::from_min_size(at, vec2(widths[i], height)).intersect(head);
        if !hint.is_empty() && area.is_positive() {
            ui.interact(area, id.with(i), Sense::hover()).on_hover_text(*hint);
        }
    }

    let output = egui::ScrollArea::both().id_salt(id).auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
        ui.set_min_size(vec2(total, height * rows.len() as f32));
        let origin = ui.max_rect().min;
        let first = (viewport.min.y / height).floor().max(0.0) as usize;
        let last = ((viewport.max.y / height).ceil().max(0.0) as usize).min(rows.len());
        let painter = ui.painter();
        for (n, row) in rows.iter().enumerate().take(last).skip(first) {
            let top = origin.y + n as f32 * height;
            if n % 2 == 0 {
                let stripe = Rect::from_min_size(pos2(origin.x, top), vec2(total, height));
                painter.rect_filled(stripe, 2.0, ui.visuals().faint_bg_color);
            }
            for (i, cell) in row.iter().enumerate().take(widths.len()) {
                let mut x = origin.x + starts[i];
                if let Some(fraction) = cell.bar {
                    let track = Rect::from_min_size(pos2(x, top + (height - 10.0) / 2.0), Vec2::new(BAR, 10.0));
                    painter.rect_filled(track, 5.0, ui.visuals().extreme_bg_color);
                    let mut filled = track;
                    filled.set_width(BAR * fraction.clamp(0.0, 1.0));
                    painter.rect_filled(filled, 5.0, cell.color);
                    x += BAR + BAR_GAP;
                }
                let text = layout(&cell.text, cell.color);
                if cell.right {
                    x = origin.x + starts[i] + widths[i] - text.size().x;
                }
                painter.galley(pos2(x, top + (height - text.size().y) / 2.0), text, cell.color);
            }
        }
    });
    if output.state.clamped_offset().x != offset {
        ui.data_mut(|d| d.insert_temp(id, output.state.clamped_offset().x));
        ui.ctx().request_repaint();
    }
}
