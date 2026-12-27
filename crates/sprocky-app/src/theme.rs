//! The visual system: one palette per theme, one spacing scale, one type scale.
//! Everything in the interface takes its colours and sizes from here.
//!
//! The light theme is the default: quiet grey chrome, hairline borders and a
//! pale drawing area, so the model and the sketch are the darkest things on
//! screen. A dark theme is one menu click away.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use std::sync::atomic::{AtomicBool, Ordering};

struct Palette {
    viewport: Color32,
    panel: Color32,
    raised: Color32,
    hover: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    faint: Color32,
    accent: Color32,
    select: Color32,
    good: Color32,
    bad: Color32,
    /// Sketch geometry that is fully pinned down.
    defined: Color32,
    body: [f32; 3],
    edge: [f32; 4],
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const LIGHT: Palette = Palette {
    viewport: rgb(0xe9ecf0),
    panel: rgb(0xf7f8fa),
    raised: rgb(0xffffff),
    hover: rgb(0xe6eaf0),
    border: rgb(0xd3d8df),
    text: rgb(0x1d2127),
    muted: rgb(0x5b6370),
    faint: rgb(0x8d95a2),
    accent: rgb(0x1668dc),
    select: rgb(0xe8760a),
    good: rgb(0x14904d),
    bad: rgb(0xcf3636),
    defined: rgb(0x0e1013),
    body: [0.77, 0.79, 0.83],
    edge: [0.12, 0.13, 0.16, 1.0],
};

const DARK: Palette = Palette {
    viewport: rgb(0x15171b),
    panel: rgb(0x1d2025),
    raised: rgb(0x272b31),
    hover: rgb(0x32373f),
    border: rgb(0x343941),
    text: rgb(0xe6e8eb),
    muted: rgb(0x939ba7),
    faint: rgb(0x5c636e),
    accent: rgb(0x4c8dff),
    select: rgb(0xffb454),
    good: rgb(0x3ecf8e),
    bad: rgb(0xf26d6d),
    defined: rgb(0xe6e8eb),
    body: [0.69, 0.72, 0.77],
    edge: [0.07, 0.08, 0.10, 1.0],
};

static IS_DARK: AtomicBool = AtomicBool::new(false);

fn p() -> &'static Palette {
    if is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}
pub fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

macro_rules! colors {
    ($($name:ident),*) => { $(pub fn $name() -> Color32 { p().$name })* };
}
colors!(viewport, panel, raised, hover, border, text, muted, faint, accent, select, good, bad, defined);

pub fn body() -> [f32; 3] {
    p().body
}
pub fn edge() -> [f32; 4] {
    p().edge
}
/// Text on top of an accent-coloured fill.
pub fn on_accent() -> Color32 {
    Color32::WHITE
}
/// The soft fill behind a selected row or an active tool.
pub fn accent_wash() -> Color32 {
    if is_dark() {
        accent().gamma_multiply(0.30)
    } else {
        rgb(0xd5e5fb)
    }
}
/// A faint line across the drawing area (the sketch grid).
pub fn grid(major: bool) -> Color32 {
    match (is_dark(), major) {
        (true, false) => Color32::from_white_alpha(9),
        (true, true) => Color32::from_white_alpha(20),
        (false, false) => Color32::from_black_alpha(10),
        (false, true) => Color32::from_black_alpha(24),
    }
}
/// A translucent backing for controls that float over the drawing area.
pub fn veil(strong: bool) -> Color32 {
    match (is_dark(), strong) {
        (true, false) => Color32::from_black_alpha(40),
        (true, true) => Color32::from_black_alpha(80),
        (false, false) => Color32::from_white_alpha(150),
        (false, true) => Color32::from_white_alpha(230),
    }
}

pub const AXIS_X: Color32 = rgb(0xdc4b4b);
pub const AXIS_Y: Color32 = rgb(0x4aa84a);
pub const AXIS_Z: Color32 = rgb(0x3b7de8);

