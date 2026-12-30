use super::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    message: String,
    provider: String,
    #[serde(default)]
    auto_fallback: bool,
    #[serde(default)]
    files: bool,
    #[serde(default)]
    edit: bool,
}
fn finished(events: &Events, status: &str, text: &str) {
    let _ =
        events.send(json!({"event":"done","text":text,"provider":status,"tools":[],"changes":[]}));
}
async fn local(app: &App, events: &Events, request: &Chat) -> Api<()> {
    let cmd = request.message.trim();
    let snapshot = project::snapshot(app.dir.as_deref());
    let msg=match cmd{
 "/check"|"/проверка"=>{
 let mut text=format!("Relay {} · сервер работает\nХранилище — {}\nПроект — {} файлов\nCodex CLI — {}\n",env!("CARGO_PKG_VERSION"),if app.store.lock().unwrap().persistent{"SQLite, защита ключей включена"}else{"оперативная память на время сеанса"},snapshot.len(),if codex::executable().is_some(){"найден, вход проверяется при подключении"}else{"не найден"});
 let book=AllowanceManager::default();
 let route=Route::new(1,Provider::Groq,"selfcheck");
 let mut tasks=tokio::task::JoinSet::new();
 for _ in 0..50{let b=book.clone();let r=route.clone();tasks.spawn(async move{match b.consume_or_reject(r.scope,&r.limits,10,1){Ok(t)=>{t.settle(None);1},Err(_)=>0}});}
 let mut n=0;while let Some(v)=tasks.join_next().await{n+=v.map_err(|_|fault(500,"Сбой параллельной проверки."))?}
 if n!=5{return Err(fault(500,"Неверная работа счётчика."))}
 text.push_str(&format!("Проверка лимита — из 50 конкурирующих попыток прошло ровно {n} при пределе 5.\nВнешние запросы не выполнялись."));text
 },
 "/files"|"/файлы"=>if snapshot.is_empty(){"Папка исходников Relay недоступна. Распакуй архив целиком и запусти Relay.exe из его папки.".into()}else{snapshot.into_keys().collect::<Vec<_>>().join("\n")},
 "/stats"|"/проект"=>{let report=project::report(&snapshot);format!("Доступно файлов — {}.\nИсходников Rust — {}.\nСтрок в выбранных файлах — {}.\nНайдено тестовых функций Rust — {}. Это подсчёт по коду, без запуска тестов.",report["files"],report["rust"],report["lines"],report["tests"])},
 s if s.starts_with("/read ")=>{
 let path=s.trim_start_matches("/read ").trim();
 snapshot.get(path).cloned().ok_or_else(||fault(404,"Файл не найден в списке разрешённых путей."))?
 },
 _=>return Err(fault(409,"Для свободного диалога нужна модель. Подключи её в панели слева. Локально доступны /check, /files, /read README.md и /stats."))
 };
    finished(events, "local", &msg);
    Ok(())
}
impl App {
    pub async fn chat(
        &self,
        user: u64,
        w: &mut Workspace,
        request: Chat,
        events: Events,
    ) -> Api<()> {
        if request.message.trim().is_empty() || request.message.len() > 32768 {
            return Err(bad());
        }
        if request.provider == "local" || request.message.trim_start().starts_with('/') {
            return local(self, &events, &request).await;
        }
        let p = provider_id(&request.provider)?;
        if (request.files || request.edit) && (self.dir.is_none() || p == Provider::Codex) {
            return Err(fault(403, "Файлы недоступны для этого подключения."));
        }
        if request.edit && !request.files {
            return Err(bad());
        }
        let before = if request.files {
            project::snapshot(self.dir.as_deref())
        } else {
            Default::default()
        };
        let mut routes = vec![];
        let mut keys = HashMap::new();
        {
            let db = self.store.lock().unwrap();
            for profile in db.list(user)?.into_iter().filter(|v| v.enabled) {
                if (profile.provider == Provider::Codex) != (p == Provider::Codex) {
                    continue;
                }
                let route = profile.route(user);
                if p != Provider::Codex {
                    keys.insert(route.scope, db.key(user, &profile)?);
                }
                routes.push(route);
            }
        }
        let history = w
            .history
            .iter()
            .rev()
            .filter(|(provider, _, _)| *provider == p)
            .take(6)
            .map(|(_, q, a)| (q.clone(), a.clone()))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>();
        let mut direct = self.direct(keys);
        direct.events = Some(events.clone());
        w.agent.tools = ToolRegistry::project(user, before.clone(), request.edit);
        let router = &mut w.agent.router;
        router.routes = routes;
        router.policy.auto = request.auto_fallback;
        router.transport = Bridge {
            direct,
            events: Some(events.clone()),
            error: None,
            attempts: 0,
        };
        router.switches.clear();
        router.observations.clear();
        let result = tokio::select! {
        biased;
        _=events.closed()=>None,
        result=w.agent.run_with_history(user,&request.message,Some(p),&history,|kind,name|{let _=events.send(json!({"event":kind,"name":name}));})=>Some(result)
        };
        let router = &mut w.agent.router;
        let native_error = router.transport.error.take();
        w.requests += router.transport.attempts;
        w.switches += router.switches.len() as u64;
        router.transport.direct = Direct::new(HashMap::new());
        router.transport.events = None;
        for (scope, obs) in router.observations.drain(..) {
            if !obs.windows.is_empty() {
                w.windows.insert(scope.provider, json!(obs.windows));
            }
        }
        self.store.lock().unwrap().checkpoint(user, &router.book)?;
        let tools = std::mem::replace(
            &mut w.agent.tools,
            ToolRegistry::project(user, Default::default(), false),
        );
        let Some(result) = result else { return Ok(()) };
        match result {
            Err(e) => {
                w.failures += 1;
                if let Error::Suggest {
                    alternate,
                    reset_at,
                } = e
                {
                    let _ = events.send(
                        json!({"event":"suggestion","alternate":alternate,"reset_at":reset_at}),
                    );
                }
                if let Error::ToolsOnly(Some(t)) = e {
                    let _ = events.send(json!({"event":"blocked","reset_at":t}));
                }
                return Err(native_error.unwrap_or_else(|| map_error(&e)));
            }
            Ok(done) => {
                let mut changes = vec![];
                if request.edit {
                    for (path, after) in tools.snapshot() {
                        if let Some(old) = before.get(path).filter(|old| *old != after) {
                            let id = random();
                            if w.drafts.len() >= 32 {
                                return Err(fault(409, "Сначала разбери отложенные изменения."));
                            }
                            w.drafts.insert(
                                id.clone(),
                                project::Draft {
                                    path: path.clone(),
                                    before: old.clone(),
                                    after: after.clone(),
                                },
                            );
                            changes.push(json!({"id":id,"path":path,"before":old,"after":after}));
                        }
                    }
                }
                w.tool_calls += done.calls.len() as u64;
                if !request.files && request.message.len() + done.text.len() <= 32768 {
                    w.history
                        .push((done.provider, request.message, done.text.clone()));
                    if w.history.len() > 16 {
                        w.history.remove(0);
                    }
                }
                let _=events.send(json!({"event":"done","text":done.text,"provider":done.provider,"tools":done.calls,"changes":changes,"switches":router.switches}));
            }
        }
        Ok(())
    }
}
