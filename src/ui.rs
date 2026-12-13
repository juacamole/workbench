use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, LineGauge, Paragraph, Row, Table, Wrap},
};

use crate::{
    app::{App, Field, Tab},
    chart,
    db::Measure,
    explain::{self, BANDWIDTH_GBS, PEAK_TFLOPS},
    theme::Theme,
};

pub fn draw(f: &mut Frame, app: &mut App) {
    let t = app.theme;
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(f.area());

    let mut tabs = vec![Span::styled(" workbench ", Style::new().fg(t.bright).add_modifier(Modifier::BOLD))];
    for (i, tab) in Tab::ALL.iter().enumerate() {
        let style = if *tab == app.tab {
            Style::new().fg(t.base).bg(t.accent)
        } else {
            Style::new().fg(t.muted)
        };
        tabs.push(Span::raw(" "));
        tabs.push(Span::styled(format!(" {} {} ", i + 1, tab.title()), style));
    }
    f.render_widget(Paragraph::new(Line::from(tabs)), top);

    let block = Block::new().borders(Borders::TOP).border_style(Style::new().fg(t.line));
    let inner = block.inner(body);
    f.render_widget(block, body);

    match app.tab {
        Tab::Run => run(f, app, inner),
        Tab::Results => results(f, app, inner),
        Tab::Compare => compare(f, app, inner),
        Tab::History => history(f, app, inner),
        Tab::Explain => explain(f, app, inner),
    }

    let help = match app.tab {
        Tab::Run => "↑↓ field  ←→ change  enter start  ctrl+x stop  ctrl+u clear  ctrl+r reset args  tab switch  ctrl+c quit",
        Tab::Results => "↑↓ select  a/b mark for compare  c compare  h history  d delete  tab/1-5 switch  q quit",
        Tab::Compare => "s swap A/B  mark runs with a/b in results  tab/1-5 switch  q quit",
        Tab::History => "↑↓ test  history of the run selected in results  tab/1-5 switch  q quit",
        Tab::Explain => "↑↓ select run  start one from run with kind explain  tab/1-5 switch  q quit",
    };
    let line = match &app.message {
        Some(m) => Line::from(vec![Span::styled(format!(" {m}  "), Style::new().fg(t.yellow)), Span::styled(help, Style::new().fg(t.muted))]),
        None => Line::from(Span::styled(format!(" {help}"), Style::new().fg(t.muted))),
    };
    f.render_widget(Paragraph::new(line), bottom);
}

fn status_color(t: &Theme, status: &str) -> ratatui::style::Color {
    match status {
        "done" => t.green,
        "failed" => t.red,
        _ => t.yellow,
    }
}

fn results(f: &mut Frame, app: &App, area: Rect) {
    let t = app.theme;
    let [list, detail] = Layout::horizontal([Constraint::Percentage(55), Constraint::Min(0)]).spacing(2).areas(area);
    let rows = app.runs.iter().enumerate().map(|(i, r)| {
        let mark = match (app.mark_a == Some(r.id), app.mark_b == Some(r.id)) {
            (true, _) => Span::styled("A", Style::new().fg(t.blue)),
            (_, true) => Span::styled("B", Style::new().fg(t.magenta)),
            _ => Span::raw(" "),
        };
        let (test, tps) = app
            .headline
            .get(&r.id)
            .map(|(test, tps)| (test.clone(), format!("{tps:.2}")))
            .unwrap_or_default();
        let base = if i == app.selected { Style::new().bg(t.raised) } else { Style::new() };
        Row::new(vec![
            Cell::from(mark),
            Cell::from(Span::styled(r.id.to_string(), Style::new().fg(t.muted))),
            Cell::from(Span::styled(r.started.get(5..16).unwrap_or("").to_string(), Style::new().fg(t.muted))),
            Cell::from(Span::styled(r.kind.clone(), Style::new().fg(t.text))),
            Cell::from(Span::styled(r.model.clone(), Style::new().fg(t.text))),
            Cell::from(Span::styled(r.label.clone(), Style::new().fg(t.accent))),
            Cell::from(Span::styled(test, Style::new().fg(t.muted))),
            Cell::from(Line::from(Span::styled(tps, Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Span::styled(r.status.clone(), Style::new().fg(status_color(&t, &r.status)))),
        ])
        .style(base)
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(1),
            Constraint::Length(4),
            Constraint::Length(11),
            Constraint::Length(7),
            Constraint::Min(14),
            Constraint::Length(12),
            Constraint::Length(10),
            Constraint::Length(9),
            Constraint::Length(7),
        ],
    )
    .header(
        Row::new(vec!["", "id", "started", "kind", "model", "label", "test", "t/s", "status"])
            .style(Style::new().fg(t.muted)),
    )
    .column_spacing(1);
    let mut state = ratatui::widgets::TableState::default().with_selected(Some(app.selected));
    f.render_stateful_widget(table, list, &mut state);

    let Some(run) = app.runs.get(app.selected) else {
        f.render_widget(Paragraph::new(Span::styled("no runs yet", Style::new().fg(t.muted))), detail);
        return;
    };
    let env_lines: Vec<&str> = run.env.lines().collect();
    let health = if run.status == "running" { Vec::new() } else { crate::jobs::health(run.id, &app.detail) };
    let [head, cmd, table, health_area, env] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(4),
        Constraint::Min(0),
        Constraint::Length(health.len().max(1) as u16 + 1),
        Constraint::Length(if env_lines.is_empty() { 0 } else { env_lines.len() as u16 + 1 }),
    ])
    .areas(detail);
    let block = section(&t, "health");
    let inner = block.inner(health_area);
    f.render_widget(block, health_area);
    let lines: Vec<Line> = if health.is_empty() {
        vec![Line::from(Span::styled("no problems seen", Style::new().fg(t.green)))]
    } else {
        health.iter().map(|h| Line::from(Span::styled(h.clone(), Style::new().fg(t.yellow)))).collect()
    };
    f.render_widget(Paragraph::new(lines), inner);
    let block = section(&t, "environment");
    let inner = block.inner(env);
    f.render_widget(block, env);
    f.render_widget(
        Paragraph::new(env_lines.iter().map(|l| Line::from(Span::styled(l.to_string(), Style::new().fg(t.muted)))).collect::<Vec<_>>()),
        inner,
    );
    let header = Line::from(vec![
        Span::styled(format!("run {}", run.id), Style::new().fg(t.bright).add_modifier(Modifier::BOLD)),
        Span::styled(format!("  {}  {}  {}", run.kind, run.model, run.started), Style::new().fg(t.text)),
    ]);
    f.render_widget(Paragraph::new(header), head);
    f.render_widget(
        Paragraph::new(Span::styled(run.command.clone(), Style::new().fg(t.muted))).wrap(Wrap { trim: false }),
        cmd,
    );
    if run.kind == "batched" {
        f.render_widget(batched_table(&t, &app.detail), table);
    } else {
        f.render_widget(measures_table(&t, &app.detail), table);
    }
}

