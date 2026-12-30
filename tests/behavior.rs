use relay_core::{
    agent::AIAgent,
    allowance::{headers::*, *},
    auth::{Action, Role, Session},
    dev::*,
    multi_agent::MultiAgentOrchestrator,
    observability::Thresholds,
    providers::{stream::Fragments, *},
    tools::ToolRegistry,
    users::ProviderCredentialService,
};
use serde_json::{json, Value};
#[test]
fn anthropic_api_headers_are_not_subscription_metrics() {
    let map = [
        (
            "anthropic-ratelimit-input-tokens-limit".into(),
            "4000".into(),
        ),
        (
            "Anthropic-RateLimit-Input-Tokens-Remaining".into(),
            "1000".into(),
        ),
        (
            "anthropic-ratelimit-input-tokens-reset".into(),
            "2030-01-01T00:00:00Z".into(),
        ),
    ]
    .into();
    let o = parse(Provider::Anthropic, 200, &map, &Value::Null, 10);
    assert_eq!(o.windows[0].metric, Metric::Tokens);
    assert_eq!(o.windows[0].percent_used, 75.);
    assert_eq!(o.windows[0].reset_at, Some(1893456000));
}
#[tokio::test]
async fn no_manual_offer_for_known_blocked_route() {
    let mut r = make_router(vec![limited()]);
    r.book.block(scope(1), now() + 45);
    assert!(matches!(
        r.call_llm(1, &[json!({"role":"user","content":"ask"})], &[], None)
            .await,
        Err(Error::ToolsOnly(Some(_)))
    ));
    assert_eq!(r.transport.calls.len(), 1);
}

