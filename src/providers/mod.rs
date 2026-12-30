pub mod codec;
pub mod direct;
pub mod sse;
pub mod stream;
use crate::{
    allowance::{
        headers::{parse, Headers, Metric, Observation, Provider},
        AllowanceManager, Denial, Limit, Scope,
    },
    UserId,
};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::{sleep, timeout};
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BadInput,
    Denied,
    NoRoute,
    Suggest {
        alternate: Provider,
        reset_at: Option<u64>,
    },
    ToolsOnly(Option<u64>),
    Rejected(u16),
    Network,
    Malformed,
    TurnLimit,
}
pub struct Reply {
    pub status: u16,
    pub headers: Headers,
    pub body: Value,
}
impl Reply {
    pub fn new(status: u16, body: Value) -> Self {
        Self {
            status,
            headers: Headers::new(),
            body,
        }
    }
}
pub trait Transport {
    fn send(
        &mut self,
        scope: Scope,
        input: &Value,
    ) -> impl std::future::Future<Output = Result<Reply, Error>> + Send;
}
#[derive(Default)]
pub struct FakeProvider {
    pub replies: VecDeque<Reply>,
    pub calls: Vec<Scope>,
}
impl Transport for FakeProvider {
    async fn send(&mut self, s: Scope, _: &Value) -> Result<Reply, Error> {
        self.calls.push(s);
        self.replies.pop_front().ok_or(Error::Network)
    }
}
pub fn answer(text: &str) -> Reply {
    Reply::new(
        200,
        json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":text}}],"usage":{"total_tokens":12}}),
    )
}
#[derive(Debug, Clone)]
pub struct Route {
    pub scope: Scope,
    pub model: String,
    pub limits: Vec<Limit>,
}
impl Route {
    pub fn new(user: UserId, provider: Provider, model: impl Into<String>) -> Self {
        Self {
            scope: Scope {
                user,
                provider,
                group: 1,
            },
            model: model.into(),
            limits: vec![
                Limit {
                    metric: Metric::Requests,
                    seconds: 60,
                    max: 5,
                },
                Limit {
                    metric: Metric::Requests,
                    seconds: 86400,
                    max: 100,
                },
            ],
        }
    }
}
#[derive(Default)]
pub struct FallbackChain {
    pub auto: bool,
    pub wait_below_secs: u64,
}
#[derive(Default)]
pub struct Breaker {
    outcomes: VecDeque<bool>,
    open_until: Option<u64>,
    probe_until: Option<u64>,
}
impl Breaker {
    pub fn enter(&mut self, t: u64) -> Result<(), u64> {
        if let Some(end) = self.open_until {
            let deadline = end.max(self.probe_until.unwrap_or_default());
            if t < deadline {
                return Err(deadline);
            }
            self.probe_until = Some(t + 65);
        }
        Ok(())
    }
    pub fn record(&mut self, failed: bool, t: u64) {
        if self.probe_until.take().is_some() {
            self.open_until = failed.then_some(t + 60);
            self.outcomes.clear();
            return;
        }
        self.outcomes.push_back(failed);
        if self.outcomes.len() > 20 {
            self.outcomes.pop_front();
        }
        if self.outcomes.len() == 20 && self.outcomes.iter().filter(|v| **v).count() >= 10 {
            self.open_until = Some(t + 60)
        }
    }
}
fn jitter(attempt: usize) -> Duration {
    let mut b = [0; 4];
    let _ = SystemRandom::new().fill(&mut b);
    Duration::from_millis(u64::from(u32::from_be_bytes(b)) % ((250u64 << attempt).min(30000) + 1))
}
pub struct ProviderRouter<T> {
    pub transport: T,
    pub routes: Vec<Route>,
    pub policy: FallbackChain,
    pub book: AllowanceManager,
    pub observations: Vec<(Scope, Observation)>,
    pub switches: Vec<(UserId, Provider, Provider)>,
    breakers: HashMap<Scope, Breaker>,
}
impl<T: Transport> ProviderRouter<T> {
    pub fn new(transport: T, routes: Vec<Route>) -> Self {
        Self {
            transport,
            routes,
            policy: FallbackChain {
                auto: false,
                wait_below_secs: 3,
            },
            book: Default::default(),
            observations: vec![],
            switches: vec![],
            breakers: Default::default(),
        }
    }
    pub async fn call_llm(
        &mut self,
        user: UserId,
        messages: &[Value],
        tools: &[Value],
        preferred: Option<Provider>,
    ) -> Result<(Provider, Value), Error> {
        let mut routes: Vec<_> = self
            .routes
            .iter()
            .filter(|r| r.scope.user == user && r.scope.provider != Provider::Openrouter)
            .cloned()
            .collect();
        if let Some(p) = preferred {
            if !routes.iter().any(|r| r.scope.provider == p) {
                return Err(Error::NoRoute);
            }
            routes.sort_by_key(|r| r.scope.provider != p)
        }
        if user == 0 || routes.is_empty() {
            return Err(Error::NoRoute);
        }
        let mut earliest = None;
        let mut previous = None;
        for r in routes {
            let s = r.scope;
            let input = codec::encode(codec::Protocol::ChatCompletions, &r.model, messages, tools)?;
            let reserve = input.to_string().len() as u64 + 1024;
            let mut blocked = None;
            for i in 0..3 {
                let t = now();
                let mut ticket = match self.book.consume_or_reject(s, &r.limits, reserve, t) {
                    Ok(v) => v,
                    Err(Denial::Until(end)) => {
                        if i < 2 && end - t < self.policy.wait_below_secs {
                            sleep(Duration::from_secs(end - t)).await;
                            continue;
                        }
                        blocked = Some(end);
                        break;
                    }
                    Err(Denial::TooLarge) => break,
                    Err(Denial::Invalid) => return Err(Error::BadInput),
                };
                let breaker = self.breakers.entry(s).or_default();
                if let Some(deadline) = breaker.open_until {
                    let active = deadline.max(breaker.probe_until.unwrap_or_default());
                    if active > t {
                        blocked = Some(active);
                        break;
                    }
                }
                if let Some(prev) = previous {
                    if prev != s.provider {
                        if !self.policy.auto {
                            return Err(Error::Suggest {
                                alternate: s.provider,
                                reset_at: earliest,
                            });
                        }
                        self.switches.push((user, prev, s.provider))
                    }
                }
                previous = Some(s.provider);
                if let Err(end) = breaker.enter(t) {
                    blocked = Some(end);
                    break;
                }
                ticket.mark_sent();
                let result = timeout(
                    Duration::from_secs(if s.provider == Provider::Codex {
                        190
                    } else {
                        150
                    }),
                    self.transport.send(s, &input),
                )
                .await;
                let reply = match result {
                    Ok(Ok(reply)) => reply,
                    Ok(Err(Error::Network)) | Err(_) => {
                        breaker.record(true, now());
                        if i < 2 {
                            sleep(jitter(i)).await
                        }
                        continue;
                    }
                    Ok(Err(e)) => {
                        breaker.record(false, now());
                        return Err(e);
                    }
                };
                let t = now();
                let obs = parse(s.provider, reply.status, &reply.headers, &reply.body, t);
                let class = obs.class;
                let end = obs.retry_at;
                breaker.record(matches!(class, "retry" | "overload"), t);
                self.observations.push((s, obs));
                ticket.settle(
                    reply
                        .body
                        .pointer("/usage/total_tokens")
                        .and_then(Value::as_u64),
                );
                match class {
                    "ok" => {
                        let first = &reply.body["choices"][0];
                        if !matches!(first["finish_reason"].as_str(), Some("stop" | "tool_calls"))
                            || first["message"]["role"] != "assistant"
                        {
                            return Err(Error::Malformed);
                        }
                        if (first["finish_reason"] == "tool_calls")
                            != first["message"]["tool_calls"]
                                .as_array()
                                .is_some_and(|a| !a.is_empty())
                        {
                            return Err(Error::Malformed);
                        }
                        return Ok((s.provider, first["message"].clone()));
                    }
                    "limited" | "window" | "overload" => {
                        let until = end
                            .unwrap_or_else(|| t + 1 + (jitter(i).as_millis() as u64 / 250))
                            .max(t + 1);
                        self.book.block(s, until);
                        if i < 2 && until - t < self.policy.wait_below_secs {
                            sleep(Duration::from_secs(until - t)).await;
                            continue;
                        }
                        blocked = Some(until);
                        break;
                    }
                    "retry" => {
                        if let Some(until) = end {
                            self.book.block(s, until);
                            if until.saturating_sub(t) >= self.policy.wait_below_secs || i == 2 {
                                blocked = Some(until);
                                break;
                            }
                            sleep(Duration::from_secs(until.saturating_sub(t))).await;
                        } else if i < 2 {
                            sleep(jitter(i)).await
                        }
                    }
                    _ => return Err(Error::Rejected(reply.status)),
                }
            }
            previous = previous.or(Some(s.provider));
            earliest = earliest.into_iter().chain(blocked).min();
        }
        Err(Error::ToolsOnly(earliest))
    }
}