fn batched_table<'a>(t: &Theme, ms: &'a [Measure]) -> Table<'a> {
    let rows = ms.iter().map(|m| {
        let raw: serde_json::Value = serde_json::from_str(&m.raw).unwrap_or_default();
        let tg = raw["tg"].as_f64().unwrap_or(1.0).max(1.0);
        let step = raw["t_tg"].as_f64().unwrap_or(0.0) / tg * 1000.0;
        Row::new(vec![
            Cell::from(Span::styled(m.test.clone(), Style::new().fg(t.text))),
            Cell::from(Line::from(Span::styled(format!("{:.2}", m.tps), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(format!("{step:.1}"), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(
                format!("{:.1}", raw["speed_pp"].as_f64().unwrap_or(0.0)),
                Style::new().fg(t.text),
            )).right_aligned()),
        ])
    });
    Table::new(
        rows,
        [Constraint::Length(22), Constraint::Length(10), Constraint::Length(12), Constraint::Length(10)],
    )
    .header(Row::new(vec!["test", "tg t/s", "ms/step", "pp t/s"]).style(Style::new().fg(t.muted)))
    .column_spacing(2)
}

fn image(f: &mut Frame, app: &mut App, slot: &'static str, area: Rect, key: String, make: impl FnOnce(u32, u32, u32, u32) -> image::RgbImage) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let Some(picker) = &app.picker else {
        f.render_widget(Paragraph::new(Span::styled("no graphics", Style::new().fg(app.theme.muted))), area);
        return;
    };
    let key = format!("{key}|{}x{}", area.width, area.height);
    if app.images.get(slot).is_none_or(|(k, _)| *k != key) {
        let fs = picker.font_size();
        let (cw, ch) = (fs.width as u32, fs.height as u32);
        let img = make(area.width as u32 * cw, area.height as u32 * ch, cw, ch);
        if let Ok(dir) = std::env::var("WORKBENCH_DUMP") {
            let _ = img.save(format!("{dir}/{slot}.png"));
        }
        match picker.new_protocol(image::DynamicImage::ImageRgb8(img), area.as_size(), ratatui_image::Resize::Fit(None)) {
            Ok(p) => {
                app.images.insert(slot, (key, p));
            }
            Err(_) => return,
        }
    }
    if let Some((_, p)) = app.images.get(slot) {
        f.render_widget(ratatui_image::Image::new(p), area);
    }
}

fn run_line(t: &Theme, label: &str, color: ratatui::style::Color, run: Option<&crate::db::Run>) -> Line<'static> {
    match run {
        Some(r) => Line::from(vec![
            Span::styled(format!("{label} "), Style::new().fg(color).add_modifier(Modifier::BOLD)),
            Span::styled(format!("run {}  ", r.id), Style::new().fg(t.bright)),
            Span::styled(format!("{}  {}  {}  ", r.kind, r.model, r.started), Style::new().fg(t.text)),
            Span::styled(r.label.clone(), Style::new().fg(t.accent)),
        ]),
        None => Line::from(vec![
            Span::styled(format!("{label} "), Style::new().fg(color).add_modifier(Modifier::BOLD)),
            Span::styled("not marked", Style::new().fg(t.muted)),
        ]),
    }
}

