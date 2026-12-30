use crate::UserId;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Issue,
    Sync,
    Plan,
    Worktree,
    Implement,
    Test,
    Clippy,
    Format,
    Review,
    Scan,
    RateGate,
    Commit,
    Push,
    EnsurePr,
    Comment,
    Checks,
    Feedback,
    Notify,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Fix,
    Pending,
    Stop,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskResult {
    Ready,
    Waiting,
    Denied,
    Blocked(Step),
}
pub struct Task {
    pub user: UserId,
    pub issue: u64,
    pub run: u64,
}
impl Task {
    pub fn branch(&self) -> String {
        format!("feature/issue-{}-{}-{}", self.issue, self.user, self.run)
    }
}
pub trait DevPort {
    fn perform(
        &mut self,
        task: &Task,
        stage: &Step,
    ) -> impl std::future::Future<Output = Outcome> + Send;
}
pub struct DevAgent<P> {
    pub owner: UserId,
    pub port: P,
    pub rounds: u8,
}
impl<P: DevPort> DevAgent<P> {
    pub async fn run_task(&mut self, t: &Task) -> TaskResult {
        use Step::*;
        if self.owner == 0 || self.owner != t.user || t.issue == 0 || t.run == 0 {
            return TaskResult::Denied;
        }
        for step in [Issue, Sync, Plan, Worktree] {
            if self.port.perform(t, &step).await != Outcome::Ok {
                return TaskResult::Blocked(step);
            }
        }
        'repair: for _ in 0..self.rounds.min(5) {
            for step in [
                Implement, Test, Clippy, Format, Review, Scan, RateGate, Commit, Push, EnsurePr,
                Comment, Checks, Feedback, Notify,
            ] {
                match self.port.perform(t, &step).await {
                    Outcome::Ok => {}
                    Outcome::Fix
                        if matches!(step, Test | Clippy | Format | Review | Checks | Feedback) =>
                    {
                        continue 'repair
                    }
                    Outcome::Pending if matches!(step, Checks | Feedback) => {
                        return TaskResult::Waiting
                    }
                    _ => return TaskResult::Blocked(step),
                }
            }
            return TaskResult::Ready;
        }
        TaskResult::Blocked(Implement)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Signal {
    Start,
    Issue(u64),
    StalePr(u64),
    FailedCi(u64, String),
    Release(String),
}
#[derive(Default)]
pub struct ProactiveOfferEngine {
    seen: BTreeSet<(UserId, u64, Signal)>,
}
impl ProactiveOfferEngine {
    pub fn check(&mut self, user: UserId, repo: u64, signals: Vec<Signal>) -> Vec<Signal> {
        if user == 0 || repo == 0 {
            return vec![];
        }
        signals
            .into_iter()
            .filter(|s| self.seen.insert((user, repo, s.clone())))
            .collect()
    }
}
