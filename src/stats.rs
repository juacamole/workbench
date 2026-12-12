use std::{
    fs,
    process::Command,
    sync::mpsc::Sender,
    thread,
    time::Duration,
};

use serde_json::Value;

#[derive(Clone, Default)]
pub struct Stats {
    pub mem_total: u64,
    pub mem_available: u64,
    pub swap_used: u64,
    pub cpu: f64,
    pub allam: Option<Allam>,
}

#[derive(Clone)]
pub struct Allam {
    pub model: String,
    pub state: String,
    pub busy: bool,
}

fn meminfo() -> (u64, u64, u64) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |key: &str| {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    (get("MemTotal:"), get("MemAvailable:"), get("SwapTotal:") - get("SwapFree:"))
}

fn cpu_times() -> (u64, u64) {
    let text = fs::read_to_string("/proc/stat").unwrap_or_default();
    let nums: Vec<u64> = text
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    let idle = nums.get(3).copied().unwrap_or(0) + nums.get(4).copied().unwrap_or(0);
    (nums.iter().sum(), idle)
}

fn allam() -> Option<Allam> {
    let out = Command::new("allam").arg("status").output().ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    Some(Allam {
        model: v["model"].as_str().unwrap_or("").to_string(),
        state: v["model_state"].as_str().unwrap_or("").to_string(),
        busy: v["busy"].as_bool().unwrap_or(false),
    })
}

pub fn spawn(tx: Sender<Stats>) {
    thread::spawn(move || {
        let mut last = cpu_times();
        loop {
            thread::sleep(Duration::from_secs(1));
            let now = cpu_times();
            let total = now.0.saturating_sub(last.0).max(1);
            let idle = now.1.saturating_sub(last.1);
            last = now;
            let (mem_total, mem_available, swap_used) = meminfo();
            let stats = Stats {
                mem_total,
                mem_available,
                swap_used,
                cpu: 100.0 * (1.0 - idle as f64 / total as f64),
                allam: allam(),
            };
            if tx.send(stats).is_err() {
                break;
            }
        }
    });
}