fn compare(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let a = app.mark_a.and_then(|id| app.run_by_id(id)).map(|r| (r.id, r.command.clone()));
    let b = app.mark_b.and_then(|id| app.run_by_id(id)).map(|r| (r.id, r.command.clone()));
    let [head, body] = Layout::vertical([Constraint::Length(7), Constraint::Min(0)]).areas(area);
    let [la, ca, lb, cb, envl, outl, healthl] = Layout::vertical([Constraint::Length(1); 7]).areas(head);
    let sick: Vec<String> = [("A", app.mark_a), ("B", app.mark_b)]
        .iter()
        .filter_map(|(n, id)| {
            let id = (*id)?;
            let h = crate::jobs::health(id, &app.db.measures(id).unwrap_or_default());
            (!h.is_empty()).then(|| format!("{n}: {}", h[0]))
        })
        .collect();
    if !sick.is_empty() {
        f.render_widget(Paragraph::new(Span::styled(format!("health {}", sick.join("  ")), Style::new().fg(t.yellow))), healthl);
    }
    if let (Some(oa), Some(ob)) = (app.mark_a.and_then(crate::jobs::output), app.mark_b.and_then(crate::jobs::output)) {
        let line = match oa.chars().zip(ob.chars()).position(|(x, y)| x != y).or((oa.len() != ob.len()).then(|| oa.chars().count().min(ob.chars().count()))) {
            None => Span::styled("same output", Style::new().fg(t.green)),
            Some(i) => Span::styled(format!("output differs from character {i} on"), Style::new().fg(t.red)),
        };
        f.render_widget(Paragraph::new(line), outl);
    }
    if let (Some(ra), Some(rb)) = (app.mark_a.and_then(|id| app.run_by_id(id)), app.mark_b.and_then(|id| app.run_by_id(id))) {
        let diff = crate::jobs::env_diff(&ra.env, &rb.env);
        let line = if diff.is_empty() {
            Span::styled("same environment", Style::new().fg(t.muted))
        } else {
            Span::styled(format!("environment differs: {}", diff.join(", ")), Style::new().fg(t.yellow))
        };
        f.render_widget(Paragraph::new(line), envl);
    }
    f.render_widget(Paragraph::new(run_line(&t, "A", t.blue, app.mark_a.and_then(|id| app.run_by_id(id)))), la);
    f.render_widget(Paragraph::new(Span::styled(a.as_ref().map(|x| x.1.clone()).unwrap_or_default(), Style::new().fg(t.muted))), ca);
    f.render_widget(Paragraph::new(run_line(&t, "B", t.magenta, app.mark_b.and_then(|id| app.run_by_id(id)))), lb);
    f.render_widget(Paragraph::new(Span::styled(b.as_ref().map(|x| x.1.clone()).unwrap_or_default(), Style::new().fg(t.muted))), cb);
    let (Some((a, _)), Some((b, _))) = (a, b) else {
        f.render_widget(
            Paragraph::new(Span::styled("mark two runs in results with a and b", Style::new().fg(t.muted))),
            body,
        );
        return;
    };
    let ma = app.db.measures(a).unwrap_or_default();
    let mb = app.db.measures(b).unwrap_or_default();
    let mut tests: Vec<String> = ma.iter().map(|m| m.test.clone()).collect();
    for m in &mb {
        if !tests.contains(&m.test) {
            tests.push(m.test.clone());
        }
    }
    let find = |ms: &[Measure], test: &str| ms.iter().find(|m| m.test == test).map(|m| (m.tps, m.stddev));
    let mut bars = Vec::new();
    let mut rows = Vec::new();
    for test in &tests {
        let (va, vb) = (find(&ma, test), find(&mb, test));
        let fmt = |v: Option<(f64, f64)>| match v {
            Some((x, sd)) if sd > 0.0 => format!("{x:.2} ±{sd:.1}"),
            Some((x, _)) => format!("{x:.2}"),
            None => "-".into(),
        };
        let (delta, noise, verdict, vc) = match (va, vb) {
            (Some((x, sx)), Some((y, sy))) if x > 0.0 && y > 0.0 => {
                let d = (y - x) / x * 100.0;
                let n = if sx == 0.0 && sy == 0.0 { 2.0 } else { 200.0 * ((sx / x).powi(2) + (sy / y).powi(2)).sqrt() };
                let (v, c) = if d.abs() <= n { ("noise", t.muted) } else if d > 0.0 { ("better", t.green) } else { ("worse", t.red) };
                (d, n, v, c)
            }
            _ => (0.0, 0.0, "", t.muted),
        };
        bars.push((delta, noise));
        rows.push(Row::new(vec![
            Cell::from(Span::styled(test.clone(), Style::new().fg(t.text))),
            Cell::from(Line::from(Span::styled(fmt(va), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(fmt(vb), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(if verdict.is_empty() { String::new() } else { format!("{delta:+.1}%") }, Style::new().fg(vc))).right_aligned()),
            Cell::from(Span::styled(verdict, Style::new().fg(vc))),
        ]));
    }
    let widths = [Constraint::Length(26), Constraint::Length(16), Constraint::Length(16), Constraint::Length(9), Constraint::Length(7)];
    let table_w: u16 = 26 + 16 + 16 + 9 + 7 + 2 * 4;
    let [table_area, _, chart_col] =
        Layout::horizontal([Constraint::Length(table_w), Constraint::Length(3), Constraint::Min(10)]).areas(body);
    f.render_widget(
        Table::new(rows, widths)
            .header(Row::new(vec!["test", "A t/s", "B t/s", "B vs A", ""]).style(Style::new().fg(t.muted)))
            .column_spacing(2),
        table_area,
    );
    let scale = bars.iter().map(|(d, n)| d.abs().max(*n)).fold(2.0, f64::max) * 1.15;
    let [scale_row, chart_area] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(chart_col);
    let w = scale_row.width as usize;
    let left = format!("-{scale:.0}%");
    let right = format!("+{scale:.0}%");
    let mid = w / 2;
    let mut s = left.clone();
    s += &" ".repeat(mid.saturating_sub(left.len()));
    s += "0";
    s += &" ".repeat(w.saturating_sub(s.chars().count() + right.len()));
    s += &right;
    f.render_widget(Paragraph::new(Span::styled(s, Style::new().fg(t.muted))), scale_row);
    let chart_rect = Rect { height: (bars.len() as u16).min(chart_area.height), ..chart_area };
    let key = format!("cmp{a}-{b}-{bars:?}");
    image(f, app, "compare", chart_rect, key, |w, _, _, ch| chart::bars(&t, w, ch, &bars, scale));
}

fn history(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let Some(run) = app.runs.get(app.selected) else {
        f.render_widget(Paragraph::new(Span::styled("no runs yet", Style::new().fg(t.muted))), area);
        return;
    };
    let (model, kind) = (run.model.clone(), run.kind.clone());
    let tests: Vec<String> = app.detail.iter().map(|m| m.test.clone()).collect();
    let [left, right] = Layout::horizontal([Constraint::Length(76), Constraint::Min(0)]).spacing(2).areas(area);
    let [title, list, points] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(tests.len() as u16 + 1),
        Constraint::Min(0),
    ])
    .areas(left);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!("{kind}  "), Style::new().fg(t.text)),
            Span::styled(model.clone(), Style::new().fg(t.bright)),
        ])),
        title,
    );
    let lines: Vec<Line> = tests
        .iter()
        .enumerate()
        .map(|(i, test)| {
            if i == app.history_test {
                Line::from(vec![Span::styled("› ", Style::new().fg(t.accent)), Span::styled(test.clone(), Style::new().fg(t.bright))])
            } else {
                Line::from(Span::styled(format!("  {test}"), Style::new().fg(t.muted)))
            }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), list);
    let Some(test) = tests.get(app.history_test).cloned() else { return };
    let series = app.db.series(&model, &kind, &test).unwrap_or_default();
    let block = section(&t, "runs");
    let inner = block.inner(points);
    f.render_widget(block, points);
    let changed: Vec<String> = series
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i == 0 {
                return String::new();
            }
            let mut diff = crate::jobs::env_diff(&series[i - 1].5, &s.5);
            if let (Some(a), Some(b)) = (crate::jobs::output(series[i - 1].0), crate::jobs::output(s.0)) {
                if a != b {
                    diff.insert(0, "OUTPUT".into());
                }
            }
            diff.join(", ")
        })
        .collect();
    let rows = series.iter().zip(&changed).rev().map(|((id, started, label, tps, sd, _), changed)| {
        Row::new(vec![
            Cell::from(Span::styled(id.to_string(), Style::new().fg(t.muted))),
            Cell::from(Span::styled(started.get(5..16).unwrap_or("").to_string(), Style::new().fg(t.muted))),
            Cell::from(Span::styled(label.clone(), Style::new().fg(t.accent))),
            Cell::from(Line::from(Span::styled(format!("{tps:.2}"), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Span::styled(if *sd > 0.0 { format!("±{sd:.1}") } else { String::new() }, Style::new().fg(t.muted))),
            Cell::from(Span::styled(changed.clone(), Style::new().fg(t.yellow))),
        ])
    });
    f.render_widget(
        Table::new(rows, [Constraint::Length(4), Constraint::Length(11), Constraint::Length(12), Constraint::Length(9), Constraint::Length(7), Constraint::Min(0)])
            .column_spacing(1),
        inner,
    );
    let pts: Vec<(f64, f64)> = series.iter().enumerate().map(|(i, s)| (i as f64, s.3)).collect();
    let labels: Vec<String> = series.iter().map(|s| format!("#{}", s.0)).collect();
    let [chart_title, chart_area] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(right);
    f.render_widget(
        Paragraph::new(Span::styled(format!("{test}  t/s over runs"), Style::new().fg(t.text))),
        chart_title,
    );
    if pts.is_empty() {
        return;
    }
    let key = format!("hist{model}{kind}{test}{pts:?}");
    image(f, app, "history", chart_area, key, |w, h, _, ch| chart::line(&t, w, h, ch * 7 / 10, &pts, &labels));
}

pub fn section(t: &Theme, title: &str) -> Block<'static> {
    Block::new()
        .borders(Borders::TOP)
        .border_style(Style::new().fg(t.line))
        .title(Span::styled(format!(" {title} "), Style::new().fg(t.muted)))
}

