use std::{
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::Value;

use crate::{
    db::{Db, Measure},
    gguf,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Bench,
    Batched,
    Server,
    Explain,
    Sanity,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Bench, Kind::Batched, Kind::Server, Kind::Explain, Kind::Sanity];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Bench => "bench",
            Kind::Batched => "batched",
            Kind::Server => "server",
            Kind::Explain => "explain",
            Kind::Sanity => "sanity",
        }
    }

    pub fn from_name(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == s)
    }

    pub fn default_args(self) -> &'static str {
        match self {
            Kind::Bench => "-ngl 999 -fa on -p 512 -n 128",
            Kind::Batched => "-ngl 999 -fa on -c 4096 -npp 128 -ntg 64 -npl 1,2,4",
            Kind::Explain | Kind::Sanity => "-ngl 999 -fa on",
            Kind::Server => "-n 256 -r 3 -p 'Write a C program that prints the first 20 primes.'",
        }
    }
}

#[derive(Clone)]
pub struct Model {
    pub name: String,
    pub path: String,
    pub served: bool,
}

pub struct Spec {
    pub kind: Kind,
    pub model: Model,
    pub args: String,
    pub label: String,
    pub free: bool,
}

pub fn data_dir() -> PathBuf {
    match std::env::var("WORKBENCH_DATA") {
        Ok(d) => PathBuf::from(d),
        Err(_) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("lab/data"),
    }
}

pub fn job_dir(id: i64) -> PathBuf {
    data_dir().join("jobs").join(id.to_string())
}

pub fn models() -> Vec<Model> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let mut out = Vec::new();
    let ini = fs::read_to_string(home.join("models/models.ini")).unwrap_or_default();
    let mut section = String::new();
    for line in ini.lines() {
        let line = line.trim();
        if let Some(s) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = s.to_string();
        } else if let Some((k, v)) = line.split_once('=') {
            if k.trim() == "model" && !section.is_empty() && section != "*" {
                out.push(Model { name: section.clone(), path: v.trim().to_string(), served: true });
            }
        }
    }
    if let Ok(dir) = fs::read_dir(home.join("lab/models")) {
        let mut files: Vec<_> = dir.flatten().map(|e| e.path()).collect();
        files.sort();
        for p in files {
            if p.extension().is_some_and(|e| e == "gguf") {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
                out.push(Model { name, path: p.to_string_lossy().to_string(), served: false });
            }
        }
    }
    out
}

pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                any = true;
            }
            None if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            None => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn server_command(spec: &Spec) -> String {
    let args = split_args(&spec.args);
    let mut n = 256;
    let mut reps = 3;
    let mut prompt = String::from("Hello");
    let mut i = 0;
    while i < args.len() {
        let next = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "-n" => n = next.parse().unwrap_or(n),
            "-r" => reps = next.parse().unwrap_or(reps),
            "-p" => prompt = next,
            _ => {}
        }
        i += 2;
    }
    let body = serde_json::json!({
        "model": spec.model.name,
        "messages": [{ "role": "user", "content": prompt }],
        "max_tokens": n,
        "cache_prompt": false,
    });
    format!(
        "for i in $(seq {reps}); do curl -s http://127.0.0.1:8080/v1/chat/completions -H 'Content-Type: application/json' -d {}; echo; done",
        quote(&body.to_string())
    )
}

const HEADROOM_KIB: u64 = 4 * 1024 * 1024;
pub const EXPLAIN_TG: u32 = 64;
pub const EXPLAIN_PP: u32 = 512;
pub const EXPLAIN_DEPTH: u32 = 4096;
const CPU_SHORT: u32 = 16;
const CPU_LONG: u32 = 144;

pub fn command(spec: &Spec) -> String {
    match spec.kind {
        Kind::Bench => format!("llama-bench -m {} {} -o jsonl", quote(&spec.model.path), spec.args),
        Kind::Batched => format!(
            "llama-batched-bench -m {} {} --output-format jsonl",
            quote(&spec.model.path),
            spec.args
        ),
        Kind::Server => server_command(spec),
        Kind::Explain => explain_command(spec),
        Kind::Sanity => sanity_command(spec),
    }
}

