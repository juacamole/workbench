mod app;
mod chart;
mod db;
mod explain;
mod gguf;
mod jobs;
mod stats;
mod theme;
mod ui;

use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};

fn open_db() -> std::io::Result<db::Db> {
    let dir = jobs::data_dir();
    std::fs::create_dir_all(dir.join("jobs"))?;
    db::Db::open(&dir.join("workbench.sqlite")).map_err(std::io::Error::other)
}

fn main() -> std::io::Result<()> {
    let db = open_db()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return cli(&db, &args);
    }
    let mut terminal = ratatui::init();
    let mut app = app::App::new(theme::load(), db);
    app.picker = ratatui_image::picker::Picker::from_query_stdio().ok();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn usage() -> std::io::Result<()> {
    eprintln!("usage: workbench                          open the TUI");
    eprintln!("       workbench run KIND MODEL [ARGS..]  run and wait (KIND: bench, batched, server)");
    eprintln!("       workbench models                   list models");
    std::process::exit(2)
}

fn cli(db: &db::Db, args: &[String]) -> std::io::Result<()> {
    match args[0].as_str() {
        "models" => {
            for m in jobs::models() {
                let active = gguf::read(&m.path).map(|g| format!("{:6.2} GB active", gguf::active_bytes(&g) as f64 / 1e9));
                println!("{:30} {:16} {}", m.name, active.unwrap_or_default(), m.path);
            }
            Ok(())
        }
        "run" if args.len() >= 3 => {
            let Some(kind) = jobs::Kind::from_name(&args[1]) else { return usage() };
            let Some(model) = jobs::models().into_iter().find(|m| m.name == args[2]) else {
                eprintln!("unknown model {}", args[2]);
                std::process::exit(2)
            };
            let extra = args[3..]
                .iter()
                .map(|a| if a.contains(char::is_whitespace) { jobs::quote(a) } else { a.clone() })
                .collect::<Vec<_>>()
                .join(" ");
            let spec = jobs::Spec {
                kind,
                free: kind != jobs::Kind::Server && model.served,
                args: if extra.is_empty() { kind.default_args().to_string() } else { extra },
                label: String::new(),
                model,
            };
            let id = jobs::start(db, &spec)?;
            eprintln!("run {id}: {}", jobs::job_dir(id).display());
            while db.runs().map_err(std::io::Error::other)?.iter().any(|r| r.id == id && r.status == "running") {
                std::thread::sleep(Duration::from_millis(500));
                jobs::poll(db);
            }
            let run = db.runs().map_err(std::io::Error::other)?.into_iter().find(|r| r.id == id);
            println!("run {id}: {}", run.map(|r| r.status).unwrap_or_default());
            for m in db.measures(id).map_err(std::io::Error::other)? {
                println!("{:30} {:10.2} ± {:.2}", m.test, m.tps, m.stddev);
            }
            Ok(())
        }
        _ => usage(),
    }
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut app::App) -> std::io::Result<()> {
    while !app.quit {
        terminal.draw(|f| ui::draw(f, app))?;
        if event::poll(Duration::from_millis(250))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.key(key);
                }
            }
        }
        app.tick();
    }
    Ok(())
}
