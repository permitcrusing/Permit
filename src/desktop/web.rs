use super::*;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, StreamBody};
use hyper::{
    body::{Frame, Incoming},
    server::conn::http1,
    service::service_fn,
    Request, Response,
};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use tokio_stream::{wrappers::UnboundedReceiverStream, StreamExt};
pub type Web = Response<UnsyncBoxBody<Bytes, Infallible>>;
pub fn response(status: u16, mime: &str, data: impl Into<Bytes>) -> Web {
    Response::builder()
        .status(status)
        .header("content-type", mime)
        .body(Full::new(data.into()).boxed_unsync())
        .unwrap()
}
fn json_response(status: u16, value: Value) -> Web {
    response(status, "application/json; charset=utf-8", value.to_string())
}
fn obj<T: serde::de::DeserializeOwned>(data: &[u8]) -> Api<T> {
    serde_json::from_slice(data).map_err(|_| bad())
}
fn stream(app: Arc<App>, uid: u64, chat: chat::Chat) -> Web {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        let run = async {
            let w = app.workspace(uid)?;
            let mut w = w
                .try_lock()
                .map_err(|_| fault(409, "Уже идёт запрос. Дождись ответа или нажми «Стоп»."))?;
            app.chat(uid, &mut w, chat, tx.clone()).await
        };
        if let Err(e) = run.await {
            let _ = tx.send(json!({"event":"error","status":e.status,"message":e.msg}));
        }
    });
    let body = UnboundedReceiverStream::new(rx).map(|v| {
        let event = v["event"].as_str().unwrap_or("message");
        Ok::<_, Infallible>(Frame::data(Bytes::from(format!(
            "event: {event}\ndata: {v}\n\n"
        ))))
    });
    Response::builder()
        .header("content-type", "text/event-stream; charset=utf-8")
        .header("x-accel-buffering", "no")
        .body(StreamBody::new(body).boxed_unsync())
        .unwrap()
}
async fn route(app: Arc<App>, req: Request<Incoming>) -> Api<Web> {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path();
    let method = parts.method.as_str();
    let h = &parts.headers;
    if h.get("host").and_then(|v| v.to_str().ok()) != app.origin.strip_prefix("http://")
        || h.get("origin")
            .is_some_and(|v| v.as_bytes() != app.origin.as_bytes())
    {
        return Err(fault(403, "Неверный адрес запроса."));
    }
    if method == "GET" {
        match path {
            "/" => {
                return Ok(response(
                    200,
                    "text/html; charset=utf-8",
                    include_str!("../../ui/index.html"),
                ))
            }
            "/app.js" => {
                return Ok(response(
                    200,
                    "text/javascript; charset=utf-8",
                    include_str!("../../ui/app.js"),
                ))
            }
            "/app.css" => {
                return Ok(response(
                    200,
                    "text/css; charset=utf-8",
                    include_str!("../../ui/app.css"),
                ))
            }
            "/favicon.ico" => return Ok(response(204, "text/plain", "")),
            "/healthz" => {
                return Ok(json_response(
                    200,
                    json!({"version":env!("CARGO_PKG_VERSION"),"ok":true,"github":app.auth.github()}),
                ))
            }
            "/openapi.json" => {
                return Ok(response(
                    200,
                    "application/json",
                    include_str!("../../desktop-openapi.json"),
                ))
            }
            "/auth/github" | "/auth/github/callback" => {
                return app
                    .auth
                    .login(&app.origin, path, parts.uri.query().unwrap_or(""), h)
                    .await
            }
            _ if path.starts_with("/api/legal/") => {
                return Err(fault(501, "Документ не опубликован."))
            }
            _ => (),
        }
    }
    let logout = method == "POST" && path == "/auth/logout";
    let uid = app.auth.require(h, logout)?;
    if logout {
        let mut users = app.users.lock().unwrap();
        if users.get(&uid).is_some_and(|s| Arc::strong_count(s) == 1) {
            users.remove(&uid);
        }
        return Ok(response(204, "text/plain", ""));
    }
    let data = timeout(Duration::from_secs(8), Limited::new(body, 131072).collect())
        .await
        .map_err(|_| bad())?
        .map_err(|_| fault(413, "Запрос превышает 128 КиБ."))?
        .to_bytes();
    if (method, path) == ("POST", "/api/chat/stream") {
        return Ok(stream(app, uid, obj(&data)?));
    }
    let state = app.workspace(uid)?;
    let mut w = timeout(Duration::from_millis(250), state.lock())
        .await
        .map_err(|_| fault(409, "Дождись завершения текущего запроса."))?;
    let result = match (method, path) {
        ("GET", "/api/status") => {
            let db = app.store.lock().unwrap();
            json!({"test_mode":cfg!(feature="loopback-tests") && app.direct(HashMap::new()).is_test_transport(),"persistent":db.persistent,"project":app.dir.is_some(),"codex":!app.auth.github()&&codex::executable().is_some(),"github":app.auth.github(),"auto":db.pref(uid,"auto")?.as_deref()==Some("yes"),"version":env!("CARGO_PKG_VERSION")})
        }
        ("POST", "/api/settings") => {
            let v: Value = obj(&data)?;
            let value = v["auto"].as_bool().ok_or_else(bad)?;
            app.store
                .lock()
                .unwrap()
                .set_pref(uid, "auto", if value { "yes" } else { "no" })?;
            json!({"auto":value})
        }
        ("GET", "/api/providers") => {
            let mut values = app
                .store
                .lock()
                .unwrap()
                .list(uid)?
                .into_iter()
                .map(|p| {
                    let mut v = p.view();
                    let block = w.agent.router.book.blocked_until(p.route(uid).scope, now());
                    if block.is_some() {
                        v["status"] = json!("exhausted")
                    } else if v["status"] == "exhausted" {
                        v["status"] = json!("connected")
                    }
                    v["reset_at"] = json!(block);
                    v
                })
                .collect::<Vec<_>>();
            values.sort_by_key(|v| v["priority"].as_i64());
            json!(values)
        }
        ("POST", "/api/providers") => {
            return Ok(json_response(
                201,
                app.connect(uid, &mut w, obj(&data)?).await?,
            ))
        }
        ("PATCH" | "DELETE", p) if p.starts_with("/api/providers/") => {
            let id = p
                .trim_start_matches("/api/providers/")
                .parse()
                .map_err(|_| bad())?;
            let db = app.store.lock().unwrap();
            if method == "DELETE" {
                db.edit(uid, id, None, None, true)?;
                w.history.clear();
                w.drafts.clear();
                return Ok(response(204, "text/plain", ""));
            }
            let s: Settings = obj(&data)?;
            db.edit(uid, id, s.enabled, s.priority, false)?;
            db.profile_map(uid)?
                .into_values()
                .find(|v| v["id"] == id)
                .ok_or_else(bad)?
        }
        ("GET", "/api/quota") => app.quotas(uid, &w)?,
        ("POST", "/api/quota/refresh") => {
            if !app.auth.github()
                && app
                    .store
                    .lock()
                    .unwrap()
                    .list(uid)?
                    .iter()
                    .any(|p| p.provider == Provider::Codex && p.enabled)
            {
                let raw = codex::inspect().await?;
                let obs = parse(Provider::Codex, 200, &Default::default(), &raw, now());
                w.windows.insert(Provider::Codex, json!(obs.windows));
            }
            app.quotas(uid, &w)?
        }
        ("POST", "/api/chat/clear") => {
            w.history.clear();
            w.drafts.clear();
            json!({"cleared":true})
        }
        ("GET", "/api/project") => project::report(&project::snapshot(app.dir.as_deref())),
        ("POST", "/api/project/review") => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Decision {
                id: String,
                accept: bool,
            }
            let d: Decision = obj(&data)?;
            let draft = w
                .drafts
                .get(&d.id)
                .ok_or_else(|| fault(404, "Предложение уже обработано или устарело."))?;
            let result = if d.accept {
                let dir = app.dir.as_ref().ok_or_else(bad)?;
                let backup = project::apply(dir, draft)?;
                json!({"applied":true,"backup":backup})
            } else {
                json!({"applied":false})
            };
            w.drafts.remove(&d.id);
            result
        }
        ("GET", "/metrics") => {
            let mut metrics=format!("llm_requests_total {}\nconversation_failures_total {}\ntool_calls_total {}\nfallback_triggered_total {}\n",w.requests,w.failures,w.tool_calls,w.switches);
            for row in app
                .quotas(uid, &w)?
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v["source"] == "local")
            {
                metrics.push_str(&format!(
                    "allowance_used{{provider={},window={},source=\"local\"}} {}\n",
                    row["provider"], row["window"], row["percent_used"]
                ))
            }
            return Ok(response(
                200,
                "text/plain; version=0.0.4; charset=utf-8",
                metrics,
            ));
        }
        _ => return Err(fault(404, "Маршрут не найден.")),
    };
    Ok(json_response(200, result))
}
pub(super) async fn serve(listener: tokio::net::TcpListener, app: Arc<App>) -> Api<()> {
    let slots = Arc::new(tokio::sync::Semaphore::new(64));
    loop {
        let (sock, _) = listener
            .accept()
            .await
            .map_err(|_| fault(500, "Проблема с локальным сокетом."))?;
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let app = app.clone();
        tokio::spawn(async move {
            let _guard = permit;
            let service = service_fn(move |req| {
                let state = app.clone();
                async move {
                    let mut r = route(state, req)
                        .await
                        .unwrap_or_else(|e| json_response(e.status, json!({"message":e.msg})));
                    let h = r.headers_mut();
                    h.insert("cache-control", http::HeaderValue::from_static("no-store"));
                    h.insert(
                        "referrer-policy",
                        http::HeaderValue::from_static("no-referrer"),
                    );
                    h.insert(
                        "x-content-type-options",
                        http::HeaderValue::from_static("nosniff"),
                    );
                    h.insert("content-security-policy",http::HeaderValue::from_static("default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
                    Ok::<_, Infallible>(r)
                }
            });
            let conn = http1::Builder::new()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(Duration::from_secs(10))
                .serve_connection(TokioIo::new(sock), service);
            let _ = timeout(Duration::from_secs(900), conn).await;
        });
    }
}
