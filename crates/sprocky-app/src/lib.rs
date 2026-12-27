//! The SprockyCAD desktop application. `run` opens the window and returns when it closes.

mod app;
mod assembly_ui;
mod drawing_ui;
mod chat;
mod ghost;
mod markdown;
mod outline;
mod project;
pub mod report;
mod picture;
mod faces;
mod sketch_ui;
mod theme;
mod viewport;

use eframe::egui;

/// Save a frame as a PNG (used by screenshot mode).
pub fn write_png(path: &std::path::Path, image: &egui::ColorImage) {
    let file = std::fs::File::create(path).expect("create screenshot file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.width() as u32, image.height() as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("write png header");
    writer.write_image_data(image.as_raw()).expect("write png data");
}

pub fn run() -> Result<(), String> {
    // An error nobody expected is caught, shown and can be reported; it does not close the program.
    sprocky_core::crash::install();
    let options = eframe::NativeOptions {
        viewport: {
            let window = egui::ViewportBuilder::default().with_title("SprockyCAD").with_app_id("sprockycad").with_inner_size([1440.0, 900.0]).with_min_inner_size([960.0, 600.0]);
            match eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/icon-256.png")) {
                Ok(icon) => window.with_icon(std::sync::Arc::new(icon)),
                Err(_) => window,
            }
        },
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("SprockyCAD", options, Box::new(|cc| Ok(Box::new(app::App::new(cc))))).map_err(|e| format!("the window could not be opened: {e}"))
}

/// Write a saved drawing out as PDF, DXF, SVG or PNG (by the ending of `out`), without opening the window.
/// Its views are made afresh from the parts beside it. Returns what is wrong with the sheet, if anything.
pub fn export_drawing(drawing: &std::path::Path, out: &std::path::Path) -> Result<Vec<String>, String> {
    let mut doc = drawing_ui::DrawingDoc::open(drawing).map_err(|e| format!("{}: {e}", drawing.display()))?;
    doc.write(out)?;
    Ok(doc.page().problems.clone())
}