fn run(f: &mut Frame, app: &App, area: Rect) {
    let [left, right] = Layout::horizontal([Constraint::Length(56), Constraint::Min(0)]).spacing(2).areas(area);
    let [form, stats] = Layout::vertical([Constraint::Length(10), Constraint::Min(0)]).areas(left);
    run_form(f, app, form);
    run_stats(f, app, stats);
    run_job(f, app, right);
}

fn run_form(f: &mut Frame, app: &App, area: Rect) {
    let t = app.theme;
    let model = app.current_model();
    let rows: [(Field, &str, String); 5] = [
        (Field::Kind, "kind", app.kind.name().to_string()),
        (Field::Model, "model", model.map(|m| m.name.clone()).unwrap_or("none".into())),
        (Field::Args, "args", app.current_args().to_string()),
        (Field::Label, "label", app.label.clone()),
        (Field::Free, "unload", if app.free { "yes, unload allam's model first".into() } else { "no".into() }),
    ];
    let heights: Vec<Constraint> = rows
        .iter()
        .map(|(field, _, _)| Constraint::Length(if *field == Field::Args { 3 } else { 1 }))
        .chain([Constraint::Length(1), Constraint::Min(0)])
        .collect();
    let areas = Layout::vertical(heights).split(area);
    for (i, (field, name, value)) in rows.iter().enumerate() {
        let focused = app.field == *field;
        let marker = Span::styled(if focused { "› " } else { "  " }, Style::new().fg(t.accent));
        let label = Span::styled(format!("{name:8}"), Style::new().fg(if focused { t.text } else { t.muted }));
        let vstyle = Style::new().fg(if focused { t.bright } else { t.text });
        let value = match field {
            Field::Kind | Field::Model if focused => format!("‹ {value} ›"),
            Field::Args | Field::Label if focused => format!("{value}▏"),
            _ => value.clone(),
        };
        let line = Line::from(vec![marker, label, Span::styled(value, vstyle)]);
        f.render_widget(Paragraph::new(line).wrap(Wrap { trim: false }), areas[i]);
    }
    if let Some(m) = model {
        f.render_widget(
            Paragraph::new(Span::styled(format!("          {}", m.path), Style::new().fg(t.muted))),
            areas[rows.len()],
        );
    }
}