const SANITY_PROMPT: &str = "Explain how a hash map handles collisions, with a short C example.";

fn sanity_command(spec: &Spec) -> String {
    format!(
        "llama-completion -m {} {} -p {} -n 64 --temp 0 -s 1 -no-cnv --no-display-prompt --simple-io < /dev/null > output.txt",
        quote(&spec.model.path),
        spec.args,
        quote(SANITY_PROMPT)
    )
}

pub fn output(id: i64) -> Option<String> {
    fs::read_to_string(job_dir(id).join("output.txt")).ok().filter(|s| !s.is_empty())
}

fn explain_command(spec: &Spec) -> String {
    let bench = format!("llama-bench -m {} {} -p 0 -o jsonl", quote(&spec.model.path), spec.args);
    let perf = "GGML_VK_PERF_LOGGER=1";
    let nofusion = "GGML_VK_DISABLE_FUSION=1";
    [
        format!("{bench} -p {EXPLAIN_PP} -n {EXPLAIN_TG} -r 3 -d 0,{EXPLAIN_DEPTH}"),
        format!("{nofusion} {bench} -n {EXPLAIN_TG} -r 3 > nofusion.jsonl"),
        format!("{perf} {bench} -n 2 -r 1 > /dev/null 2> perf.txt"),
        format!("{perf} {nofusion} {bench} -n 2 -r 1 > /dev/null 2> perf-nofusion.txt"),
        "times > cpu0.txt".into(),
        format!("{bench} -n {CPU_SHORT} -r 3 > /dev/null"),
        "times > cpu1.txt".into(),
        format!("{bench} -n {CPU_LONG} -r 3 > /dev/null"),
        "times > cpu2.txt".into(),
        sanity_command(spec),
    ]
    .join(" && ")
}

fn need_kib(spec: &Spec) -> Option<u64> {
    if spec.kind == Kind::Server {
        return None;
    }
    let size = match gguf::read(&spec.model.path) {
        Ok(g) => g.tensors.iter().map(|t| t.size).sum(),
        Err(_) => fs::metadata(&spec.model.path).ok()?.len(),
    };
    Some(size / 1024 + HEADROOM_KIB)
}

fn script(dir: &Path, spec: &Spec) -> String {
    let mut s = format!("cd {}\necho $$ > pid\nprev=''\n", quote(&dir.to_string_lossy()));
    s += "( while kill -0 $$ 2>/dev/null; do awk '/^(MemAvailable|SwapFree):/ {printf \"%s \", $2} END {print \"\"}' /proc/meminfo >> mem.txt; sleep 1; done ) &\n";
    if spec.free {
        s += "if allam status 2>/dev/null | grep -q '\"model_state\":\"loaded\"'; then\n";
        s += "  prev=$(allam status | sed -n 's/.*\"model\":\"\\([^\"]*\\)\".*/\\1/p')\n";
        s += "  echo \"workbench: unloading $prev\" >> log\n";
        s += "  allam unload >> log 2>&1\n";
        s += "  while allam status | grep -q '\"model_state\":\"\\(loaded\\|unloading\\)\"'; do sleep 1; done\n";
        s += "fi\n";
    }
    let run = format!("{{ {}; }} > out.jsonl 2>> log\necho $? > exit\n", command(spec));
    match need_kib(spec) {
        Some(need) => {
            s += &format!("avail=$(awk '/MemAvailable/ {{print $2}}' /proc/meminfo)\nif [ \"$avail\" -lt {need} ]; then\n");
            s += &format!(
                "  echo \"workbench: not enough memory, need {} GiB, available $((avail / 1048576)) GiB\" >> log\n  echo 1 > exit\nelse\n",
                need / 1048576
            );
            s += &run;
            s += "fi\n";
        }
        None => s += &run,
    }
    if spec.free {
        s += "if [ -n \"$prev\" ]; then echo \"workbench: loading $prev\" >> log; allam load \"$prev\" >> log 2>&1; fi\n";
    }
    s
}

