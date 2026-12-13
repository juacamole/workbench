use crate::{
    db::Measure,
    jobs::{EXPLAIN_DEPTH, EXPLAIN_PP, EXPLAIN_TG},
};

pub const BANDWIDTH_GBS: f64 = 310.0;
pub const PEAK_TFLOPS: f64 = 10.6;

pub struct Prompt {
    pub tps: f64,
    pub total: f64,
    pub compute: f64,
    pub bytes: Option<f64>,
    pub params_b: f64,
    pub deep_tps: Option<f64>,
}

pub struct Mtp {
    pub tps: f64,
    pub tokens_per_step: f64,
    pub drafts_per_step: f64,
    pub step_ms: f64,
    pub accept: f64,
}

pub fn mtp(server: &[Measure]) -> Option<Mtp> {
    let raw: serde_json::Value = serde_json::from_str(&server.iter().find(|m| m.test == "tg")?.raw).ok()?;
    let sum = |k: &str| raw.as_array().map(|a| a.iter().filter_map(|t| t[k].as_f64()).sum::<f64>()).unwrap_or(0.0);
    let (n, ms, drafted, accepted) = (sum("predicted_n"), sum("predicted_ms"), sum("draft_n"), sum("draft_n_accepted"));
    let steps = n - accepted;
    if drafted <= 0.0 || steps <= 0.0 || ms <= 0.0 {
        return None;
    }
    Some(Mtp {
        tps: n / ms * 1000.0,
        tokens_per_step: n / steps,
        drafts_per_step: drafted / steps,
        step_ms: ms / steps,
        accept: accepted / drafted,
    })
}

pub fn prompt(
ms: &[Measure]) -> Option<Prompt> {
    let get = |t: &str| ms.iter().find(|m| m.test == t).map(|m| m.tps).filter(|v| *v > 0.0);
    let pp = format!("pp{EXPLAIN_PP}");
    let tps = get(&pp)?;
    let params_b = get("active params B")?;
    Some(Prompt {
        tps,
        total: 1000.0 / tps,
        compute: 2.0 * params_b * 1e9 / (PEAK_TFLOPS * 1e12) * 1000.0,
        bytes: get("batch GB").map(|gb| gb / BANDWIDTH_GBS * 1000.0 / EXPLAIN_PP as f64),
        params_b,
        deep_tps: get(&format!("{pp} @d{EXPLAIN_DEPTH}")),
    })
}

pub struct Breakdown {
    pub tps: f64,
    pub total: f64,
    pub floor: f64,
    pub overhead: Option<f64>,
    pub per_dispatch_us: Option<f64>,
    pub dispatches: Option<f64>,
    pub rest: f64,
    pub context: Option<f64>,
    pub active_gb: f64,
    pub cpu: Option<f64>,
}

pub fn breakdown(ms: &[Measure]) -> Option<Breakdown> {
    let get = |t: &str| ms.iter().find(|m| m.test == t).map(|m| m.tps).filter(|v| *v > 0.0);
    let tg = format!("tg{EXPLAIN_TG}");
    let tps = get(&tg)?;
    let active_gb = get("active GB")?;
    let total = 1000.0 / tps;
    let floor = (active_gb / BANDWIDTH_GBS * 1000.0).min(total);
    let dispatches = get("dispatches");
    let per_dispatch = match (get(&format!("{tg} no fusion")), dispatches, get("dispatches no fusion")) {
        (Some(nf), Some(n), Some(nn)) if nn > n => Some((1000.0 / nf - total) / (nn - n)).filter(|c| *c > 0.0),
        _ => None,
    };
    let overhead = per_dispatch.zip(dispatches).map(|(c, n)| (c * n).min(total - floor));
    let rest = (total - floor - overhead.unwrap_or(0.0)).max(0.0);
    let context = get(&format!("{tg} @d{EXPLAIN_DEPTH}")).map(|d| 1000.0 / d - total);
    Some(Breakdown {
        tps,
        total,
        floor,
        overhead,
        per_dispatch_us: per_dispatch.map(|c| c * 1000.0),
        dispatches,
        rest,
        context,
        active_gb,
        cpu: get("cpu ms per token"),
    })
}

