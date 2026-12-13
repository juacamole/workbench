use std::{process::Command, sync::OnceLock};

use image::{
    Rgb, RgbImage,
    imageops::{self, FilterType},
};
use plotters::{prelude::*, style::FontStyle};

use crate::theme::{Theme, rgb};

const SS: u32 = 2;

fn font_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let Ok(out) = Command::new("fc-match").args(["-f", "%{file}", "monospace"]).output() else { return false };
        let path = String::from_utf8_lossy(&out.stdout).to_string();
        let Ok(bytes) = std::fs::read(path.trim()) else { return false };
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        plotters::style::register_font("mono", FontStyle::Normal, bytes).is_ok()
    })
}

fn color(c: ratatui::style::Color) -> RGBColor {
    let (r, g, b) = rgb(c);
    RGBColor(r, g, b)
}

fn px(c: ratatui::style::Color) -> Rgb<u8> {
    let (r, g, b) = rgb(c);
    Rgb([r, g, b])
}

fn fill(img: &mut RgbImage, x0: i64, y0: i64, x1: i64, y1: i64, c: Rgb<u8>) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    for y in y0.max(0)..y1.min(h) {
        for x in x0.max(0)..x1.min(w) {
            img.put_pixel(x as u32, y as u32, c);
        }
    }
}

pub fn bars(t: &Theme, width: u32, row_h: u32, rows: &[(f64, f64)], scale: f64) -> RgbImage {
    let h = row_h * rows.len().max(1) as u32;
    let mut img = RgbImage::from_pixel(width, h, px(t.base));
    let mid = width as i64 / 2;
    let unit = (width as f64 / 2.0 - 2.0) / scale.max(1e-9);
    let pad = (row_h as f64 * 0.22) as i64;
    for (i, (delta, noise)) in rows.iter().enumerate() {
        let y0 = (i as u32 * row_h) as i64;
        let y1 = y0 + row_h as i64;
        let n = (noise * unit) as i64;
        fill(&mut img, mid - n, y0 + pad / 2, mid + n + 1, y1 - pad / 2, px(t.raised));
        let d = (delta * unit) as i64;
        let c = if delta.abs() <= *noise { px(t.muted) } else if *delta > 0.0 { px(t.green) } else { px(t.red) };
        let (x0, x1) = if d >= 0 { (mid, mid + d.max(1)) } else { (mid + d, mid) };
        fill(&mut img, x0, y0 + pad, x1, y1 - pad, c);
    }
    fill(&mut img, mid, 0, mid + 1, h as i64, px(t.muted));
    img
}

pub fn stack(t: &Theme, width: u32, row_h: u32, rows: &[Vec<(f64, ratatui::style::Color)>], scale: f64) -> RgbImage {
    let h = row_h * rows.len().max(1) as u32;
    let mut img = RgbImage::from_pixel(width, h, px(t.base));
    let unit = (width as f64 - 1.0) / scale.max(1e-9);
    let pad = (row_h as f64 * 0.2) as i64;
    for (i, segs) in rows.iter().enumerate() {
        let y0 = (i as u32 * row_h) as i64;
        let mut x = 0.0;
        for (v, c) in segs {
            let x1 = x + v.max(0.0) * unit;
            let gap = if x1 - x > 6.0 { 2 } else { 0 };
            fill(&mut img, x.round() as i64, y0 + pad, x1.round() as i64 - gap, y0 + row_h as i64 - pad, px(*c));
            x = x1;
        }
    }
    img
}

pub fn line(t: &Theme, width: u32, height: u32, font_px: u32, pts: &[(f64, f64)], labels: &[String]) -> RgbImage {
    let (w, h) = (width * SS, height * SS);
    let mut buf = vec![0u8; (w * h * 3) as usize];
    let fonts = font_ready();
    'draw: {
        let root = BitMapBackend::with_buffer(&mut buf, (w, h)).into_drawing_area();
        let _ = root.fill(&color(t.base));
        let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
        let lo = ys.iter().cloned().fold(f64::INFINITY, f64::min);
        let hi = ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let span = (hi - lo).max(hi.abs() * 0.05).max(1e-6);
        let (y0, y1) = ((lo - span * 0.25).max(0.0), hi + span * 0.25);
        let n = pts.len().max(2) as f64;
        let fs = (font_px * SS) as f64;
        let label = ("mono", fs).into_font().color(&color(t.muted));
        let mut builder = ChartBuilder::on(&root);
        builder.margin((fs * 0.8) as u32);
        if fonts {
            builder.x_label_area_size((fs * 1.8) as u32).y_label_area_size((fs * 5.0) as u32);
        }
        let Ok(mut chart) = builder.build_cartesian_2d(-0.5..n - 0.5, y0..y1) else { break 'draw };
        let fmt_x = |x: &f64| {
            let i = x.round();
            if (x - i).abs() < 1e-6 && i >= 0.0 { labels.get(i as usize).cloned().unwrap_or_default() } else { String::new() }
        };
        let fmt_y = |y: &f64| format!("{y:.1}");
        let mut mesh = chart.configure_mesh();
        mesh.axis_style(color(t.line).stroke_width(SS))
            .bold_line_style(color(t.line).stroke_width(SS))
            .light_line_style(TRANSPARENT)
            .disable_x_mesh()
            .x_labels(pts.len().min(12))
            .y_labels(5)
            .x_label_formatter(&fmt_x)
            .y_label_formatter(&fmt_y);
        if fonts {
            mesh.label_style(label);
        }
        let _ = mesh.draw();
        let accent = color(t.accent);
        let _ = chart.draw_series(LineSeries::new(
            pts.iter().map(|p| (p.0, p.1)),
            accent.stroke_width(2 * SS),
        ));
        let _ = chart.draw_series(
            pts.iter().map(|p| Circle::new((p.0, p.1), (3 * SS) as i32, color(t.bright).filled())),
        );
    }
    finish(buf, w, h, width, height)
}

fn finish(buf: Vec<u8>, w: u32, h: u32, width: u32, height: u32) -> RgbImage {
    let big = RgbImage::from_raw(w, h, buf).unwrap_or_else(|| RgbImage::new(w, h));
    imageops::resize(&big, width, height, FilterType::Triangle)
}
