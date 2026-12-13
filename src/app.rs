use std::{
    collections::HashMap,
    fs,
    sync::mpsc::{self, Receiver},
    time::Instant,
};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui_image::{picker::Picker, protocol::Protocol};

use crate::{
    db::{Db, Measure, Run},
    jobs::{self, Kind, Model, Spec},
    stats::{self, Stats},
    theme::Theme,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Run,
    Results,
    Compare,
    History,
    Explain,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Run, Tab::Results, Tab::Compare, Tab::History, Tab::Explain];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Run => "run",
            Tab::Results => "results",
            Tab::Compare => "compare",
            Tab::History => "history",
            Tab::Explain => "explain",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    Kind,
    Model,
    Args,
    Label,
    Free,
}

impl Field {
    pub const ALL: [Field; 5] = [Field::Kind, Field::Model, Field::Args, Field::Label, Field::Free];

    fn text(self) -> bool {
        matches!(self, Field::Args | Field::Label)
    }
}

pub struct Active {
    pub id: i64,
    pub kind: Kind,
    pub model: String,
    pub status: String,
    pub started: Instant,
    pub log: Vec<String>,
    pub live: Vec<Measure>,
}

pub struct App {
    pub theme: Theme,
    pub db: Db,
    pub tab: Tab,
    pub quit: bool,
    pub models: Vec<Model>,
    pub kind: Kind,
    pub model: usize,
    pub args: HashMap<&'static str, String>,
    pub label: String,
    pub free: bool,
    pub field: Field,
    pub stats: Stats,
    pub active: Option<Active>,
    pub message: Option<String>,
    pub runs: Vec<Run>,
    pub headline: HashMap<i64, (String, f64)>,
    pub selected: usize,
    pub detail: Vec<Measure>,
    pub mark_a: Option<i64>,
    pub mark_b: Option<i64>,
    pub history_test: usize,
    pub explain_sel: usize,
    pub picker: Option<Picker>,
    pub images: HashMap<&'static str, (String, Protocol)>,
    confirm_delete: Option<i64>,
    stats_rx: Receiver<Stats>,
    last_poll: Instant,
}

impl App {
    pub fn new(theme: Theme, db: Db) -> Self {
        let (tx, stats_rx) = mpsc::channel();
        stats::spawn(tx);
        let models = jobs::models();
        let model = models.iter().position(|m| !m.served).unwrap_or(0);
        let args = Kind::ALL.iter().map(|k| (k.name(), k.default_args().to_string())).collect();
        let mut app = App {
            theme,
            db,
            tab: Tab::Run,
            quit: false,
            models,
            kind: Kind::Bench,
            model,
            args,
            label: String::new(),
            free: false,
            field: Field::Kind,
            stats: Stats::default(),
            active: None,
            message: None,
            runs: Vec::new(),
            headline: HashMap::new(),
            selected: 0,
            detail: Vec::new(),
            mark_a: None,
            mark_b: None,
            history_test: 0,
            explain_sel: 0,
            picker: None,
            images: HashMap::new(),
            confirm_delete: None,
            stats_rx,
            last_poll: Instant::now(),
        };
        app.free = app.default_free();
        app.reload();
        if let Some(run) = app.db.runs().ok().and_then(|r| r.into_iter().find(|r| r.status == "running")) {
            app.watch(run.id, Kind::from_name(&run.kind).unwrap_or(Kind::Bench), run.model);
        }
        app
    }

    pub fn reload(&mut self) {
        self.runs = self.db.runs().unwrap_or_default();
        self.headline.clear();
        for run in &self.runs {
            let ms = self.db.measures(run.id).unwrap_or_default();
            let pick = ms.iter().find(|m| m.test.starts_with("tg")).or(ms.first());
            if let Some(m) = pick {
                self.headline.insert(run.id, (m.test.clone(), m.tps));
            }
        }
        self.selected = self.selected.min(self.runs.len().saturating_sub(1));
        self.load_detail();
    }

