mod auth;
mod chat;
mod codex;
mod project;
mod store;
#[cfg(test)]
mod tests;
mod web;
use auth::Auth;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use bytes::Bytes;
use http_body_util::{Full, Limited};
use relay_core::{
    agent::AIAgent,
    allowance::{
        headers::{parse, Metric, Provider},
        AllowanceManager, Scope,
    },
    providers::{direct::Direct, now, Error, ProviderRouter, Reply, Route, Transport},
    tools::ToolRegistry,
};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::Store;
use tokio::time::timeout;
use web::{response, Web};
use zeroize::Zeroizing;
type Events = tokio::sync::mpsc::UnboundedSender<Value>;
type Api<T> = Result<T, Fault>;
#[derive(Debug)]
pub struct Fault {
    pub status: u16,
    pub msg: String,
}
fn fault(status: u16, msg: &str) -> Fault {
    Fault {
        status,
        msg: msg.into(),
    }
}
fn bad() -> Fault {
    fault(400, "Проверь поля запроса.")
}
fn random() -> String {
    let mut b = [0u8; 32];
    SystemRandom::new().fill(&mut b).expect("OS RNG");
    URL_SAFE_NO_PAD.encode(b)
}
fn provider_id(s: &str) -> Api<Provider> {
    match s {
        "deepseek" => Ok(Provider::Deepseek),
        "groq" => Ok(Provider::Groq),
        "gemini" => Ok(Provider::Gemini),
        "qwen" => Ok(Provider::Qwen),
        "zai" => Ok(Provider::Zai),
        "anthropic" => Ok(Provider::Anthropic),
        "codex" => Ok(Provider::Codex),
        _ => Err(fault(400, "Провайдер не поддерживается.")),
    }
}
fn provider_name(p: Provider) -> String {
    serde_json::to_value(p)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}