pub fn start(db: &Db, spec: &Spec) -> std::io::Result<i64> {
    let cmd = command(spec);
    let id = db
        .add_run(spec.kind.name(), &spec.label, &spec.model.name, &cmd, &fingerprint(spec.kind))
        .map_err(std::io::Error::other)?;
    let dir = job_dir(id);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("run.sh"), script(&dir, spec))?;
    if spec.kind == Kind::Explain {
        let active = gguf::read(&spec.model.path)
            .map(|g| format!("{} {} {}", gguf::active_bytes(&g), gguf::active_params(&g), gguf::batch_bytes(&g)))
            .unwrap_or_default();
        fs::write(dir.join("active"), active)?;
    }
    Command::new("sh")
        .arg(dir.join("run.sh"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok(id)
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::var("PATH").ok()?.split(':').map(|d| Path::new(d).join(name)).find(|p| p.exists())
}

fn store_name(path: &Path) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    let entry = real.strip_prefix("/nix/store").ok()?.components().next()?.as_os_str().to_string_lossy().to_string();
    let (hash, name) = entry.split_once('-')?;
    Some(format!("{name} ({})", &hash[..8.min(hash.len())]))
}

pub fn fingerprint(kind: Kind) -> String {
    let mut out = Vec::new();
    if let Some(name) = which("llama-bench").and_then(|p| store_name(&p)) {
        out.push(format!("llama.cpp={name}"));
    }
    let icd = fs::read_to_string("/run/opengl-driver/share/vulkan/icd.d/asahi_icd.aarch64.json").unwrap_or_default();
    if let Some(lib) = icd.split('"').find(|s| s.starts_with("/nix/store/")) {
        if let Some(name) = store_name(Path::new(lib)) {
            out.push(format!("mesa={name}"));
        }
    }
    if let Ok(k) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        out.push(format!("kernel={}", k.trim()));
    }
    let mut vars: Vec<String> = std::env::vars()
        .filter(|(k, _)| ["GGML_", "LLAMA_", "HK_"].iter().any(|p| k.starts_with(p)))
        .map(|(k, v)| format!("env {k}={v}"))
        .collect();
    vars.sort();
    out.extend(vars);
    if kind == Kind::Server {
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let conf = fs::read_to_string(home.join(".config/allam/allam.conf")).unwrap_or_default();
        for line in conf.lines() {
            if let Some(v) = line.trim().strip_prefix("env").map(str::trim).and_then(|s| s.strip_prefix('=')) {
                out.push(format!("allam {}", v.trim()));
            }
        }
    }
    out.join("\n")
}

pub fn health(id: i64, ms: &[Measure]) -> Vec<String> {
    let mut out = Vec::new();
    let mem = fs::read_to_string(job_dir(id).join("mem.txt")).unwrap_or_default();
    let rows: Vec<(f64, f64)> = mem
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace().filter_map(|v| v.parse::<f64>().ok());
            Some((it.next()? / 1048576.0, it.next()? / 1048576.0))
        })
        .collect();
    if let Some(first) = rows.first() {
        let grew = rows.iter().map(|r| first.1 - r.1).fold(0.0, f64::max);
        if grew > 0.25 {
            out.push(format!("swap grew by {grew:.1} GiB during the run, so numbers may be too slow"));
        }
        let low = rows.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        if low < 1.0 {
            out.push(format!("memory nearly full during the run, {low:.1} GiB free at the low point"));
        }
    }
    for m in ms.iter().filter(|m| m.tps > 0.0) {
        if m.stddev / m.tps > 0.05 {
            out.push(format!("{} varies ±{:.0} % between repetitions", m.test, m.stddev / m.tps * 100.0));
        }
        let raw: Value = serde_json::from_str(&m.raw).unwrap_or_default();
        let samples: Vec<f64> = raw["samples_ts"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        if let (true, Some(first), Some(last)) = (samples.len() >= 3, samples.first(), samples.last()) {
            if *last < first * 0.95 {
                out.push(format!("{} slowed down over the run, {first:.1} to {last:.1} t/s: heat or background load", m.test));
            }
        }
    }
    out
}

