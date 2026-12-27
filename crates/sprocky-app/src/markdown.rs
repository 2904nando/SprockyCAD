//! Just enough Markdown for an assistant's replies: paragraphs, headings,
//! bullet and numbered lists, tables, code blocks, and **bold**, *italic* and
//! `code` within a line.

use crate::theme;
use eframe::egui::{self, text::LayoutJob, Color32, FontFamily, FontId, RichText, Stroke, TextFormat};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

/// Split a line into runs of one style each.
pub fn spans(line: &str) -> Vec<(String, Style)> {
    let chars: Vec<char> = line.chars().collect();
    let (mut out, mut text, mut style) = (Vec::<(String, Style)>::new(), String::new(), Style::default());
    let mut i = 0;
    // A mark only counts if its partner comes later on the line; otherwise it is ordinary text (2 * 3, snake_case).
    let closes = |from: usize, mark: &[char]| (from..chars.len().saturating_sub(mark.len() - 1)).any(|k| chars[k..k + mark.len()] == *mark && (mark.len() == 2 || chars.get(k + 1) != Some(&mark[0])));
    let flush = |text: &mut String, style: Style, out: &mut Vec<(String, Style)>| {
        if !text.is_empty() {
            out.push((std::mem::take(text), style));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let before = i.checked_sub(1).map(|k| chars[k]);
        if c == '`' && (style.code || closes(i + 1, &['`'])) {
            flush(&mut text, style, &mut out);
            style.code = !style.code;
        } else if style.code {
            text.push(c);
        } else if c == '*' && next == Some('*') && (style.bold || closes(i + 2, &['*', '*'])) {
            flush(&mut text, style, &mut out);
            style.bold = !style.bold;
            i += 1;
        } else if c == '*' && (style.italic && before.is_some_and(|b| !b.is_whitespace()) || !style.italic && next.is_some_and(|n| !n.is_whitespace() && n != '*') && closes(i + 1, &['*'])) {
            flush(&mut text, style, &mut out);
            style.italic = !style.italic;
        } else {
            text.push(c);
        }
        i += 1;
    }
    flush(&mut text, style, &mut out);
    out
}

/// Draw one line of styled text, wrapped to the space there is.
fn line(ui: &mut egui::Ui, text: &str, size: f32, all_bold: bool) {
    let runs = spans(text);
    let width = ui.available_width();
    let job = |only_bold: bool| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        for (run, style) in &runs {
            let bold = style.bold || all_bold;
            let mut format = TextFormat { font_id: FontId::new(if style.code { size - 0.5 } else { size }, if style.code { FontFamily::Monospace } else { FontFamily::Proportional }), color: theme::text(), italics: style.italic, ..Default::default() };
            if style.code && !only_bold {
                format.background = theme::hover();
            }
            if only_bold && !bold {
                format.color = Color32::TRANSPARENT;
            }
            job.append(run, 0.0, format);
        }
        job
    };
    // A label, so the text can be selected and copied.
    let shown = ui.add(egui::Label::new(job(false)).selectable(true).wrap());
    // There is no bold face: bold runs are drawn a second time a hair to the right.
    if all_bold || runs.iter().any(|r| r.1.bold) {
        let again = ui.fonts_mut(|f| f.layout_job(job(true)));
        ui.painter().galley(shown.rect.min + egui::vec2(0.55, 0.0), again, theme::text());
    }
}