fn map_error(e: &Error) -> Fault {
    match e {
        Error::NoRoute => fault(
            409,
            "Подключи доступную модель или выбери локальную команду.",
        ),
        Error::Denied => fault(
            403,
            "Для этого действия нет доступа. Проверь права на файлы.",
        ),
        Error::Rejected(401 | 403) => fault(
            401,
            "Провайдер отклонил ключ или доступ к модели. Проверь подключение.",
        ),
        Error::Rejected(400 | 404 | 422) => fault(
            422,
            "Провайдер отклонил запрос. Проверь идентификатор модели и поддержку инструментов.",
        ),
        Error::Rejected(status) => fault(502, &format!("Провайдер вернул HTTP {status}.")),
        Error::Suggest { alternate, .. } => fault(
            409,
            &format!(
                "Эта модель временно недоступна. Передать запрос провайдеру {}?",
                provider_name(*alternate)
            ),
        ),
        Error::ToolsOnly(Some(_)) => fault(
            429,
            "Доступные окна закрыты. До сброса работают локальные команды.",
        ),
        Error::ToolsOnly(None) | Error::Network => fault(
            502,
            "Нет ответа от провайдера. Проверь сеть и доступность модели.",
        ),
        Error::Malformed => fault(
            502,
            "Не удалось получить полный ответ модели. Незаконченные действия отменены.",
        ),
        Error::TurnLimit => fault(409, "Достигнут предел шагов. Уточни задачу."),
        Error::BadInput => bad(),
    }
}
struct App {
    origin: String,
    auth: Auth,
    store: Mutex<Store>,
    users: Mutex<HashMap<u64, Arc<tokio::sync::Mutex<Workspace>>>>,
    dir: Option<std::path::PathBuf>,
}
struct Workspace {
    agent: AIAgent<Bridge>,
    history: Vec<(Provider, String, String)>,
    drafts: HashMap<String, project::Draft>,
    windows: HashMap<Provider, Value>,
    requests: u64,
    failures: u64,
    tool_calls: u64,
    switches: u64,
}
struct Bridge {
    direct: Direct,
    events: Option<Events>,
    error: Option<Fault>,
    attempts: u64,
}
impl Transport for Bridge {
    async fn send(&mut self, scope: Scope, input: &Value) -> Result<Reply, Error> {
        self.attempts += 1;
        if let Some(tx) = &self.events {
            let _ = tx.send(json!({"event":"provider","provider":scope.provider}));
        }
        if scope.provider == Provider::Codex {
            let tx = self.events.as_ref().ok_or(Error::Denied)?;
            return codex::turn(input, tx).await.map_err(|e| {
                self.error = Some(e);
                Error::Malformed
            });
        }
        self.direct.send(scope, input).await
    }
}
impl App {
    fn workspace(&self, user: u64) -> Api<Arc<tokio::sync::Mutex<Workspace>>> {
        let mut users = self.users.lock().unwrap();
        if let Some(w) = users.get(&user) {
            return Ok(w.clone());
        }
        let mut router = ProviderRouter::new(
            Bridge {
                direct: Direct::new(HashMap::new()),
                events: None,
                error: None,
                attempts: 0,
            },
            vec![],
        );
        router.book = self.store.lock().unwrap().restore(user)?;
        let w = Arc::new(tokio::sync::Mutex::new(Workspace {
            agent: AIAgent {
                router,
                tools: ToolRegistry::project(user, Default::default(), false),
                max_steps: 8,
            },
            history: vec![],
            drafts: HashMap::new(),
            windows: HashMap::new(),
            requests: 0,
            failures: 0,
            tool_calls: 0,
            switches: 0,
        }));
        users.insert(user, w.clone());
        Ok(w)
    }
    fn direct(&self, keys: HashMap<Scope, Zeroizing<String>>) -> Direct {
        let d = Direct::new(keys);
        #[cfg(feature = "loopback-tests")]
        {
            let mut d = d;
            if !self.auth.github() && std::env::var_os("RELAY_EPHEMERAL").is_some() {
                d.test_port = std::env::var("RELAY_TEST_PORT")
                    .ok()
                    .and_then(|v| v.parse().ok());
            }
            d
        }
        #[cfg(not(feature = "loopback-tests"))]
        {
            d
        }
    }
    fn quotas(&self, user: u64, w: &Workspace) -> Api<Value> {
        let db = self.store.lock().unwrap();
        let mut out = vec![];
        let t = now();
        for p in db.list(user)? {
            let route = p.route(user);
            for l in &route.limits {
                let used = w
                    .agent
                    .router
                    .book
                    .used(route.scope, Metric::Requests, l.seconds, t);
                out.push(json!({"provider":p.provider,"source":"local","window":if l.seconds==60{"minute"}else{"daily"},"percent_used":(used*100) as f64/l.max as f64,"used":used,"limit":l.max,"metric":"requests","reset_at":t+l.seconds-t%l.seconds,"blocked_until":w.agent.router.book.blocked_until(route.scope,t)}))
            }
            if let Some(rows) = w.windows.get(&p.provider).and_then(|v| v.as_array()) {
                for row in rows {
                    if row["reset_at"].as_u64().is_none_or(|end| end > t) {
                        out.push(row.clone())
                    }
                }
            }
        }
        Ok(json!(out))
    }
    async fn connect(&self, user: u64, w: &mut Workspace, mut input: Connect) -> Api<Value> {
        let p = provider_id(&input.provider)?;
        let mut key = Zeroizing::new(std::mem::take(&mut input.api_key));
        let model = input.model.trim();
        if model.is_empty()
            || model.len() > 128
            || !model
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-/:".contains(&c))
        {
            return Err(fault(400, "Укажи идентификатор модели."));
        }
        let mut state = "connected";
        let route = Route::new(user, p, model);
        let obs = if p == Provider::Codex {
            if self.auth.github() {
                return Err(fault(
                    403,
                    "Личный Codex доступен только на локальном рабочем месте.",
                ));
            }
            let data = codex::inspect().await?;
            *key = "native-session".into();
            parse(p, 200, &Default::default(), &data, now())
        } else {
            if key.len() < 4 || key.len() > 4096 || !key.bytes().all(|c| c.is_ascii_graphic()) {
                return Err(fault(400, "Проверь ключ. Убери пробелы и переносы строк."));
            }
            let mut direct = self.direct([(route.scope, key.clone())].into());
            let input = json!({"model":model,"messages":[{"role":"user","content":"Reply with OK."}],"max_tokens":16,"stream":false});
            let mut ticket = w
                .agent
                .router
                .book
                .consume_or_reject(route.scope, &route.limits, 64, now())
                .map_err(|_| fault(429, "Достигнут предел проверок. Дождись сброса окна."))?;
            ticket.mark_sent();
            let result = timeout(Duration::from_secs(25), direct.send(route.scope, &input)).await;
            ticket.settle(None);
            self.store
                .lock()
                .unwrap()
                .checkpoint(user, &w.agent.router.book)?;
            let reply = result
                .map_err(|_| {
                    fault(
                        504,
                        "Истекло время проверки модели. Подключение не сохранено.",
                    )
                })?
                .map_err(|e| map_error(&e))?;
            let obs = parse(p, reply.status, &reply.headers, &reply.body, now());
            if reply.status == 429 && obs.class != "disabled" {
                state = "exhausted";
                w.agent
                    .router
                    .book
                    .block(route.scope, obs.retry_at.unwrap_or(now() + 30));
            } else if !(200..300).contains(&reply.status) {
                return Err(map_error(&Error::Rejected(reply.status)));
            } else if reply.body["choices"][0]["message"].is_null() {
                return Err(map_error(&Error::Malformed));
            }
            obs
        };
        let mut db = self.store.lock().unwrap();
        db.checkpoint(user, &w.agent.router.book)?;
        let id = db.save(user, p, model, key.as_bytes(), state)?;
        w.windows.insert(p, json!(obs.windows));
        Ok(json!({"id":id,"provider":p,"model":model,"status":state,"mask":"••••••••"}))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    provider: String,
    model: String,
    #[serde(default)]
    api_key: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    enabled: Option<bool>,
    priority: Option<i32>,
}
pub async fn start(open: bool) -> Api<()> {
    let requested = std::env::var("RELAY_PORT").ok();
    let port = requested
        .as_deref()
        .unwrap_or("8787")
        .parse::<u16>()
        .map_err(|_| fault(400, "Некорректный RELAY_PORT."))?;
    let bind = |port| tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port));
    let listener = match bind(port).await {
        Err(_) if requested.is_none() => bind(0).await,
        other => other,
    }
    .map_err(|_| {
        fault(
            500,
            "Не удалось открыть локальный порт. Проверь RELAY_PORT.",
        )
    })?;
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let auth = Auth::init()?;
    let store = Store::open(auth.github())?;
    let url = if auth.github() {
        format!("{origin}/")
    } else {
        format!("{origin}/#{}", auth.session(1))
    };
    let dir = if auth.github() { None } else { project::root() };
    let state = Arc::new(App {
        origin,
        auth,
        store: Mutex::new(store),
        users: Mutex::new(HashMap::new()),
        dir,
    });
    println!("Relay 0.2.0 | Оставь это окно открытым. Для остановки нажми Ctrl+C.");
    println!("Личная ссылка для этого запуска. Не пересылай её другим людям.");
    println!("{url}");
    #[cfg(windows)]
    if open {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let u: Vec<u16> = url.encode_utf16().chain([0]).collect();
        // Only the loopback address constructed above may be passed to the OS.
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                u.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = open;
    web::serve(listener, state).await
}