    fn load_detail(&mut self) {
        self.history_test = 0;
        self.detail = match self.runs.get(self.selected) {
            Some(r) => self.db.measures(r.id).unwrap_or_default(),
            None => Vec::new(),
        };
    }

    pub fn run_by_id(&self, id: i64) -> Option<&Run> {
        self.runs.iter().find(|r| r.id == id)
    }

    fn key_results(&mut self, key: KeyEvent) {
        let Some(id) = self.runs.get(self.selected).map(|r| r.id) else { return };
        let confirm = self.confirm_delete.take();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                self.load_detail();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + 1).min(self.runs.len().saturating_sub(1));
                self.load_detail();
            }
            KeyCode::Char('a') => self.mark_a = Some(id),
            KeyCode::Char('b') => self.mark_b = Some(id),
            KeyCode::Char('c') if self.mark_a.is_some() && self.mark_b.is_some() => self.tab = Tab::Compare,
            KeyCode::Char('h') => self.tab = Tab::History,
            KeyCode::Char('d') if confirm == Some(id) => {
                if self.runs[self.selected].status == "running" {
                    jobs::stop(id);
                }
                let _ = self.db.delete_run(id);
                let _ = fs::remove_dir_all(jobs::job_dir(id));
                self.mark_a = self.mark_a.filter(|a| *a != id);
                self.mark_b = self.mark_b.filter(|b| *b != id);
                self.message = Some(format!("deleted run {id}"));
                self.reload();
            }
            KeyCode::Char('d') => {
                self.confirm_delete = Some(id);
                self.message = Some(format!("press d again to delete run {id}"));
            }
            _ => {}
        }
    }

    pub fn current_model(&self) -> Option<&Model> {
        self.models.get(self.model)
    }

    pub fn current_args(&self) -> &str {
        self.args.get(self.kind.name()).map(String::as_str).unwrap_or("")
    }

    fn default_free(&self) -> bool {
        self.kind != Kind::Server && self.current_model().is_some_and(|m| m.served)
    }

    pub fn editing(&self) -> bool {
        self.tab == Tab::Run && self.field.text()
    }

    fn watch(&mut self, id: i64, kind: Kind, model: String) {
        self.active = Some(Active {
            id,
            kind,
            model,
            status: "running".into(),
            started: Instant::now(),
            log: Vec::new(),
            live: Vec::new(),
        });
        self.refresh_active();
    }

    fn refresh_active(&mut self) {
        let Some(active) = self.active.as_mut() else { return };
        let dir = jobs::job_dir(active.id);
        let log = fs::read_to_string(dir.join("log")).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        active.log = lines[lines.len().saturating_sub(200)..].iter().map(|s| s.to_string()).collect();
        active.live = jobs::parse(active.kind, &dir);
        if let Ok(runs) = self.db.runs() {
            if let Some(run) = runs.iter().find(|r| r.id == active.id) {
                active.status = run.status.clone();
            }
        }
    }

    pub fn tick(&mut self) {
        while let Ok(s) = self.stats_rx.try_recv() {
            self.stats = s;
        }
        if self.last_poll.elapsed().as_millis() >= 500 {
            self.last_poll = Instant::now();
            if jobs::poll(&self.db) {
                self.reload();
            }
            if self.active.as_ref().is_some_and(|a| a.status == "running") {
                self.refresh_active();
            }
        }
    }

    fn start(&mut self) {
        let Some(model) = self.current_model().cloned() else { return };
        if self.kind == Kind::Server && !model.served {
            self.message = Some(format!("{} is not served by allam", model.name));
            return;
        }
        if self.active.as_ref().is_some_and(|a| a.status == "running") {
            self.message = Some("a run is still going; ctrl+x stops it".into());
            return;
        }
        let spec = Spec {
            kind: self.kind,
            model: model.clone(),
            args: self.current_args().to_string(),
            label: self.label.clone(),
            free: self.free,
        };
        match jobs::start(&self.db, &spec) {
            Ok(id) => {
                self.message = None;
                self.watch(id, self.kind, model.name);
                self.reload();
            }
            Err(e) => self.message = Some(format!("start failed: {e}")),
        }
    }

    fn stop(&mut self) {
        if let Some(a) = self.active.as_ref().filter(|a| a.status == "running") {
            jobs::stop(a.id);
            self.message = Some(format!("stopped run {}", a.id));
        }
    }

    fn cycle(&mut self, dir: i32) {
        match self.field {
            Field::Kind => {
                let i = Kind::ALL.iter().position(|k| *k == self.kind).unwrap_or(0) as i32;
                self.kind = Kind::ALL[(i + dir).rem_euclid(Kind::ALL.len() as i32) as usize];
                self.free = self.default_free();
            }
            Field::Model if !self.models.is_empty() => {
                self.model = (self.model as i32 + dir).rem_euclid(self.models.len() as i32) as usize;
                self.free = self.default_free();
            }
            Field::Free => self.free = !self.free,
            _ => {}
        }
    }

    fn text_mut(&mut self) -> Option<&mut String> {
        match self.field {
            Field::Args => self.args.get_mut(self.kind.name()),
            Field::Label => Some(&mut self.label),
            _ => None,
        }
    }

    fn move_field(&mut self, dir: i32) {
        let i = Field::ALL.iter().position(|f| *f == self.field).unwrap_or(0) as i32;
        self.field = Field::ALL[(i + dir).rem_euclid(Field::ALL.len() as i32) as usize];
    }

    pub fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => return self.quit = true,
            KeyCode::Tab => return self.switch(1),
            KeyCode::BackTab => return self.switch(-1),
            _ => {}
        }
        if !self.editing() {
            match key.code {
                KeyCode::Char('q') => return self.quit = true,
                KeyCode::Char(c @ '1'..='5') => return self.tab = Tab::ALL[c as usize - '1' as usize],
                _ => {}
            }
        }
        match self.tab {
            Tab::Run => self.key_run(key, ctrl),
            Tab::Results => self.key_results(key),
            Tab::Compare => {
                if key.code == KeyCode::Char('s') {
                    std::mem::swap(&mut self.mark_a, &mut self.mark_b);
                }
            }
            Tab::History => match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.history_test = self.history_test.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => {
                    self.history_test = (self.history_test + 1).min(self.detail.len().saturating_sub(1))
                }
                _ => {}
            },
            Tab::Explain => {
                let n = self.explain_runs().len();
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => self.explain_sel = self.explain_sel.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.explain_sel = (self.explain_sel + 1).min(n.saturating_sub(1)),
                    _ => {}
                }
            }
        }
    }

    pub fn explain_runs(&self) -> Vec<&Run> {
        self.runs.iter().filter(|r| r.kind == Kind::Explain.name() && r.status == "done").collect()
    }

    fn switch(&mut self, dir: i32) {
        let i = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0) as i32;
        self.tab = Tab::ALL[(i + dir).rem_euclid(Tab::ALL.len() as i32) as usize];
    }

    fn key_run(&mut self, key: KeyEvent, ctrl: bool) {
        match key.code {
            KeyCode::Char('x') if ctrl => self.stop(),
            KeyCode::Char('u') if ctrl => {
                if let Some(t) = self.text_mut() {
                    t.clear();
                }
            }
            KeyCode::Char('r') if ctrl => {
                let d = self.kind.default_args().to_string();
                self.args.insert(self.kind.name(), d);
            }
            KeyCode::Enter => self.start(),
            KeyCode::Up => self.move_field(-1),
            KeyCode::Down => self.move_field(1),
            KeyCode::Left => self.cycle(-1),
            KeyCode::Right => self.cycle(1),
            KeyCode::Char(' ') if self.field == Field::Free => self.cycle(1),
            KeyCode::Backspace => {
                if let Some(t) = self.text_mut() {
                    t.pop();
                }
            }
            KeyCode::Char(c) if !ctrl => {
                if let Some(t) = self.text_mut() {
                    t.push(c);
                }
            }
            _ => {}
        }
    }
}