pub fn verdict(b: &Breakdown) -> Vec<String> {
    let overhead = b.overhead.unwrap_or(0.0);
    let mut out = vec![if b.floor >= overhead && b.floor >= b.rest {
        "Close to the hardware limit. Only fewer bytes per token help: a smaller quant or fewer active parameters."
    } else if overhead >= b.rest {
        "Dispatch overhead is the biggest part. Fewer, bigger dispatches help: op fusion, graph patches, a faster driver."
    } else {
        "Shaders run well below memory bandwidth. Faster kernels for this model's ops and quant type help. Fixed cost per token (submits, sync, CPU) also lands here."
    }
    .to_string()];
    if let Some(cpu) = b.cpu.filter(|c| *c >= 0.8 * b.total) {
        out.insert(0, format!("CPU-bound: the CPU needs {cpu:.1} of {:.1} ms per token, so the GPU waits on it. A faster graph build or fewer CPU threads help.", b.total));
    }
    if b.overhead.is_none() {
        out.push("Turning fusion off was not measurably slower, so the overhead is lost in the noise and sits inside rest.".into());
    }
    if let Some(c) = b.context.filter(|c| *c > 0.0) {
        out.push(format!(
            "At {} tokens of context, attention adds {c:.1} ms per token (+{:.0} %).",
            EXPLAIN_DEPTH,
            c / b.total * 100.0
        ));
    }
    out
}

pub struct Op {
    pub name: String,
    pub count: u64,
    pub ms: f64,
    pub bytes: Option<f64>,
}

fn bits(ty: &str) -> Option<f64> {
    Some(match ty {
        "f32" => 32.0,
        "f16" | "bf16" => 16.0,
        "q8_0" => 8.5,
        "q6_K" => 6.5625,
        "q5_0" | "q5_K" => 5.5,
        "q5_1" => 6.0,
        "q4_0" | "q4_K" | "iq4_nl" | "iq4_xs" => 4.5,
        "q4_1" => 5.0,
        "q3_K" => 3.4375,
        "q2_K" => 2.625,
        _ => return None,
    })
}

fn weight_bytes(words: &[&str]) -> Option<f64> {
    let ty = words.iter().find_map(|w| bits(w))?;
    let get = |k: &str| words.iter().find_map(|w| w.strip_prefix(k)?.parse::<f64>().ok());
    let (m, k) = (get("m=")?, get("k=")?);
    let experts = if words.iter().any(|w| w.starts_with("MUL_MAT_ID")) { get("n=")? } else { 1.0 };
    Some(m * k * experts * ty / 8.0)
}

pub fn ops(perf: &str, target_ms: f64) -> Vec<Op> {
    let Some(block) = perf.rsplit("Vulkan Timings:").next().filter(|_| perf.contains("Vulkan Timings:")) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in block.lines().take_while(|l| !l.starts_with("Total time")) {
        let Some((desc, stats)) = line.rsplit_once(": ") else { continue };
        let s: Vec<&str> = stats.split_whitespace().collect();
        let (Some(n), Some(us)) = (s.first().and_then(|v| v.parse::<u64>().ok()), s.get(2).and_then(|v| v.parse::<f64>().ok()))
        else {
            continue;
        };
        let words: Vec<&str> = desc.split_whitespace().collect();
        let name = words
            .iter()
            .filter(|w| !w.contains('='))
            .map(|w| match w.split_once('(') {
                Some((op, _)) if op.chars().all(|c| c.is_ascii_uppercase() || c == '_') => op,
                Some(_) => "",
                None => w,
            })
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>();
        let mut name = name;
        name.dedup();
        let name = name.join(" ");
        rows.push((name, n, us, weight_bytes(&words).map(|b| b * n as f64)));
    }
    let offset = rows.iter().map(|r| r.2).fold(f64::INFINITY, f64::min);
    let mut out: Vec<Op> = Vec::new();
    for (name, n, us, bytes) in rows {
        let ms = (us - offset).max(0.0) * n as f64 / 1000.0;
        match out.iter_mut().find(|o| o.name == name) {
            Some(o) => {
                o.count += n;
                o.ms += ms;
                o.bytes = o.bytes.zip(bytes).map(|(a, b)| a + b);
            }
            None => out.push(Op { name, count: n, ms, bytes }),
        }
    }
    let sum: f64 = out.iter().map(|o| o.ms).sum();
    if sum > 0.0 {
        for o in &mut out {
            o.ms *= target_ms / sum;
        }
    }
    out.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    out
}
