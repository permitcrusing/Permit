pub mod headers;
use crate::UserId;
use headers::{Metric, Provider};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy)]
pub struct Limit {
    pub metric: Metric,
    pub seconds: u64,
    pub max: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scope {
    pub user: UserId,
    pub provider: Provider,
    pub group: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    scope: Scope,
    metric: Metric,
    seconds: u64,
    end: u64,
}
#[derive(Default)]
struct State {
    usage: HashMap<Key, u64>,
    blocked: HashMap<Scope, u64>,
}
#[derive(Clone, Default)]
pub struct AllowanceManager(Arc<Mutex<State>>);
#[derive(Debug, PartialEq, Eq)]
pub enum Denial {
    Invalid,
    Until(u64),
    TooLarge,
}
pub struct Reservation {
    book: AllowanceManager,
    rows: Vec<(Key, u64)>,
    sent: bool,
}
impl AllowanceManager {
    pub fn snapshot(&self, user: UserId, t: u64) -> Vec<(Provider, u64, u64, u64)> {
        let s = self.0.lock().unwrap();
        let mut rows: Vec<_> = s
            .usage
            .iter()
            .filter(|(k, _)| k.scope.user == user && k.metric == Metric::Requests && k.end > t)
            .map(|(k, n)| (k.scope.provider, k.seconds, k.end, *n))
            .collect();
        rows.extend(
            s.blocked
                .iter()
                .filter(|(k, end)| k.user == user && **end > t)
                .map(|(k, end)| (k.provider, 0, *end, 0)),
        );
        rows
    }
    pub fn restore(&self, scope: Scope, seconds: u64, end: u64, n: u64) {
        if seconds == 0 {
            self.block(scope, end);
            return;
        }
        self.0.lock().unwrap().usage.insert(
            Key {
                scope,
                metric: Metric::Requests,
                seconds,
                end,
            },
            n,
        );
    }
    pub fn blocked_until(&self, scope: Scope, t: u64) -> Option<u64> {
        self.0
            .lock()
            .unwrap()
            .blocked
            .get(&scope)
            .copied()
            .filter(|v| *v > t)
    }
    pub fn block(&self, scope: Scope, until: u64) {
        let mut s = self.0.lock().unwrap();
        let end = s.blocked.entry(scope).or_default();
        *end = (*end).max(until);
    }
    // Fixed UTC buckets for the single-process reference. Calendar windows use the Lua adapter.
    pub fn consume_or_reject(
        &self,
        scope: Scope,
        limits: &[Limit],
        tokens: u64,
        now: u64,
    ) -> Result<Reservation, Denial> {
        if scope.user == 0 || limits.is_empty() {
            return Err(Denial::Invalid);
        }
        let mut state = self.0.lock().unwrap();
        state.usage.retain(|k, _| k.end > now);
        state.blocked.retain(|_, t| *t > now);
        if let Some(t) = state.blocked.get(&scope) {
            return Err(Denial::Until(*t));
        }
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for l in limits {
            if l.seconds == 0 || l.max == 0 || !seen.insert((l.metric, l.seconds)) {
                return Err(Denial::Invalid);
            }
            let amount = match l.metric {
                Metric::Requests => 1,
                Metric::Tokens if tokens != 0 => tokens,
                _ => return Err(Denial::Invalid),
            };
            if amount > l.max {
                return Err(Denial::TooLarge);
            }
            let end = now
                .checked_add(l.seconds - now % l.seconds)
                .ok_or(Denial::Invalid)?;
            let k = Key {
                scope,
                metric: l.metric,
                seconds: l.seconds,
                end,
            };
            if state.usage.get(&k).copied().unwrap_or(0) > l.max - amount {
                return Err(Denial::Until(end));
            }
            rows.push((k, amount));
        }
        for (k, n) in &rows {
            *state.usage.entry(*k).or_default() += n
        }
        Ok(Reservation {
            book: self.clone(),
            rows,
            sent: false,
        })
    }
    pub fn used(&self, scope: Scope, metric: Metric, seconds: u64, now: u64) -> u64 {
        self.0
            .lock()
            .unwrap()
            .usage
            .iter()
            .find(|(k, _)| {
                k.scope == scope && k.metric == metric && k.seconds == seconds && k.end > now
            })
            .map_or(0, |(_, n)| *n)
    }
}
impl Reservation {
    pub fn mark_sent(&mut self) {
        self.sent = true
    }
    pub fn settle(mut self, actual_tokens: Option<u64>) {
        self.sent = true;
        self.adjust(actual_tokens);
    }
    fn adjust(&mut self, actual: Option<u64>) {
        let mut s = self.book.0.lock().unwrap();
        for (k, amount) in self.rows.drain(..) {
            let keep = if !self.sent {
                0
            } else if k.metric == Metric::Tokens {
                actual.unwrap_or(amount)
            } else {
                amount
            };
            if let Some(v) = s.usage.get_mut(&k) {
                *v = v.saturating_sub(amount).saturating_add(keep)
            }
        }
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.adjust(None)
    }
}
