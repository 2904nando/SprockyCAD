//! The visual system: one palette, one spacing scale, one type scale.
//! Everything in the interface takes its colours and sizes from here.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const VIEWPORT: Color32 = Color32::from_rgb(0x15, 0x17, 0x1b);
pub const PANEL: Color32 = Color32::from_rgb(0x1d, 0x20, 0x25);
pub const RAISED: Color32 = Color32::from_rgb(0x27, 0x2b, 0x31);
pub const HOVER: Color32 = Color32::from_rgb(0x32, 0x37, 0x3f);
pub const BORDER: Color32 = Color32::from_rgb(0x34, 0x39, 0x41);
pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xeb);
pub const MUTED: Color32 = Color32::from_rgb(0x93, 0x9b, 0xa7);
pub const FAINT: Color32 = Color32::from_rgb(0x5c, 0x63, 0x6e);
/// Primary actions and geometry that can still move.
pub const ACCENT: Color32 = Color32::from_rgb(0x4c, 0x8d, 0xff);
/// Selection, everywhere.
pub const SELECT: Color32 = Color32::from_rgb(0xff, 0xb4, 0x54);
pub const GOOD: Color32 = Color32::from_rgb(0x3e, 0xcf, 0x8e);
pub const BAD: Color32 = Color32::from_rgb(0xf2, 0x6d, 0x6d);
pub const AXIS_X: Color32 = Color32::from_rgb(0xe8, 0x5d, 0x5d);
pub const AXIS_Y: Color32 = Color32::from_rgb(0x6c, 0xc2, 0x5a);
pub const AXIS_Z: Color32 = Color32::from_rgb(0x4c, 0x8d, 0xff);

pub const BODY: [f32; 3] = [0.69, 0.72, 0.77];
pub const EDGE: [f32; 4] = [0.07, 0.08, 0.10, 1.0];

pub const TOP_BAR: f32 = 48.0;
pub const STATUS_BAR: f32 = 26.0;
pub const SIDE_PANEL: f32 = 256.0;
pub const INSPECTOR: f32 = 288.0;
/// Smallest clickable height, so targets are easy to hit.
pub const HIT: f32 = 30.0;
pub const RADIUS: u8 = 6;

pub fn apply(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(16.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.interact_size = egui::vec2(40.0, HIT);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.interaction.tooltip_delay = 0.4;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.panel_fill = PANEL;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = Color32::from_rgb(0x14, 0x16, 0x1a);
        v.faint_bg_color = RAISED;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        let r = CornerRadius::same(RADIUS);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = PANEL;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
        w.noninteractive.corner_radius = r;
        w.inactive.bg_fill = RAISED;
        w.inactive.weak_bg_fill = RAISED;
        w.inactive.bg_stroke = Stroke::NONE;
        w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        w.inactive.corner_radius = r;
        w.hovered.bg_fill = HOVER;
        w.hovered.weak_bg_fill = HOVER;
        w.hovered.bg_stroke = Stroke::new(1.0, BORDER);
        w.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        w.hovered.corner_radius = r;
        w.hovered.expansion = 0.0;
        w.active.bg_fill = ACCENT.gamma_multiply(0.6);
        w.active.weak_bg_fill = ACCENT.gamma_multiply(0.6);
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
        w.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        w.active.corner_radius = r;
        w.active.expansion = 0.0;
        w.open.bg_fill = HOVER;
        w.open.weak_bg_fill = HOVER;
        w.open.corner_radius = r;
    });
}