pub fn env_diff(
a: &str, b: &str) -> Vec<String> {
    let parse = |s: &str| -> Vec<(String, String)> {
        s.lines().map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())).unwrap_or((l.to_string(), String::new()))).collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    let mut keys: Vec<String> = pa.iter().chain(&pb).map(|(k, _)| k.clone()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| pa.iter().find(|(x, _)| x == k).map(|p| &p.1) != pb.iter().find(|(x, _)| x == k).map(|p| &p.1))
        .collect()
}

fn alive(dir: &Path) -> bool {

    match fs::read_to_string(dir.join("pid")) {
        Ok(pid) => Path::new("/proc").join(pid.trim()).exists(),
        Err(_) => true,
    }
}

pub fn stop(id: i64) {
    if let Ok(pid) = fs::read_to_string(job_dir(id).join("pid")) {
        let _ = Command::new("kill").arg("--").arg(format!("-{}", pid.trim())).status();
    }
}

pub fn poll(db: &Db) -> bool {
    let Ok(runs) = db.runs() else { return false };
    let mut changed = false;
    for run in runs.iter().filter(|r| r.status == "running") {
        let dir = job_dir(run.id);
        let exit = fs::read_to_string(dir.join("exit")).ok();
        if exit.is_none() && alive(&dir) {
            continue;
        }
        let ok = exit.as_deref().map(str::trim) == Some("0");
        let measures = Kind::from_name(&run.kind).map(|k| parse(k, &dir)).unwrap_or_default();
        for m in &measures {
            let _ = db.add_measure(run.id, m);
        }
        let status = if ok && !measures.is_empty() { "done" } else { "failed" };
        let _ = db.set_status(run.id, status);
        changed = true;
    }
    changed
}

pub fn parse(kind: Kind, dir: &Path) -> Vec<Measure> {
    let read = |f: &str| fs::read_to_string(dir.join(f)).unwrap_or_default();
    let out = read("out.jsonl");
    match kind {
        Kind::Bench => parse_bench(&out),
        Kind::Batched => parse_batched(&out),
        Kind::Server => parse_server(&out),
        Kind::Explain => parse_explain(&read),
        Kind::Sanity => parse_sanity(&read("log"), &read("output.txt")),
    }
}

fn dispatches(perf: &str) -> Option<f64> {
    let block = perf.rsplit("Vulkan Timings:").next().filter(|_| perf.contains("Vulkan Timings:"))?;
    let n: u64 = block
        .lines()
        .take_while(|l| !l.starts_with("Total time"))
        .filter_map(|l| l.rsplit_once(": ")?.1.split_whitespace().next()?.parse::<u64>().ok())
        .sum();
    (n > 0).then_some(n as f64)
}

fn parse_explain(read: &dyn Fn(&str) -> String) -> Vec<Measure> {
    let mut out = parse_bench(&read("out.jsonl"));
    for mut m in parse_bench(&read("nofusion.jsonl")) {
        m.test += " no fusion";
        out.push(m);
    }
    let mut fact = |test: &str, v: Option<f64>| {
        if let Some(v) = v {
            out.push(Measure { test: test.into(), tps: v, stddev: 0.0, raw: String::new() });
        }
    };
    fact("dispatches", dispatches(&read("perf.txt")));
    let cpu = |f: &str| -> Option<f64> {
        let text = read(f);
        let line = text.lines().nth(1)?;
        line.split_whitespace().map(|w| {
            let (m, s) = w.strip_suffix('s')?.split_once('m')?;
            Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
        }).sum()
    };
    if let (Some(a), Some(b), Some(c)) = (cpu("cpu0.txt"), cpu("cpu1.txt"), cpu("cpu2.txt")) {
        let per_token = ((c - b) - (b - a)) / ((CPU_LONG - CPU_SHORT) * 3) as f64 * 1000.0;
        fact("cpu ms per token", Some(per_token).filter(|v| *v > 0.0));
    }
    fact("dispatches no fusion", dispatches(&read("perf-nofusion.txt")));
    let active: Vec<f64> = read("active").split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let nth = |i: usize| active.get(i).copied().filter(|v| *v > 0.0).map(|v| v / 1e9);
    fact("active GB", nth(0));
    fact("active params B", nth(1));
    fact("batch GB", nth(2));
    out
}

