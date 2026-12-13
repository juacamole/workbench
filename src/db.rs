use rusqlite::{Connection, params};

#[derive(Clone)]
pub struct Run {
    pub id: i64,
    pub started: String,
    pub kind: String,
    pub label: String,
    pub model: String,
    pub command: String,
    pub status: String,
    pub env: String,
}

pub struct Measure {
    pub test: String,
    pub tps: f64,
    pub stddev: f64,
    pub raw: String,
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &std::path::Path) -> rusqlite::Result<Db> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "create table if not exists runs (
                id integer primary key,
                started text not null default (datetime('now', 'localtime')),
                kind text not null,
                label text not null,
                model text not null,
                command text not null,
                status text not null
            );
            create table if not exists results (
                run_id integer not null references runs(id) on delete cascade,
                test text not null,
                tps real not null,
                stddev real not null,
                raw text not null
            );
            pragma foreign_keys = on;",
        )?;
        if !conn.prepare("select 1 from pragma_table_info('runs') where name = 'env'")?.exists([])? {
            conn.execute("alter table runs add column env text not null default ''", [])?;
        }
        Ok(Db { conn })
    }

    pub fn add_run(&self, kind: &str, label: &str, model: &str, command: &str, env: &str) -> rusqlite::Result<i64> {
        self.conn.execute(
            "insert into runs (kind, label, model, command, status, env) values (?1, ?2, ?3, ?4, 'running', ?5)",
            params![kind, label, model, command, env],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn set_status(&self, id: i64, status: &str) -> rusqlite::Result<()> {
        self.conn.execute("update runs set status = ?1 where id = ?2", params![status, id])?;
        Ok(())
    }

    pub fn add_measure(&self, id: i64, m: &Measure) -> rusqlite::Result<()> {
        self.conn.execute(
            "insert into results (run_id, test, tps, stddev, raw) values (?1, ?2, ?3, ?4, ?5)",
            params![id, m.test, m.tps, m.stddev, m.raw],
        )?;
        Ok(())
    }

    pub fn delete_run(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute("delete from results where run_id = ?1", params![id])?;
        self.conn.execute("delete from runs where id = ?1", params![id])?;
        Ok(())
    }

    pub fn runs(&self) -> rusqlite::Result<Vec<Run>> {
        let mut stmt = self.conn.prepare(
            "select id, started, kind, label, model, command, status, env from runs order by id desc",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Run {
                id: r.get(0)?,
                started: r.get(1)?,
                kind: r.get(2)?,
                label: r.get(3)?,
                model: r.get(4)?,
                command: r.get(5)?,
                status: r.get(6)?,
                env: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    pub fn measures(&self, id: i64) -> rusqlite::Result<Vec<Measure>> {
        let mut stmt = self
            .conn
            .prepare("select test, tps, stddev, raw from results where run_id = ?1 order by rowid")?;
        let rows = stmt.query_map([id], |r| {
            Ok(Measure { test: r.get(0)?, tps: r.get(1)?, stddev: r.get(2)?, raw: r.get(3)? })
        })?;
        rows.collect()
    }

    pub fn series(&self, model: &str, kind: &str, test: &str) -> rusqlite::Result<Vec<(i64, String, String, f64, f64, String)>> {
        let mut stmt = self.conn.prepare(
            "select r.id, r.started, r.label, m.tps, m.stddev, r.env from results m join runs r on r.id = m.run_id
             where r.model = ?1 and r.kind = ?2 and m.test = ?3 and r.status = 'done' order by r.id",
        )?;
        let rows = stmt.query_map(params![model, kind, test], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?;
        rows.collect()
    }
}