fn gib(b: u64) -> f64 {
    b as f64 / (1u64 << 30) as f64
}

fn run_stats(f: &mut Frame, app: &App, area: Rect) {
    let t = app.theme;
    let s = &app.stats;
    let block = section(&t, "system");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [mem, cpu, swap, allam] = Layout::vertical([Constraint::Length(1); 4]).areas(inner);
    let used = s.mem_total.saturating_sub(s.mem_available);
    let ratio = if s.mem_total > 0 { used as f64 / s.mem_total as f64 } else { 0.0 };
    let gauge = |label: String, ratio: f64| {
        let color = if ratio > 0.9 { t.red } else if ratio > 0.75 { t.yellow } else { t.accent };
        LineGauge::default()
            .label(Span::styled(label, Style::new().fg(t.text)))
            .ratio(ratio.clamp(0.0, 1.0))
            .filled_style(Style::new().fg(color))
            .unfilled_style(Style::new().fg(t.line))
    };
    f.render_widget(gauge(format!("{:18}", format!("ram  {:4.1}/{:.0} GiB", gib(used), gib(s.mem_total))), ratio), mem);
    f.render_widget(gauge(format!("{:18}", format!("cpu  {:4.1} %", s.cpu)), s.cpu / 100.0), cpu);
    let swap_style = Style::new().fg(if s.swap_used > 1 << 30 { t.yellow } else { t.text });
    f.render_widget(Paragraph::new(Span::styled(format!("swap {:4.1} GiB", gib(s.swap_used)), swap_style)), swap);
    let line = match &s.allam {
        Some(a) => Line::from(vec![
            Span::styled("allam ", Style::new().fg(t.text)),
            Span::styled(if a.model.is_empty() { "-".to_string() } else { a.model.clone() }, Style::new().fg(t.bright)),
            Span::styled(format!("  {}", a.state), Style::new().fg(t.muted)),
            if a.busy { Span::styled("  busy", Style::new().fg(t.yellow)) } else { Span::styled("  idle", Style::new().fg(t.muted)) },
        ]),
        None => Line::from(Span::styled("allam not running", Style::new().fg(t.muted))),
    };
    f.render_widget(Paragraph::new(line), allam);
}