fn scope(u: u64) -> Scope {
    Scope {
        user: u,
        provider: Provider::Groq,
        group: 1,
    }
}
const LIMITS: [Limit; 2] = [
    Limit {
        metric: Metric::Requests,
        seconds: 60,
        max: 20,
    },
    Limit {
        metric: Metric::Tokens,
        seconds: 86400,
        max: 70,
    },
];
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hundred_competitors_all_or_nothing() {
    let book = AllowanceManager::default();
    let mut tasks = tokio::task::JoinSet::new();
    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(100));
    for _ in 0..100 {
        let b = book.clone();
        let go = barrier.clone();
        tasks.spawn(async move {
            go.wait().await;
            if let Ok(t) = b.consume_or_reject(scope(1), &LIMITS, 10, 1) {
                t.settle(Some(10));
                1
            } else {
                0
            }
        });
    }
    let mut success = 0;
    while let Some(t) = tasks.join_next().await {
        success += t.unwrap()
    }
    assert_eq!(success, 7);
    assert_eq!(book.used(scope(1), Metric::Requests, 60, 1), 7);
    assert!(book.consume_or_reject(scope(2), &LIMITS, 2, 1).is_ok());
}
#[test]
fn cancel_and_adjust() {
    let b = AllowanceManager::default();
    let u = scope(1);
    drop(b.consume_or_reject(u, &LIMITS, 60, 10).unwrap());
    assert_eq!(b.used(u, Metric::Requests, 60, 10), 0);
    let mut r = b.consume_or_reject(u, &LIMITS, 60, 10).unwrap();
    r.mark_sent();
    drop(r);
    assert_eq!(b.used(u, Metric::Tokens, 86400, 10), 60);
    b.consume_or_reject(u, &LIMITS, 10, 10)
        .unwrap()
        .settle(Some(3));
    assert_eq!(b.used(u, Metric::Tokens, 86400, 10), 63);
    assert_eq!(b.used(u, Metric::Requests, 60, 60), 0);
}
#[test]
fn late_completion_does_not_change_next_window() {
    let b = AllowanceManager::default();
    let u = scope(1);
    let r = b.consume_or_reject(u, &LIMITS, 60, 10).unwrap();
    b.consume_or_reject(u, &LIMITS, 15, 86401)
        .unwrap()
        .settle(Some(10));
    r.settle(Some(1));
    assert_eq!(b.used(u, Metric::Tokens, 86400, 86401), 10);
}
#[test]
fn inputs_are_validated() {
    let b = AllowanceManager::default();
    for bad in [
        vec![],
        vec![LIMITS[0], LIMITS[0]],
        vec![Limit {
            seconds: 0,
            ..LIMITS[0]
        }],
    ] {
        assert!(matches!(
            b.consume_or_reject(scope(1), &bad, 4, 0),
            Err(Denial::Invalid)
        ))
    }
    assert!(matches!(
        b.consume_or_reject(scope(1), &LIMITS, 80, 0),
        Err(Denial::TooLarge)
    ));
}
#[test]
fn provider_fixtures() {
    type Fixture = (Provider, u16, Headers, Value, String, Option<u64>, Vec<f64>);
    let rows: Vec<Fixture> = serde_json::from_str(include_str!("fixtures/limits.json")).unwrap();
    assert_eq!(rows.len(), 19);
    for (p, s, h, b, class, until, pct) in rows {
        let o = parse(p, s, &h, &b, 1900000000);
        assert_eq!(o.class, class, "{p:?}");
        assert_eq!(o.retry_at, until, "{p:?}");
        assert_eq!(o.windows.len(), pct.len(), "{p:?}");
        for (w, x) in o.windows.iter().zip(pct) {
            assert!((w.percent_used - x).abs() < 0.0001)
        }
        if p == Provider::Groq && s == 200 {
            assert_eq!(o.windows[0].window, Window::Daily);
            assert_eq!(o.windows[0].reset_at, Some(1900000180));
            assert_eq!(o.windows[1].reset_at, Some(1900000008))
        }
        if p == Provider::Qwen {
            assert_eq!(o.hint.as_deref(), Some("90"));
            assert!(o.local_only)
        }
        if p == Provider::Zai {
            assert_eq!(o.remaining, Some(0))
        }
    }
}
#[test]
fn invalid_percent_is_not_reported() {
    let h = [
        ("x-codex-primary-used-percent".into(), "NaN".into()),
        ("x-codex-secondary-used-percent".into(), "109".into()),
    ]
    .into();
    assert!(parse(Provider::Codex, 200, &h, &Value::Null, 10)
        .windows
        .is_empty())
}
fn make_router(replies: Vec<Reply>) -> ProviderRouter<FakeProvider> {
    ProviderRouter::new(
        FakeProvider {
            calls: vec![],
            replies: replies.into(),
        },
        vec![
            Route::new(2, Provider::Codex, "other-user"),
            Route::new(1, Provider::Deepseek, "a"),
            Route::new(1, Provider::Groq, "b"),
        ],
    )
}
fn limited() -> Reply {
    let mut r = Reply::new(429, Value::Null);
    r.headers.insert("Retry-After".into(), "300".into());
    r
}
#[tokio::test]
async fn manual_fallback_sends_nothing_to_second() {
    let mut r = make_router(vec![limited(), answer("unexpected")]);
    assert!(matches!(
        r.call_llm(1, &[json!({"role":"user","content":"ask"})], &[], None)
            .await,
        Err(Error::Suggest {
            alternate: Provider::Groq,
            ..
        })
    ));
    assert_eq!(r.transport.calls.len(), 1);
    assert_eq!(
        r.call_llm(
            1,
            &[json!({"role":"user","content":"ask"})],
            &[],
            Some(Provider::Codex)
        )
        .await,
        Err(Error::NoRoute)
    );
}
#[tokio::test]
async fn auto_fallback_notifies_and_blocks_primary() {
    let mut r = make_router(vec![limited(), answer("ok"), answer("ok2")]);
    r.policy.auto = true;
    for _ in 0..2 {
        assert_eq!(
            r.call_llm(1, &[json!({"role":"user","content":"ask"})], &[], None)
                .await
                .unwrap()
                .0,
            Provider::Groq
        )
    }
    assert_eq!(r.transport.calls.len(), 3);
    assert_eq!(r.switches.len(), 2);
}
#[tokio::test]
async fn all_limited_tools_only() {
    let mut r = make_router(vec![limited(), limited()]);
    r.policy.auto = true;
    assert!(matches!(
        r.call_llm(1, &[json!({"role":"user","content":"ask"})], &[], None)
            .await,
        Err(Error::ToolsOnly(Some(_)))
    ))
}
#[tokio::test]
async fn terminal_errors_do_not_retry() {
    for status in [400, 401, 402, 403, 404, 422] {
        let mut r = make_router(vec![Reply::new(status, Value::Null)]);
        r.policy.auto = true;
        assert_eq!(
            r.call_llm(1, &[json!({"role":"user","content":"ask"})], &[], None)
                .await,
            Err(Error::Rejected(status))
        );
        assert_eq!(r.transport.calls.len(), 1)
    }
}
#[tokio::test(start_paused = true)]
async fn retries_make_new_reservations() {
    let mut r = make_router(vec![Reply::new(503, Value::Null), answer("ok")]);
    r.call_llm(1, &[json!({"role":"user","content":"ask"})], &[], None)
        .await
        .unwrap();
    assert_eq!(
        r.book
            .used(r.routes[1].scope, Metric::Requests, 86400, now()),
        2
    )
}
#[test]
fn circuit_has_one_probe() {
    let mut b = Breaker::default();
    for i in 0..20 {
        b.enter(1).unwrap();
        b.record(i % 2 == 0, 1)
    }
    assert_eq!(b.enter(45), Err(61));
    b.enter(61).unwrap();
    assert!(b.enter(61).is_err());
    b.record(false, 61);
    b.enter(62).unwrap()
}
#[test]
fn stream_interleaves_two_indices() {
    let mut f = Fragments::default();
    f.delta(1, "b", "read_file", r#"{"path":"#).unwrap();
    f.delta(0, "a", "other", "{}").unwrap();
    f.delta(1, "", "", r#""a.md"}"#).unwrap();
    let calls = f.finish("tool_use").unwrap();
    assert_eq!(calls[1].2["path"], "a.md");
    let mut bad = Fragments::default();
    bad.delta(0, "1", "a", "{}").unwrap();
    assert!(bad.finish("length").is_err())
}
#[tokio::test]
async fn tool_loop() {
    let t = Reply::new(
        200,
        json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[{"id":"test","function":{"name":"write_file","arguments":r#"{"path":"src/lib.rs","content":"v2"}"#}}]}}]}),
    );
    let mut a = AIAgent {
        router: make_router(vec![t, answer("ok")]),
        tools: ToolRegistry::new(1, true),
        max_steps: 3,
    };
    assert_eq!(a.chat(1, "edit").await.unwrap(), "ok");
    let out = a
        .tools
        .execute(1, "read_file", &json!({"path":"src/lib.rs"}))
        .unwrap();
    assert_eq!(out["content"], "v2");
    assert_eq!(out["provenance"], "tool_output");
}
#[test]
fn untrusted_paths_and_tools() {
    let mut t = ToolRegistry::new(1, false);
    for path in ["../key", "/etc/passwd", "C:\\temp", "a/.git/config", ".env"] {
        assert_eq!(
            t.execute(1, "read_file", &json!({"path":path})),
            Err(Error::Denied)
        )
    }
    assert_eq!(
        t.execute(2, "read_file", &json!({"path":"README.md"})),
        Err(Error::Denied)
    );
    assert_eq!(
        t.execute(1, "write_file", &json!({"path":"README.md","content":"a"})),
        Err(Error::Denied)
    );
}
#[test]
fn secrets_are_bound_to_identity() {
    let svc = ProviderCredentialService::new(&[7; 32], 1).unwrap();
    let mut x = svc.seal(scope(1), 8, b"test").unwrap();
    let y = svc.seal(scope(1), 8, b"test").unwrap();
    assert_ne!(x.nonce, y.nonce);
    assert_eq!(&**svc.open(scope(1), 8, &x).unwrap(), b"test");
    assert!(svc.open(scope(2), 8, &x).is_err());
    assert!(svc.open(scope(1), 9, &x).is_err());
    x.ciphertext[0] ^= 1;
    assert!(svc.open(scope(1), 8, &x).is_err())
}
#[test]
fn session_boundary() {
    let s = Session {
        user: 1,
        expires: 100,
        revoked: false,
        role: Role::Maintainer,
    };
    assert!(s.allows(1, 99, Action::RunIssue));
    assert!(!s.allows(1, 99, Action::ApproveMerge));
    assert!(!s.allows(1, 100, Action::Chat));
    assert!(!s.allows(2, 5, Action::Chat))
}
#[derive(Default)]
struct Log {
    steps: Vec<Step>,
    interrupt: Option<(Step, Outcome)>,
}
impl DevPort for Log {
    async fn perform(&mut self, _: &Task, s: &Step) -> Outcome {
        self.steps.push(s.clone());
        if self.interrupt.as_ref().is_some_and(|(k, _)| s == k) {
            return self.interrupt.take().unwrap().1;
        }
        Outcome::Ok
    }
}
fn job(run: u64) -> (Task, DevAgent<Log>) {
    (
        Task {
            user: 1,
            issue: 4,
            run,
        },
        DevAgent {
            owner: 1,
            rounds: 3,
            port: Log::default(),
        },
    )
}
#[tokio::test]
async fn dev_retry_whole_path() {
    use Step::*;
    let (t, mut a) = job(1);
    a.port.interrupt = Some((Test, Outcome::Fix));
    assert_eq!(a.run_task(&t).await, TaskResult::Ready);
    assert_eq!(
        a.port.steps,
        vec![
            Issue, Sync, Plan, Worktree, Implement, Test, Implement, Test, Clippy, Format, Review,
            Scan, RateGate, Commit, Push, EnsurePr, Comment, Checks, Feedback, Notify
        ]
    )
}
#[tokio::test]
async fn dev_fail_closed() {
    for stage in [Step::Scan, Step::RateGate, Step::Review, Step::Clippy] {
        let (t, mut a) = job(1);
        a.port.interrupt = Some((stage.clone(), Outcome::Stop));
        assert_eq!(a.run_task(&t).await, TaskResult::Blocked(stage));
        assert!(!a.port.steps.contains(&Step::Push))
    }
}
#[tokio::test]
async fn team_requires_distinct_worktrees() {
    let team = MultiAgentOrchestrator {
        owner: 1,
        parallelism: 2,
    };
    assert!(team.run_team(vec![job(1), job(1)]).await.is_err());
    let state = team.run_team(vec![job(1), job(2)]).await.unwrap();
    assert_eq!(state.completed.len(), 2);
    assert!(state.review_required)
}
#[test]
fn alerts_and_offers_deduplicated_per_user() {
    let mut a = Thresholds::default();
    assert_eq!(a.crossed(1, "a", 90, 96., 30), [80, 95]);
    assert_eq!(a.crossed(1, "a", 90, 100., 33), [100]);
    assert!(a.crossed(1, "a", 90, 100., 34).is_empty());
    let mut e = ProactiveOfferEngine::default();
    for uid in [1, 2] {
        assert_eq!(
            e.check(uid, 1, vec![Signal::Start, Signal::Start]),
            [Signal::Start]
        )
    }
}
