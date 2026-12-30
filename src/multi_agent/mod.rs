use crate::{
    dev::{DevAgent, DevPort, Task, TaskResult},
    UserId,
};
use std::collections::HashSet;
use tokio::task::JoinSet;

#[derive(Debug)]
pub struct TeamState {
    pub completed: Vec<(String, TaskResult)>,
    pub review_required: bool,
}
pub struct MultiAgentOrchestrator {
    pub owner: UserId,
    pub parallelism: usize,
}
impl MultiAgentOrchestrator {
    // Jobs are already split by the architect. Review and merge require an external gate.
    pub async fn run_team<P: DevPort + Send + 'static>(
        &self,
        jobs: Vec<(Task, DevAgent<P>)>,
    ) -> Result<TeamState, &'static str> {
        let mut unique = HashSet::new();
        if self.owner == 0
            || self.parallelism == 0
            || jobs.is_empty()
            || jobs.len() > 32
            || jobs.iter().any(|(t, a)| {
                t.user != self.owner || a.owner != self.owner || !unique.insert(t.branch())
            })
        {
            return Err("invalid team");
        }
        let mut set = JoinSet::new();
        let mut completed = vec![];
        for (t, mut a) in jobs {
            if set.len() >= self.parallelism {
                completed.push(
                    set.join_next()
                        .await
                        .ok_or("lost task")?
                        .map_err(|_| "worker panic")?,
                )
            }
            set.spawn(async move { (t.branch(), a.run_task(&t).await) });
        }
        while let Some(done) = set.join_next().await {
            completed.push(done.map_err(|_| "worker panic")?)
        }
        Ok(TeamState {
            completed,
            review_required: true,
        })
    }
}