pub const TOP_BAR: f32 = 82.0;
pub const STATUS_BAR: f32 = 24.0;
pub const SIDE_PANEL: f32 = 248.0;
pub const INSPECTOR: f32 = 292.0;
/// Smallest clickable height, so targets are easy to hit.
pub const HIT: f32 = 28.0;
/// Rows in the tree and in lists.
pub const ROW: f32 = 26.0;
pub const RADIUS: u8 = 4;

/// Where the app keeps what is its own: settings, and copies of work saved when something went wrong.
pub fn config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("SPROCKY_CONFIG_DIR").map(std::path::PathBuf::from).or_else(|| {
        if cfg!(windows) {
            std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("sprocky"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))).map(|d| d.join("sprocky"))
        }
    })
}

fn settings_file() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("SPROCKY_CONFIG_DIR").map(std::path::PathBuf::from).or_else(|| {
        if cfg!(windows) {
            std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("sprocky"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))).map(|d| d.join("sprocky"))
        }
    })?;
    Some(dir.join("theme"))
}

/// Read the saved choice and style the interface.
pub fn init(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    let saved = std::env::var("SPROCKY_THEME").ok().or_else(|| settings_file().and_then(|f| std::fs::read_to_string(f).ok()));
    IS_DARK.store(saved.is_some_and(|s| s.trim() == "dark"), Ordering::Relaxed);
    apply(ctx);
}

/// Switch theme and remember it for next time.
pub fn set_dark(ctx: &egui::Context, dark: bool) {
    IS_DARK.store(dark, Ordering::Relaxed);
    apply(ctx);
    if let Some(file) = settings_file() {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, if dark { "dark" } else { "light" });
    }
}

fn apply(ctx: &egui::Context) {
    let dark = is_dark();
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(6.0, 5.0);
        style.spacing.button_padding = egui::vec2(9.0, 4.0);
        style.spacing.interact_size = egui::vec2(36.0, HIT);
        style.spacing.menu_margin = egui::Margin::same(5);
        style.interaction.tooltip_delay = 0.4;

        let v = &mut style.visuals;
        v.dark_mode = dark;
        v.panel_fill = panel();
        v.window_fill = raised();
        v.window_stroke = Stroke::new(1.0, border());
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(6);
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 40 }) };
        v.window_shadow = v.popup_shadow;
        v.extreme_bg_color = if dark { rgb(0x14161a) } else { rgb(0xffffff) };
        v.faint_bg_color = hover();
        v.override_text_color = Some(text());
        v.selection.bg_fill = accent_wash();
        v.selection.stroke = Stroke::new(1.0, if dark { Color32::WHITE } else { rgb(0x0c4fae) });
        v.hyperlink_color = accent();
        let r = CornerRadius::same(RADIUS);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = panel();
        w.noninteractive.bg_stroke = Stroke::new(1.0, border());
        w.noninteractive.fg_stroke = Stroke::new(1.0, muted());
        w.noninteractive.corner_radius = r;
        w.inactive.bg_fill = raised();
        w.inactive.weak_bg_fill = raised();
        w.inactive.bg_stroke = Stroke::new(1.0, border());
        w.inactive.fg_stroke = Stroke::new(1.0, text());
        w.inactive.corner_radius = r;
        w.hovered.bg_fill = hover();
        w.hovered.weak_bg_fill = hover();
        w.hovered.bg_stroke = Stroke::new(1.0, if dark { border() } else { rgb(0xb9c0ca) });
        w.hovered.fg_stroke = Stroke::new(1.0, text());
        w.hovered.corner_radius = r;
        w.hovered.expansion = 0.0;
        w.active.bg_fill = accent_wash();
        w.active.weak_bg_fill = accent_wash();
        w.active.bg_stroke = Stroke::new(1.0, accent());
        w.active.fg_stroke = Stroke::new(1.0, text());
        w.active.corner_radius = r;
        w.active.expansion = 0.0;
        w.open.bg_fill = hover();
        w.open.weak_bg_fill = hover();
        w.open.bg_stroke = Stroke::new(1.0, border());
        w.open.corner_radius = r;
    });
}
