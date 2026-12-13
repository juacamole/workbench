use crate::{
    db::Measure,
    jobs::{EXPLAIN_DEPTH, EXPLAIN_TG},
};

pub const BANDWIDTH_GBS: f64 = 310.0;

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