/// What kind of line this is, and its text without the marker.
#[derive(PartialEq, Debug)]
pub enum Line<'a> {
    Blank,
    Heading(usize, &'a str),
    Bullet(usize, String, &'a str),
    Fence,
    Rule,
    /// A row of a table: its cells. `None` for the line of dashes under the heading row.
    Row(Option<Vec<&'a str>>),
    Text(&'a str),
}

pub fn classify(raw: &str) -> Line<'_> {
    let trimmed = raw.trim_start();
    let indent = (raw.len() - trimmed.len()) / 2;
    if trimmed.is_empty() {
        return Line::Blank;
    }
    if trimmed.starts_with("```") {
        return Line::Fence;
    }
    if trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-' || c == ' ') && trimmed.matches('-').count() >= 3 {
        return Line::Rule;
    }
    // A table row is fenced by bars: | a | b |
    if trimmed.starts_with('|') && trimmed.trim_end().len() > 1 && trimmed.trim_end().ends_with('|') {
        let inside = trimmed.trim_end();
        let cells: Vec<&str> = inside[1..inside.len() - 1].split('|').map(str::trim).collect();
        let dashes = cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')) && c.contains('-'));
        return Line::Row(if dashes { None } else { Some(cells) });
    }
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
        return Line::Heading(hashes, trimmed[hashes..].trim());
    }
    for mark in ["- ", "* ", "• "] {
        if let Some(rest) = trimmed.strip_prefix(mark) {
            return Line::Bullet(indent, "•".into(), rest);
        }
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if (1..=3).contains(&digits) && (trimmed[digits..].starts_with(". ") || trimmed[digits..].starts_with(") ")) {
        return Line::Bullet(indent, format!("{}.", &trimmed[..digits]), trimmed[digits + 2..].trim_start());
    }
    Line::Text(raw.trim())
}

pub fn show(ui: &mut egui::Ui, text: &str) {
    // The text face has no arrows; the icon face does.
    let text = &text.replace(['→', '⇒', '➜'], egui_phosphor::regular::ARROW_RIGHT).replace('←', egui_phosphor::regular::ARROW_LEFT).replace('↔', egui_phosphor::regular::ARROWS_LEFT_RIGHT);
    let mut code: Option<Vec<&str>> = None;
    let mut paragraph: Vec<&str> = vec![];
    let end_paragraph = |ui: &mut egui::Ui, paragraph: &mut Vec<&str>| {
        if !paragraph.is_empty() {
            line(ui, &paragraph.join(" "), 13.0, false);
            ui.add_space(5.0);
            paragraph.clear();
        }
    };
    let code_block = |ui: &mut egui::Ui, lines: &[&str]| {
        egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(theme::RADIUS).inner_margin(8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(lines.join("\n")).monospace().size(12.0));
        });
        ui.add_space(5.0);
    };
    // The rows of a table being gathered, and whether its first row is a heading.
    let mut table: (Vec<Vec<&str>>, bool) = (vec![], false);
    let end_table = |ui: &mut egui::Ui, table: &mut (Vec<Vec<&str>>, bool)| {
        let (rows, headed) = std::mem::take(table);
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        egui::Frame::new().stroke(Stroke::new(1.0, theme::border())).corner_radius(theme::RADIUS).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            let whole = ui.available_width();
            // Columns share the width by how much they hold, within limits, so a column of numbers stays narrow.
            let weight: Vec<f32> = (0..columns).map(|c| rows.iter().filter_map(|r| r.get(c)).map(|cell| cell.chars().count()).max().unwrap_or(1).clamp(4, 40) as f32).collect();
            let total: f32 = weight.iter().sum();
            for (r, row) in rows.iter().enumerate() {
                let heading = headed && r == 0;
                let top = ui.cursor().top();
                // The heading's band goes under its words, and is only known once they are laid out.
                let under = ui.painter().add(egui::Shape::Noop);
                let done = ui.horizontal_top(|ui| {
                    for (c, share) in weight.iter().enumerate() {
                        let width = whole * share / total;
                        ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(width);
                            egui::Frame::new().inner_margin(egui::Margin::symmetric(7, 4)).show(ui, |ui| line(ui, row.get(c).copied().unwrap_or(""), 12.5, heading));
                        });
                    }
                });
                let band = egui::Rect::from_min_max(egui::pos2(done.response.rect.left(), top), egui::pos2(done.response.rect.left() + whole, done.response.rect.bottom()));
                if heading {
                    ui.painter().set(under, egui::Shape::rect_filled(band, 0.0, theme::hover().gamma_multiply(0.6)));
                }
                if r + 1 < rows.len() {
                    ui.painter().hline(band.x_range(), band.bottom(), Stroke::new(1.0, theme::border()));
                }
            }
        });
        ui.add_space(6.0);
    };
    for raw in text.lines() {
        if let Some(lines) = &mut code {
            if classify(raw) == Line::Fence {
                code_block(ui, lines);
                code = None;
            } else {
                lines.push(raw);
            }
            continue;
        }
        match classify(raw) {
            Line::Row(cells) => {
                end_paragraph(ui, &mut paragraph);
                match cells {
                    Some(cells) => table.0.push(cells),
                    // The line of dashes says the row above it is the heading.
                    None => table.1 = table.0.len() == 1,
                }
            }
            Line::Text(t) => {
                end_table(ui, &mut table);
                paragraph.push(t)
            }
            other => {
                end_table(ui, &mut table);
                end_paragraph(ui, &mut paragraph);
                match other {
                    Line::Fence => code = Some(vec![]),
                    Line::Heading(level, t) => {
                        ui.add_space(3.0);
                        line(ui, t, if level <= 2 { 14.5 } else { 13.5 }, true);
                        ui.add_space(4.0);
                    }
                    Line::Bullet(indent, mark, t) => {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add_space(2.0 + indent.min(4) as f32 * 14.0);
                            ui.label(RichText::new(mark).color(theme::muted()));
                            ui.vertical(|ui| line(ui, t, 13.0, false));
                        });
                        ui.add_space(2.0);
                    }
                    Line::Rule => {
                        ui.separator();
                    }
                    _ => {}
                }
            }
        }
    }
    end_paragraph(ui, &mut paragraph);
    end_table(ui, &mut table);
    // A reply still streaming may have an open code block: show what there is.
    if let Some(lines) = code {
        code_block(ui, &lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(bold: bool, italic: bool, code: bool) -> Style {
        Style { bold, italic, code }
    }

    #[test]
    fn marks_become_styles_and_stray_ones_stay_text() {
        assert_eq!(spans("I chose a **6 mm thickness** instead."), vec![("I chose a ".into(), s(false, false, false)), ("6 mm thickness".into(), s(true, false, false)), (" instead.".into(), s(false, false, false))]);
        assert_eq!(spans("an *edge* and `get_part` and ***both***").iter().map(|r| (r.0.as_str(), r.1)).collect::<Vec<_>>(), vec![("an ", s(false, false, false)), ("edge", s(false, true, false)), (" and ", s(false, false, false)), ("get_part", s(false, false, true)), (" and ", s(false, false, false)), ("both", s(true, true, false))]);
        // Arithmetic, a lone mark, and marks inside code are left alone.
        assert_eq!(spans("60 * 40 * 8 mm"), vec![("60 * 40 * 8 mm".into(), s(false, false, false))]);
        assert_eq!(spans("a ** b"), vec![("a ** b".into(), s(false, false, false))]);
        assert_eq!(spans("`a**b**`"), vec![("a**b**".into(), s(false, false, true))]);
        // Half a reply, mid-stream: the unclosed mark shows as typed until its partner arrives.
        assert_eq!(spans("the **wall"), vec![("the **wall".into(), s(false, false, false))]);
    }

    #[test]
    fn lines_are_told_apart() {
        assert_eq!(classify("## Plan"), Line::Heading(2, "Plan"));
        assert_eq!(classify("- Base plate"), Line::Bullet(0, "•".into(), "Base plate"));
        assert_eq!(classify("  * nested"), Line::Bullet(1, "•".into(), "nested"));
        assert_eq!(classify("2. Holes"), Line::Bullet(0, "2.".into(), "Holes"));
        assert_eq!(classify("```json"), Line::Fence);
        assert_eq!(classify("---"), Line::Rule);
        assert_eq!(classify(""), Line::Blank);
        assert_eq!(classify("#hashtag and 60 mm."), Line::Text("#hashtag and 60 mm."));
        assert_eq!(classify("**Bold start** of a line"), Line::Text("**Bold start** of a line"));
        // Tables: rows between bars, and the line of dashes under the heading.
        assert_eq!(classify("| Part | Teeth |"), Line::Row(Some(vec!["Part", "Teeth"])));
        assert_eq!(classify("|---|:--:|"), Line::Row(None));
        assert_eq!(classify("| a || c |"), Line::Row(Some(vec!["a", "", "c"])));
        assert_eq!(classify("|x| is the absolute value"), Line::Text("|x| is the absolute value"));
    }
}