pub fn measures_table<'a>(t: &Theme, ms: &'a [Measure]) -> Table<'a> {
    let rows = ms.iter().map(|m| {
        Row::new(vec![
            Cell::from(Span::styled(m.test.clone(), Style::new().fg(t.text))),
            Cell::from(Line::from(Span::styled(format!("{:.2}", m.tps), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(
                if m.stddev > 0.0 { format!("± {:.2}", m.stddev) } else { String::new() },
                Style::new().fg(t.muted),
            ))),
        ])
    });
    Table::new(rows, [Constraint::Length(30), Constraint::Length(12), Constraint::Length(12)])
        .header(Row::new(vec!["test", "t/s", ""]).style(Style::new().fg(t.muted)))
        .column_spacing(2)
}

fn run_job(f: &mut Frame, app: &App, area: Rect) {
    let t = app.theme;
    let Some(a) = &app.active else {
        f.render_widget(
            Paragraph::new(Span::styled("no run yet. pick kind, model and args, then enter.", Style::new().fg(t.muted))),
            area,
        );
        return;
    };
    let status_color = match a.status.as_str() {
        "done" => t.green,
        "failed" => t.red,
        _ => t.yellow,
    };
    let secs = a.started.elapsed().as_secs();
    let header = Line::from(vec![
        Span::styled(format!("run {}", a.id), Style::new().fg(t.bright).add_modifier(Modifier::BOLD)),
        Span::styled(format!("  {}  {}  ", a.kind.name(), a.model), Style::new().fg(t.text)),
        Span::styled(a.status.clone(), Style::new().fg(status_color)),
        Span::styled(
            if a.status == "running" { format!("  {:02}:{:02}", secs / 60, secs % 60) } else { String::new() },
            Style::new().fg(t.muted),
        ),
    ]);
    let table_h = (a.live.len() as u16 + 2).min(area.height / 2).max(3);
    let [head, table, log] =
        Layout::vertical([Constraint::Length(2), Constraint::Length(table_h), Constraint::Min(0)]).areas(area);
    f.render_widget(Paragraph::new(header), head);
    f.render_widget(measures_table(&t, &a.live), table);
    let block = section(&t, "log");
    let inner = block.inner(log);
    f.render_widget(block, log);
    let skip = a.log.len().saturating_sub(inner.height as usize);
    let lines: Vec<Line> = a.log[skip..]
        .iter()
        .map(|l| Line::from(Span::styled(l.clone(), Style::new().fg(t.muted))))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn explain(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let runs: Vec<_> = app.explain_runs().into_iter().cloned().collect();
    if runs.is_empty() {
        f.render_widget(
            Paragraph::new(Span::styled(
                "no explain runs yet. in run, pick kind explain and a model, then enter.",
                Style::new().fg(t.muted),
            )),
            area,
        );
        return;
    }
    app.explain_sel = app.explain_sel.min(runs.len() - 1);
    let [left, right] = Layout::horizontal([Constraint::Length(44), Constraint::Min(0)]).spacing(3).areas(area);
    let rows = runs.iter().enumerate().map(|(i, r)| {
        let base = if i == app.explain_sel { Style::new().bg(t.raised) } else { Style::new() };
        Row::new(vec![
            Cell::from(Span::styled(r.id.to_string(), Style::new().fg(t.muted))),
            Cell::from(Span::styled(r.model.clone(), Style::new().fg(t.text))),
            Cell::from(Span::styled(r.label.clone(), Style::new().fg(t.accent))),
        ])
        .style(base)
    });
    f.render_widget(
        Table::new(rows, [Constraint::Length(4), Constraint::Min(16), Constraint::Length(12)])
            .header(Row::new(vec!["id", "model", "label"]).style(Style::new().fg(t.muted)))
            .column_spacing(1),
        left,
    );
    let run = runs[app.explain_sel].clone();
    let ms = app.db.measures(run.id).unwrap_or_default();
    let [head, total, bar, scale, _, table, prompt_area, mtp_area, notes, ops_area] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Length(4),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(7),
        Constraint::Length(4),
        Constraint::Length(3),
        Constraint::Length(6),
        Constraint::Min(0),
    ])
    .areas(right);
    f.render_widget(Paragraph::new(run_line(&t, "", t.text, Some(&run))), head);
    let Some(b) = explain::breakdown(&ms) else {
        f.render_widget(
            Paragraph::new(Span::styled(
                "this run lacks a plain tg result or the model size. do not sweep values in explain args.",
                Style::new().fg(t.muted),
            )),
            total,
        );
        return;
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!("{:.2} t/s", b.tps), Style::new().fg(t.bright).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  =  {:.1} ms per token", b.total), Style::new().fg(t.text)),
            Span::styled(
                format!(
                    "    {:.0} GB/s of {BANDWIDTH_GBS:.0} GB/s ({:.0} %)",
                    b.active_gb * b.tps,
                    b.active_gb * b.tps / BANDWIDTH_GBS * 100.0
                ),
                Style::new().fg(t.muted),
            ),
        ])),
        total,
    );
    let overhead = b.overhead.unwrap_or(0.0);
    let base = vec![(b.floor, t.green), (overhead, t.yellow), (b.rest, t.red)];
    let mut bars = vec![base.clone()];
    if let Some(c) = b.context.filter(|c| *c > 0.0) {
        let mut deep = base;
        deep.push((c, t.blue));
        bars.push(deep);
    }
    let max = b.total + b.context.unwrap_or(0.0).max(0.0);
    let [labels, chart_area] = Layout::horizontal([Constraint::Length(9), Constraint::Min(10)]).areas(bar);
    let row_h = bar.height / 2;
    let names = ["ctx 0", "ctx 4k"];
    for (i, name) in names.iter().take(bars.len()).enumerate() {
        let r = Rect { y: labels.y + i as u16 * row_h + row_h / 2, height: 1, ..labels };
        f.render_widget(Paragraph::new(Span::styled(*name, Style::new().fg(t.muted))), r);
    }
    let chart_rect = Rect { height: row_h * bars.len() as u16, ..chart_area };
    let key = format!("explain{}-{bars:?}", run.id);
    image(f, app, "explain", chart_rect, key, |w, _, _, ch| chart::stack(&t, w, ch * row_h as u32, &bars, max));
    let w = chart_area.width as usize;
    let right_label = format!("{max:.0} ms");
    let s = format!("{:9}0{}{right_label}", "", " ".repeat(w.saturating_sub(1 + right_label.len())));
    f.render_widget(Paragraph::new(Span::styled(s, Style::new().fg(t.muted))), scale);
    let pct = |v: f64| format!("{:.0} %", v / b.total * 100.0);
    let row = |color, name: &str, ms: String, share: String, note: String| {
        Row::new(vec![
            Cell::from(Span::styled("■", Style::new().fg(color))),
            Cell::from(Span::styled(name.to_string(), Style::new().fg(t.text))),
            Cell::from(Line::from(Span::styled(ms, Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(share, Style::new().fg(t.text))).right_aligned()),
            Cell::from(Span::styled(note, Style::new().fg(t.muted))),
        ])
    };
    let mut rows = vec![
        row(
            t.green,
            "bandwidth floor",
            format!("{:.1} ms", b.floor),
            pct(b.floor),
            format!("{} of weights per token at {BANDWIDTH_GBS:.0} GB/s: the hardware limit", size(b.active_gb)),
        ),
        match (b.overhead, b.dispatches, b.per_dispatch_us) {
            (Some(o), Some(n), Some(c)) => row(
                t.yellow,
                "dispatch overhead",
                format!("{o:.1} ms"),
                pct(o),
                format!("{n:.0} dispatches × {c:.1} µs, measured by turning fusion off"),
            ),
            _ => row(t.yellow, "dispatch overhead", "?".into(), String::new(), "not measurable for this run".into()),
        },
        row(
            t.red,
            "rest",
            format!("{:.1} ms", b.rest),
            pct(b.rest),
            "shaders slower than bandwidth, plus fixed cost per token".into(),
        ),
    ];
    if let Some(c) = b.cpu {
        rows.push(row(t.muted, "cpu", format!("{c:.1} ms"), String::new(), "CPU work per token, all threads; it overlaps the GPU and only costs time near the total".into()));
    }
    if let Some(c) = b.context {
        rows.push(row(t.blue, "context 4k", format!("{c:+.1} ms"), String::new(), "attention over 4096 tokens of context".into()));
    }
    f.render_widget(
        Table::new(
            rows,
            [Constraint::Length(1), Constraint::Length(18), Constraint::Length(10), Constraint::Length(6), Constraint::Min(10)],
        )
        .header(Row::new(vec!["", "part", "per token", "share", ""]).style(Style::new().fg(t.muted)))
        .column_spacing(2),
        table,
    );
    if let Some(p) = explain::prompt(&ms) {
        let floor = p.compute.max(p.bytes.unwrap_or(0.0));
        let mut lines = vec![
            Line::from(vec![
                Span::styled("prompt  ", Style::new().fg(t.muted)),
                Span::styled(format!("{:.1} t/s", p.tps), Style::new().fg(t.bright).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  =  {:.2} ms per token", p.total), Style::new().fg(t.text)),
                Span::styled(format!("    {:.0} % of the hardware limit", floor / p.total * 100.0), Style::new().fg(t.muted)),
            ]),
            Line::from(Span::styled(
                format!(
                    "        floor {:.2} ms: 2 × {:.2} B active params at {PEAK_TFLOPS} TFLOPS{}",
                    p.compute,
                    p.params_b,
                    p.bytes.map(|b| format!(", weights {b:.2} ms per token in a batch of {}", crate::jobs::EXPLAIN_PP)).unwrap_or_default()
                ),
                Style::new().fg(t.muted),
            )),
        ];
        if let Some(d) = p.deep_tps {
            lines.push(Line::from(Span::styled(
                format!("        at {} tokens of context: {d:.1} t/s ({:+.0} %)", crate::jobs::EXPLAIN_DEPTH, (d / p.tps - 1.0) * 100.0),
                Style::new().fg(t.muted),
            )));
        }
        f.render_widget(Paragraph::new(lines), Rect { y: prompt_area.y + 1, height: prompt_area.height.saturating_sub(1), ..prompt_area });
    }
    let server = app.runs.iter().find(|r| r.kind == "server" && r.model == run.model && r.status == "done").map(|r| r.id);
    if let Some((sid, m)) = server.and_then(|id| Some((id, explain::mtp(&app.db.measures(id).unwrap_or_default())?))) {
        let lines = vec![
            Line::from(vec![
                Span::styled("mtp     ", Style::new().fg(t.muted)),
                Span::styled(format!("{:.1} t/s", m.tps), Style::new().fg(t.bright).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  =  {:.2}× plain", m.tps / b.tps), Style::new().fg(t.text)),
                Span::styled(format!("    server run {sid}, {:.0} % of drafts accepted", m.accept * 100.0), Style::new().fg(t.muted)),
            ]),
            Line::from(Span::styled(
                format!(
                    "        {:.2} tokens per step, {:.1} ms per step vs {:.1} ms plain; all drafts accepted: {:.1} t/s",
                    m.tokens_per_step,
                    m.step_ms,
                    b.total,
                    (1.0 + m.drafts_per_step) / m.step_ms * 1000.0
                ),
                Style::new().fg(t.muted),
            )),
        ];
        f.render_widget(Paragraph::new(lines), mtp_area);
    }
    let mut lines: Vec<Line> = crate::jobs::health(run.id, &ms)
        .into_iter()
        .map(|h| Line::from(Span::styled(format!("health: {h}"), Style::new().fg(t.yellow))))
        .collect();
    lines.extend(explain::verdict(&b).into_iter().map(|s| Line::from(Span::styled(s, Style::new().fg(t.text)))));
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), notes);
    let perf = std::fs::read_to_string(crate::jobs::job_dir(run.id).join("perf.txt")).unwrap_or_default();
    explain_ops(f, &t, ops_area, &explain::ops(&perf, b.floor + b.rest), b.floor + b.rest);
}

