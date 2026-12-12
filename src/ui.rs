use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use crate::app::{App, Tab};

pub fn draw(f: &mut Frame, app: &App) {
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
    placeholder(f, app, inner);

    f.render_widget(
        Paragraph::new(Span::styled(" q quit  tab/1-4 switch", Style::new().fg(t.muted))),
        bottom,
    );
}

fn placeholder(f: &mut Frame, app: &App, area: Rect) {
    f.render_widget(
        Paragraph::new(Span::styled(app.tab.title(), Style::new().fg(app.theme.text))),
        area,
    );
}
