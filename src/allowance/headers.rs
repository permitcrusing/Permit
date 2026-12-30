use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, time::UNIX_EPOCH};

pub type Headers = BTreeMap<String, String>;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Anthropic,
    Codex,
    Deepseek,
    Groq,
    Openrouter,
    Zai,
    Qwen,
    Gemini,
    Together,
    Xai,
    Perplexity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    Minute,
    FiveHour,
    Daily,
    Weekly,
    Monthly,
    Minutes(u64),
    Unknown,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Requests,
    Tokens,
    Allowance,
}
#[derive(Debug, Clone, Serialize)]
pub struct AllowanceWindow {
    pub provider: Provider,
    pub window: Window,
    pub metric: Metric,
    pub percent_used: f64,
    pub reset_at: Option<u64>,
    pub source: &'static str,
    pub bucket: String,
}
#[derive(Debug, Default, Serialize)]
pub struct Observation {
    pub windows: Vec<AllowanceWindow>,
    pub retry_at: Option<u64>,
    pub remaining: Option<u64>,
    pub hint: Option<String>,
    pub local_only: bool,
    pub class: &'static str,
}

fn positive(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn stamp(v: &str) -> Option<u64> {
    if let Ok(n) = v.parse::<u64>() {
        return Some(if n >= 1_000_000_000_000 { n / 1000 } else { n });
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(v) {
        return dt.timestamp().try_into().ok();
    }
    Some(
        httpdate::parse_http_date(v)
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs(),
    )
}
fn delay(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let mut rest = s;
    while !rest.is_empty() {
        let idx = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let n = rest[..idx].parse::<f64>().ok()?;
        let tail = &rest[idx..];
        let (unit, m) = [
            ("ms", 0.001),
            ("s", 1.),
            ("m", 60.),
            ("h", 3600.),
            ("d", 86400.),
        ]
        .into_iter()
        .find(|(k, _)| tail.starts_with(k))?;
        total += n * m;
        rest = &tail[unit.len()..];
    }
    (total.is_finite() && total <= 31_622_400.).then_some(total.ceil() as u64)
}
fn reset(s: &str, now: u64) -> Option<u64> {
    if let Ok(delta) = s.parse::<u64>() {
        if delta < 1_000_000_000 {
            return now.checked_add(delta);
        }
    }
    stamp(s).or_else(|| now.checked_add(delay(s)?))
}
fn length(m: Option<u64>) -> Window {
    match m {
        Some(1) => Window::Minute,
        Some(300) => Window::FiveHour,
        Some(1440) => Window::Daily,
        Some(10080) => Window::Weekly,
        Some(m) if m > 0 => Window::Minutes(m),
        _ => Window::Unknown,
    }
}
fn timestamp(v: &Value) -> Option<u64> {
    stamp(v.to_string().trim_matches('"'))
}
pub fn parse(p: Provider, status: u16, headers: &Headers, body: &Value, now: u64) -> Observation {
    let h: Headers = headers
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let get = |s: &str| h.get(s).map(String::as_str);
    let num = |s: &str| get(s)?.parse::<f64>().ok().filter(|n| n.is_finite());
    let code = positive(&body["error"]["code"]).or_else(|| positive(&body["code"]));
    let mut out = Observation {
        class: match (status, p, code) {
            (401 | 403, _, _) => "invalid",
            (402, _, _) | (429, Provider::Zai, Some(1113 | 1309)) => "disabled",
            (429, Provider::Zai, Some(1305)) => "overload",
            (429, Provider::Zai, Some(1308 | 1310)) => "window",
            (429, _, _) => "limited",
            (500 | 502 | 503 | 504, _, _) => "retry",
            (200..=299, _, _) => "ok",
            _ => "fatal",
        },
        ..Default::default()
    };
    let mut push =
        |window: Window, metric: Metric, used: f64, reset_at: Option<u64>, source, bucket: &str| {
            if used.is_finite() && (0.0..=100.0).contains(&used) {
                out.windows.push(AllowanceWindow {
                    provider: p,
                    window,
                    metric,
                    percent_used: used,
                    reset_at,
                    source,
                    bucket: bucket.into(),
                })
            }
        };
    match p {
        Provider::Anthropic => {
            out.hint = get("anthropic-ratelimit-unified-status").map(str::to_owned);
            for (bucket, metric) in [
                ("requests", Metric::Requests),
                ("tokens", Metric::Tokens),
                ("input-tokens", Metric::Tokens),
                ("output-tokens", Metric::Tokens),
            ] {
                let prefix = format!("anthropic-ratelimit-{bucket}");
                if let (Some(cap), Some(left)) = (
                    num(&format!("{prefix}-limit")),
                    num(&format!("{prefix}-remaining")),
                ) {
                    if cap > 0.0 && (0.0..=cap).contains(&left) {
                        push(
                            Window::Unknown,
                            metric,
                            100.0 * (1.0 - left / cap),
                            get(&format!("{prefix}-reset")).and_then(stamp),
                            "header",
                            bucket,
                        );
                    }
                }
            }
            for (key, field, kind) in [
                ("5h", "five_hour", Window::FiveHour),
                ("7d", "seven_day", Window::Weekly),
                ("7d-sonnet", "seven_day_sonnet", Window::Weekly),
            ] {
                let prefix = format!("anthropic-ratelimit-unified-{key}");
                if let Some(n) = num(&format!("{prefix}-utilization")) {
                    push(
                        kind,
                        Metric::Allowance,
                        n * 100.,
                        get(&format!("{prefix}-reset")).and_then(stamp),
                        "header",
                        key,
                    )
                } else if let Some(n) = body[field]["utilization"].as_f64() {
                    push(
                        kind,
                        Metric::Allowance,
                        n,
                        timestamp(&body[field]["resets_at"]),
                        "import",
                        key,
                    )
                }
            }
        }
        Provider::Codex => {
            out.hint = get("x-codex-active-limit").map(str::to_owned);
            let root = body.get("result").unwrap_or(body);
            for slot in ["primary", "secondary"] {
                let k = format!("x-codex-{slot}");
                if let Some(n) = num(&format!("{k}-used-percent")) {
                    push(
                        length(get(&format!("{k}-window-minutes")).and_then(|v| v.parse().ok())),
                        Metric::Allowance,
                        n,
                        get(&format!("{k}-reset-at")).and_then(stamp),
                        "header",
                        slot,
                    );
                    continue;
                }
                let mut add = |id: &str, v: &Value| {
                    if let Some(n) = v[slot]["usedPercent"].as_f64() {
                        push(
                            length(positive(&v[slot]["windowDurationMins"])),
                            Metric::Allowance,
                            n,
                            timestamp(&v[slot]["resetsAt"]),
                            "app_server",
                            &format!("{id}/{slot}"),
                        )
                    }
                };
                if let Some(map) = root["rateLimitsByLimitId"]
                    .as_object()
                    .filter(|v| !v.is_empty())
                {
                    for (id, v) in map {
                        add(id, v)
                    }
                } else {
                    add("codex", &root["rateLimits"])
                }
            }
        }
        Provider::Zai => {
            out.remaining = get("x-ratelimit-remaining").and_then(|v| v.parse().ok());
            out.hint = code.map(|c| c.to_string())
        }
        Provider::Qwen => out.hint = get("x-dashscope-wait-timeout").map(str::to_owned),
        Provider::Gemini => {}
        _ => {
            if p == Provider::Openrouter {
                out.hint = body
                    .pointer("/error/metadata/limit_source")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }
            for (label, metric, groq) in [
                ("requests", Metric::Requests, Window::Daily),
                ("tokens", Metric::Tokens, Window::Minute),
            ] {
                if let (Some(limit), Some(left)) = (
                    num(&format!("x-ratelimit-limit-{label}")),
                    num(&format!("x-ratelimit-remaining-{label}")),
                ) {
                    if limit > 0. && (0.0..=limit).contains(&left) {
                        push(
                            if p == Provider::Groq {
                                groq
                            } else {
                                Window::Unknown
                            },
                            metric,
                            100. * (1. - left / limit),
                            get(&format!("x-ratelimit-reset-{label}")).and_then(|v| reset(v, now)),
                            "header",
                            label,
                        )
                    }
                }
            }
        }
    }
    out.local_only = out.windows.is_empty();
    if matches!(out.class, "limited" | "window" | "overload" | "retry") {
        out.retry_at = get("retry-after")
            .and_then(|s| {
                s.parse::<u64>()
                    .ok()
                    .and_then(|n| now.checked_add(n))
                    .or_else(|| stamp(s))
            })
            .filter(|t| *t >= now)
            .or_else(|| {
                get("x-ratelimit-reset")
                    .and_then(|s| reset(s, now))
                    .filter(|t| *t > now)
            })
            .or_else(|| {
                ["/error/resets_at", "/resets_at", "/error/reset", "/reset"]
                    .iter()
                    .filter_map(|path| body.pointer(path))
                    .filter_map(timestamp)
                    .find(|t| *t > now)
            })
            .or_else(|| {
                out.windows
                    .iter()
                    .filter(|w| w.percent_used >= 100.)
                    .filter_map(|w| w.reset_at)
                    .filter(|t| *t > now)
                    .max()
            });
    }
    out
}
