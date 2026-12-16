//! Tables that wrap their text to fit the window, on unless Alt+Z turns it off. The patched
//! egui_commonmark in `vendor/` sizes the columns and wraps the cells (see `PATCHED.md`
//! there); RustMD decides how narrow a column may get.

use eframe::egui;

/// The narrowest a column gets when tables wrap: room for four or so medium-sized words, so a
/// squeezed column doesn't become a tower of one-word lines. Measured in the body font, so it
/// follows the text size.
pub fn min_column_width(ui: &egui::Ui) -> f32 {
    egui::WidgetText::from("room for four medium words")
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body)
        .size()
        .x
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_commonmark::{CommonMarkCache, CommonMarkViewer, fit_table_columns};

    fn assert_fills(widths: &[f32], available: f32) {
        let total: f32 = widths.iter().sum();
        assert!((total - available).abs() < 0.01, "{widths:?} add up to {total}, not {available}");
    }

    #[test]
    fn a_table_that_fits_keeps_its_widths() {
        assert_eq!(fit_table_columns(&[30.0, 100.0, 200.0], 150.0, 400.0), [30.0, 100.0, 200.0]);
    }

    #[test]
    fn long_columns_share_the_room_by_how_long_they_are() {
        // Like the quiz: a number, a source and two long columns of text.
        let widths = fit_table_columns(&[30.0, 200.0, 1200.0, 2400.0], 220.0, 1000.0);
        // The short columns keep their widths; the answers get twice the questions' share.
        assert_eq!(&widths[..2], [30.0, 200.0]);
        assert!((widths[3] / widths[2] - 2.0).abs() < 0.01, "{widths:?}");
        assert_fills(&widths, 1000.0);
    }

    #[test]
    fn no_column_is_squeezed_below_the_minimum() {
        // The middle column's share would be 51; it gets the minimum and the rest goes on.
        let widths = fit_table_columns(&[100.0, 300.0, 5000.0], 250.0, 1000.0);
        assert_eq!(widths, [100.0, 250.0, 650.0]);
    }

    #[test]
    fn every_column_stays_between_its_minimum_and_its_natural_width() {
        let natural = [40.0, 180.0, 260.0, 900.0, 3000.0];
        let min = 200.0;
        let floor_total: f32 = natural.iter().map(|n: &f32| n.min(min)).sum();
        let natural_total: f32 = natural.iter().sum();
        for available in (300..5000).step_by(37).map(|a| a as f32) {
            let widths = fit_table_columns(&natural, min, available);
            for (w, n) in widths.iter().zip(natural) {
                assert!(*w >= n.min(min) - 0.01 && *w <= n + 0.01, "{available}: {widths:?}");
            }
            if available > floor_total && available < natural_total {
                assert_fills(&widths, available);
            }
        }
    }

    #[test]
    fn a_table_too_wide_even_when_squeezed_scrolls_instead() {
        // Four columns of at least 220 can't fit in 600: each gets its minimum (or less if it
        // needs less), and the table is wider than the room.
        assert_eq!(fit_table_columns(&[30.0, 900.0, 1200.0, 2400.0], 220.0, 600.0), [30.0, 220.0, 220.0, 220.0]);
    }

    const TABLE: &str = "\
| # | Question | Answer | Source |
|---|---|---|---|
| Q1 | Which document says that every research project must have a data management plan before it starts? | The university's **research data management policy**, which every project has to follow, while the national guidance only recommends that projects plan how they will look after their data | Section 3, lines 25 to 28 |
| Q2 | What should a plan say about sensitive data? | Find it early and describe the safeguards the project will use to keep it secure, who can see it and how long it is kept for | Section 4, line 225 |
";

    /// Draws `markdown` in a column `width` points wide and returns how far right any of its
    /// text reaches, from the column's left edge.
    fn text_reach(markdown: &str, width: f32, wrap: bool) -> f32 {
        let ctx = egui::Context::default();
        let mut cache = CommonMarkCache::default();
        let mut reach = 0.0_f32;
        // A few frames, so egui's grid knows its row heights and draws everything.
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width + 200.0, 3000.0))),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            let mut left = 0.0;
            let mut output = ctx.run_ui(input, |ui| {
                ui.allocate_ui(egui::vec2(width, 3000.0), |ui| {
                    ui.set_width(width);
                    left = ui.min_rect().left();
                    let min = wrap.then(|| min_column_width(ui));
                    CommonMarkViewer::new().wrap_tables(min).show(ui, &mut cache, markdown);
                });
            });
            output.textures_delta.clear();
            let mut shapes: Vec<egui::Shape> = output.shapes.into_iter().map(|s| s.shape).collect();
            reach = 0.0;
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(more) => shapes.extend(more),
                    egui::Shape::Text(text) => reach = reach.max(text.visual_bounding_rect().right() - left),
                    _ => {}
                }
            }
        }
        reach
    }

    #[test]
    fn wrapped_tables_stay_inside_the_column() {
        let reach = text_reach(TABLE, 700.0, true);
        assert!(reach > 600.0 && reach <= 700.0, "text reaches {reach}");
    }

    #[test]
    fn unwrapped_tables_keep_cells_on_one_line() {
        // The long answer alone is far wider than the column.
        assert!(text_reach(TABLE, 700.0, false) > 1000.0);
    }

    #[test]
    fn a_narrow_column_scrolls_rather_than_squeezing() {
        // 300 points can't hold the three wide columns at their minimum width.
        assert!(text_reach(TABLE, 300.0, true) > 300.0);
    }
}