fn explain_ops(f: &mut Frame, t: &Theme, area: Rect, ops: &[explain::Op], target: f64) {
    if ops.is_empty() {
        return;
    }
    let block = section(t, "green + red by op, estimated");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [table, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    let rows = ops.iter().map(|o| {
        let gbs = o.bytes.filter(|_| o.ms > 0.0).map(|b| b / 1e9 / (o.ms / 1000.0));
        let gcolor = match gbs {
            Some(g) if g >= 200.0 => t.green,
            Some(g) if g >= 80.0 => t.yellow,
            Some(_) => t.red,
            None => t.muted,
        };
        Row::new(vec![
            Cell::from(Span::styled(o.name.clone(), Style::new().fg(t.text))),
            Cell::from(Line::from(Span::styled(o.count.to_string(), Style::new().fg(t.muted))).right_aligned()),
            Cell::from(Line::from(Span::styled(format!("{:.1} ms", o.ms), Style::new().fg(t.bright))).right_aligned()),
            Cell::from(Line::from(Span::styled(format!("{:.0} %", o.ms / target * 100.0), Style::new().fg(t.text))).right_aligned()),
            Cell::from(Line::from(Span::styled(o.bytes.map(|b| size(b / 1e9)).unwrap_or_default(), Style::new().fg(t.muted))).right_aligned()),
            Cell::from(Line::from(Span::styled(gbs.map(|g| format!("{g:.0} GB/s")).unwrap_or_default(), Style::new().fg(gcolor))).right_aligned()),
        ])
    });
    f.render_widget(
        Table::new(
            rows,
            [Constraint::Min(24), Constraint::Length(6), Constraint::Length(9), Constraint::Length(6), Constraint::Length(9), Constraint::Length(10)],
        )
        .header(Row::new(vec!["op", "count", "time", "share", "weights", "speed"]).style(Style::new().fg(t.muted)))
        .column_spacing(2),
        table,
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            "from GGML_VK_PERF_LOGGER, its per-op offset removed and scaled to the measured green + red: read as shares",
            Style::new().fg(t.muted),
        )),
        foot,
    );
}

fn size(gb: f64) -> String {
    if gb >= 1.0 { format!("{gb:.2} GB") } else { format!("{:.0} MB", gb * 1000.0) }
}
