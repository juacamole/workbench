use ratatui::crossterm::event::{KeyCode, KeyEvent};

use std::time::Instant;

use crate::{db::Db, jobs, theme::Theme};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Run,
    Results,
    Compare,
    History,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Run, Tab::Results, Tab::Compare, Tab::History];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Run => "run",
            Tab::Results => "results",
            Tab::Compare => "compare",
            Tab::History => "history",
        }
    }
}

pub struct App {
    pub theme: Theme,
    pub db: Db,
    last_poll: Instant,
    pub tab: Tab,
    pub quit: bool,
}

impl App {
    pub fn new(theme: Theme, db: Db) -> Self {
        App { theme, db, last_poll: Instant::now(), tab: Tab::Run, quit: false }
    }

    pub fn tick(&mut self) {
        if self.last_poll.elapsed().as_millis() >= 1000 {
            self.last_poll = Instant::now();
            jobs::poll(&self.db);
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char(c @ '1'..='4') => self.tab = Tab::ALL[c as usize - '1' as usize],
            KeyCode::Tab => {
                let i = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0);
                self.tab = Tab::ALL[(i + 1) % Tab::ALL.len()];
            }
            _ => {}
        }
    }
}