fn parse_sanity(log: &str, output: &str) -> Vec<Measure> {
    let tg = log
        .lines()
        .filter(|l| l.contains(" eval time") && !l.contains("prompt eval"))
        .find_map(|l| l.split(',').nth(1)?.split_whitespace().next()?.parse::<f64>().ok());
    let mut out = Vec::new();
    if let Some(tg) = tg {
        out.push(Measure { test: "tg".into(), tps: tg, stddev: 0.0, raw: String::new() });
    }
    if !output.is_empty() {
        out.push(Measure { test: "output chars".into(), tps: output.chars().count() as f64, stddev: 0.0, raw: String::new() });
    }
    out
}

fn lines(out: &str) -> Vec<Value> {
    out.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn int(v: &Value, k: &str) -> i64 {
    v[k].as_i64().unwrap_or(0)
}

fn num(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

const SWEEP_KEYS: [(&str, &str); 7] = [
    ("flash_attn", "fa"),
    ("n_ubatch", "ub"),
    ("n_batch", "b"),
    ("type_k", "ctk"),
    ("type_v", "ctv"),
    ("n_threads", "t"),
    ("n_gpu_layers", "ngl"),
];

pub fn parse_bench(out: &str) -> Vec<Measure> {
    let rows = lines(out);
    let varying: Vec<_> = SWEEP_KEYS
        .iter()
        .filter(|(k, _)| rows.iter().any(|r| r[*k] != rows[0][*k]))
        .collect();
    rows.iter()
        .map(|r| {
            let (p, n, d) = (int(r, "n_prompt"), int(r, "n_gen"), int(r, "n_depth"));
            let mut test = match (p > 0, n > 0) {
                (true, true) => format!("pp{p}+tg{n}"),
                (true, false) => format!("pp{p}"),
                _ => format!("tg{n}"),
            };
            if d > 0 {
                test += &format!(" @d{d}");
            }
            for (k, short) in &varying {
                let v = match &r[*k] {
                    Value::String(s) => s.clone(),
                    v => v.to_string(),
                };
                test += &format!(" {short}={v}");
            }
            Measure { test, tps: num(r, "avg_ts"), stddev: num(r, "stddev_ts"), raw: r.to_string() }
        })
        .collect()
}

pub fn parse_batched(out: &str) -> Vec<Measure> {
    lines(out)
        .iter()
        .filter(|r| r.get("pl").is_some())
        .map(|r| {
            let (pp, tg, pl) = (int(r, "pp"), int(r, "tg"), int(r, "pl"));
            Measure {
                test: format!("B{pl} pp{pp} tg{tg}"),
                tps: num(r, "speed_tg"),
                stddev: 0.0,
                raw: r.to_string(),
            }
        })
        .collect()
}

fn median_sd(v: &mut Vec<f64>) -> (f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let med = v[v.len() / 2];
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64;
    (med, var.sqrt())
}

pub fn parse_server(out: &str) -> Vec<Measure> {
    let rows: Vec<Value> = lines(out).into_iter().filter(|r| r.get("timings").is_some()).collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let pick = |k: &str| rows.iter().map(|r| num(&r["timings"], k)).collect::<Vec<_>>();
    let (tg, tg_sd) = median_sd(&mut pick("predicted_per_second"));
    let (pp, pp_sd) = median_sd(&mut pick("prompt_per_second"));
    let raw = serde_json::to_string(&rows.iter().map(|r| &r["timings"]).collect::<Vec<_>>()).unwrap_or_default();
    let mut out = vec![
        Measure { test: "tg".into(), tps: tg, stddev: tg_sd, raw: raw.clone() },
        Measure { test: "pp".into(), tps: pp, stddev: pp_sd, raw: raw.clone() },
    ];
    let drafted: f64 = pick("draft_n").iter().sum();
    if drafted > 0.0 {
        let accepted: f64 = pick("draft_n_accepted").iter().sum();
        out.push(Measure { test: "draft accept %".into(), tps: accepted / drafted * 100.0, stddev: 0.0, raw });
    }
    out
}
