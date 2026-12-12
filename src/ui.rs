use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, LineGauge, Paragraph, Row, Table, Wrap},
};

use crate::{
    app::{App, Field, Tab},
    db::Measure,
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
        _ => f.render_widget(Paragraph::new(Span::styled(app.tab.title(), Style::new().fg(t.text))), inner),
    }

    let help = match app.tab {
        Tab::Run => "↑↓ field  ←→ change  enter start  ctrl+x stop  ctrl+u clear  ctrl+r reset args  tab switch  ctrl+c quit",
        _ => "tab/1-4 switch  q quit",
    };
    let line = match &app.message {
        Some(m) => Line::from(vec![Span::styled(format!(" {m}  "), Style::new().fg(t.yellow)), Span::styled(help, Style::new().fg(t.muted))]),
        None => Line::from(Span::styled(format!(" {help}"), Style::new().fg(t.muted))),
    };
    f.render_widget(Paragraph::new(line), bottom);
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
