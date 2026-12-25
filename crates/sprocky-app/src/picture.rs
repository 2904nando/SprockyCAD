//! A picture attached for the assistant to model from, and its scale: two
//! points on it and the real distance between them, so sizes read off the
//! picture are in millimetres.

use eframe::egui;

/// The longest side a picture is sent at. Larger ones are shrunk: models see no
/// more detail beyond this, and coordinates are given in the picture as sent.
pub const LONGEST: u32 = 1600;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale {
    /// The two marked points, in pixels of the picture as sent.
    pub a: [f32; 2],
    pub b: [f32; 2],
    /// How far apart they really are.
    pub mm: f64,
}

impl Scale {
    pub fn pixels(&self) -> f32 {
        ((self.b[0] - self.a[0]).powi(2) + (self.b[1] - self.a[1]).powi(2)).sqrt()
    }
    pub fn mm_per_pixel(&self) -> f64 {
        self.mm / (self.pixels() as f64).max(1e-9)
    }
}

#[derive(Clone)]
pub struct Picture {
    pub name: String,
    pub mime: String,
    /// The picture as sent, base64 encoded.
    pub data: String,
    pub size: [u32; 2],
    pub scale: Option<Scale>,
    /// For showing it: the pixels, and once shown, the texture.
    rgba: std::sync::Arc<Vec<u8>>,
    texture: Option<egui::TextureHandle>,
}

impl Picture {
    /// Read a picture file's bytes: shrink it if it is large and keep it ready to send and to show.
    pub fn load(name: &str, bytes: &[u8]) -> Result<Self, String> {
        use base64::Engine as _;
        let decoded = image::load_from_memory(bytes).map_err(|e| format!("{name} could not be read as a picture ({e})"))?;
        let shrunk = if decoded.width().max(decoded.height()) > LONGEST { decoded.resize(LONGEST, LONGEST, image::imageops::FilterType::Triangle) } else { decoded };
        let rgba = shrunk.to_rgba8();
        let size = [rgba.width(), rgba.height()];
        // Drawings with flat colour stay sharp as PNG; photos are far smaller as JPEG.
        let opaque = rgba.pixels().all(|p| p.0[3] == 255);
        let mut encoded = std::io::Cursor::new(Vec::new());
        let mime = if opaque && size[0] * size[1] > 400_000 {
            image::DynamicImage::ImageRgb8(shrunk.to_rgb8()).write_to(&mut encoded, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
            "image/jpeg"
        } else {
            shrunk.write_to(&mut encoded, image::ImageFormat::Png).map_err(|e| e.to_string())?;
            "image/png"
        };
        Ok(Self { name: name.to_string(), mime: mime.into(), data: base64::engine::general_purpose::STANDARD.encode(encoded.into_inner()), size, scale: None, rgba: std::sync::Arc::new(rgba.into_raw()), texture: None })
    }

    pub fn texture(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        let (size, rgba) = (self.size, self.rgba.clone());
        self.texture.get_or_insert_with(|| ctx.load_texture(format!("attached {}", self.name), egui::ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], &rgba), egui::TextureOptions::LINEAR)).clone()
    }

    /// What the assistant is told about this picture, as the `number`th one attached.
    pub fn note(&self, number: usize) -> String {
        let [w, h] = self.size;
        match &self.scale {
            Some(s) => format!(
                "(Picture {number}, \"{}\", is {w} × {h} px. The person set its scale: the points ({:.0}, {:.0}) and ({:.0}, {:.0}) px, {:.0} px apart, are {} mm apart in reality, so 1 px = {:.4} mm. Pixel positions count from the top left. Use this to turn distances you read off the picture into millimetres, and say which dimensions you took from it.)",
                self.name,
                s.a[0],
                s.a[1],
                s.b[0],
                s.b[1],
                s.pixels(),
                crate::sketch_ui::format_value(s.mm),
                s.mm_per_pixel()
            ),
            None => format!("(Picture {number}, \"{}\", is {w} × {h} px, with no scale set. Use the dimensions written on it if there are any; otherwise ask the person for one real size, or to set the picture's scale, before relying on sizes read from it.)", self.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 90]))).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn pictures_are_shrunk_to_send_and_scaled_to_measure() {
        // A small drawing goes as it is.
        let small = Picture::load("plan.png", &png(400, 300)).unwrap();
        assert_eq!((small.size, small.mime.as_str()), ([400, 300], "image/png"));
        assert!(small.note(1).contains("no scale set") && small.note(1).contains("400 × 300"));

        // A big photo is shrunk to 1600 on its long side and sent as JPEG.
        let mut photo = Picture::load("bracket.jpg", &png(4000, 3000)).unwrap();
        assert_eq!((photo.size, photo.mime.as_str()), ([1600, 1200], "image/jpeg"));
        assert!(photo.data.len() < 1_500_000);

        // Two points 500 px apart marked as 120 mm: 0.24 mm to the pixel.
        photo.scale = Some(Scale { a: [100.0, 200.0], b: [400.0, 600.0], mm: 120.0 });
        let scale = photo.scale.unwrap();
        assert!((scale.pixels() - 500.0).abs() < 1e-3 && (scale.mm_per_pixel() - 0.24).abs() < 1e-6);
        let note = photo.note(2);
        assert!(note.contains("Picture 2") && note.contains("(100, 200) and (400, 600)") && note.contains("120 mm apart") && note.contains("1 px = 0.2400 mm"), "{note}");

        assert!(Picture::load("notes.txt", b"not a picture").is_err());
    }
}
