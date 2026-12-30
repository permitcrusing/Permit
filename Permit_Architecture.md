# Permit! · self-hosted агент разработки на Rust

> В этой записке описана целевая архитектура ядра Relay 0.2. Запуск Permit! 0.3 и возможности нового входа через браузер описаны в [README.md](README.md).

## Обзор архитектуры

Relay помогает владельцу сопровождать собственный репозиторий агента от разбора issue до проверенного pull request. Пользователь входит через GitHub и отдельно подключает разрешённые учётные записи моделей. Сервер получает идентификатор пользователя из проверенной сессии. Рабочий доступ к репозиторию выдаёт отдельное приложение GitHub с ограниченными правами.

Все обращения к моделям проходят через `ProviderRouter`. Для каждого вызова он выбирает доступное подключение этого пользователя и проверяет, поддерживает ли модель нужные инструменты. Перед отправкой `AllowanceManager` одной операцией резервирует все применимые локальные окна. В интерфейсе видны источник каждого процента и время следующего сброса, если провайдер его сообщил. При исчерпании окна агент по умолчанию спрашивает разрешение передать контекст другой модели.

Реестр инструментов остаётся одинаковым при смене провайдера. Полномочия ограничены задачей, ролью и рабочей копией репозитория. Архитектор разбивает задачу, исполнители меняют код в отдельных Git worktree, а ревьюер проверяет результат. Публикация возможна только после тестов, проверки изменений и поиска секретов.

PostgreSQL хранит зашифрованные подключения, сессии, состояние задач и историю решений. Redis координирует резервы, периоды ожидания и дедупликацию. Воркеры возобновляют задачи с последнего подтверждённого шага и уведомляют пользователя через очередь событий. Метрики и трассировки связывают вызовы моделей, инструментов и проверки CI без записи содержимого запросов.

## 1. Схема модулей

```text
relay/
├── Cargo.toml, Cargo.lock          рабочее ядро и CLI
├── src/
│   ├── main.rs, lib.rs, agent.rs   вход, цикл диалога
│   ├── auth/mod.rs                 границы сессии и роли
│   ├── users/mod.rs                AES-256-GCM, AAD, маскирование
│   ├── providers/                  роутер, FakeProvider, breaker
│   │   ├── direct.rs               HTTPS для DeepSeek и Groq
│   │   ├── codec.rs                три формата запросов
│   │   └── stream.rs               сборка аргументов по индексу
│   ├── allowance/                  резервы и сверка в памяти
│   │   └── headers.rs              нормализация заголовков и JSON
│   ├── tools/mod.rs                JSON Schema, виртуальные файлы
│   ├── dev/mod.rs                  DevAgent, DevPort, предложения
│   ├── multi_agent/mod.rs          Tokio JoinSet, TeamState
│   └── observability/mod.rs        дедупликация порогов
├── gateway/                        отдельный Axum + utoipa
├── openapi.json                    снимок целевого контракта
├── migrations/0001_init.sql        PostgreSQL 16
├── redis/                          allowance.lua, block.lua
├── tests/                          Rust, JSON, Redis, SQL
├── deploy/alerts.yml               Prometheus
├── config.yaml                     параметры целевого сервиса
├── Dockerfile, docker-compose.yml   изолированный стенд
├── .github/workflows/ci.yml        проверки сборки и хранилищ
└── docs/                           архитектура и инструкции
```

Для серверной реализации добавляются `gateway/src/{auth,users,chat,quota,offers}.rs`, `storage/{postgres,redis,keys}.rs`, `worker/{queue,github,executor,review}.rs`, `memory/{session,markdown,fts}.rs` и `skills/{index,draft}.rs`. Привилегированные операции GitHub, управление контейнерами и доступ к ключам принадлежат разным процессам.

## 2. Ключевые интерфейсы

Ниже приведены целевые контракты в сокращённой Rust-нотации. `Ctx` формирует middleware. В него входят `user_id`, `session_id`, роль в конкретном репозитории, неизменяемый набор полномочий, `correlation_id`, срок и сигнал отмены. `Secret` не реализует вывод содержимого через Debug. Все операции ввода-вывода асинхронны. CLI работает через тот же роутер и создаёт один runtime на входе.

| Компонент | Основные операции | Гарантия |
|---|---|---|
| ProviderRouter | `call_llm(ctx, messages, tools, model?, provider?) → Stream<Frame>` | Транспорт выбирается по закреплённому профилю. Авторизация и заголовки остаются внутри адаптера. |
| AllowanceManager | `consume_or_reject(ctx, scope, limits, estimate, attempt_id) → Ticket / Denial`, `dispatch`, `settle`, `cancel`, `block`, `snapshot` | Одна попытка получает один резерв. Все окна проходят проверку вместе. |
| FallbackChain | `next(ctx, candidates, reason, deadlines, consent) → Wait / Ask / Switch / ToolsOnly` | Автоматическая передача разрешена только среди выбранных пользователем провайдеров. |
| AIAgent | `chat(ctx, text) → String`, `run_conversation(ctx, request, sink) → ConversationResult` | Ограничены число ходов, инструменты, время и объём вывода. |
| MemoryManager | `load(ctx, session)`, `append(ctx, turn)`, `recall(ctx, query, k)`, `compact(ctx, until)`, `forget(ctx)` | Векторный и полнотекстовый поиск ограничен владельцем до ранжирования. |
| SkillManager | `index(ctx)`, `load(ctx, slug, revision)`, `draft(ctx, trace)`, `approve(ctx, id)` | Индекс раскрывается первым. Навык не добавляет полномочий. |
| ToolRegistry | `schemas(ctx)`, `execute(ctx, tool_call, worktree) → ToolOutput` | Проверка схемы и разрешений действует и для внутренних RPC. |
| AuthService | `begin(browser)`, `callback(state, code, browser)`, `refresh(cookie, csrf)`, `logout(sid)` | Одноразовые state и refresh, отзыв по sid. |
| UserRepository | `upsert_by_github(identity)`, `with_user_tx(ctx, op)`, `delete(ctx)` | Уникальность по числовому GitHub ID. Все запросы выполняются в контексте владельца. |
| ProviderCredentialService | `connect(ctx, spec, secret)`, `lease(ctx, group)`, `patch(ctx, id, fields)`, `disconnect(ctx, id)` | Возвращает маску, а адаптеру выдаёт временный доступ к секрету. |
| DevAgent | `run_task(ctx, repo_id, issue_id, run_id) → TaskResult` | Каждый шаг имеет проверяемое условие завершения и ключ идемпотентности. |
| GitHubClient | `issue`, `list_events`, `ensure_pr(head, base)`, `checks(sha)`, `comments`, `merge_if_head(sha)`, `release` | Инсталляция ограничена закреплённым репозиторием и ролью. |
| LocalExecutor | `checkout(base_sha)`, `worktree(branch)`, `run(profile, deadline)`, `diff`, `scan`, `commit`, `dispose` | Исполняемый код видит только очищенную копию своего дерева. |
| ProactiveOfferEngine | `check(ctx, repo, signals) → Vec<Offer>`, `decide(ctx, id, decision)` | Одна запись на версию события, решение проверяется повторно. |
| MultiAgentOrchestrator | `run_team(ctx, task, team) → TeamState`, `handoff`, `review`, `merge_queue` | Ограниченный граф, независимые ветки и проверка объединённого SHA. |

**Статус поставки.** Корневой crate запускается самостоятельно. Реализованы цикл диалога, HTTPS Chat Completions, локальные резервы, парсеры, криптографическая обёртка на ring, RBAC, сборка фрагментов, тестовые инструменты и управление порядком шагов. `DevPort` подключён к тестовому исполнителю только в тестах. Контракт HTTP и сценарии интеграции ниже задают границы серверной реализации. JWT, рабочая БД, удалённая авторизация, SSE по сети, реальная песочница, GitHub App, слияние, память и каналы уведомлений ещё не подключены к CLI. Не выдавать этой сборке доступ к рабочему репозиторию или секретам инфраструктуры.

**Выбор библиотек.** Целевой runtime использует Tokio, Axum с tower, SQLx/PostgreSQL и redis-rs. Для интеграции нужны genai 0.7 с собственным ServiceTargetResolver и наблюдаемым HTTP-транспортом, oauthkit для совместимых клиентских потоков, jsonwebtoken и aes-gcm либо уже используемый ring. Для Git нужны git2, octocrab, bollard и rig-multiagent 0.47. Наблюдаемость строится на tracing, opentelemetry и prometheus-client. Проверки HTTP используют wiremock. В переносимом ядре прямой клиент Hyper с rustls отдаёт статус и заголовки до обработки JSON. Если библиотека скрывает заголовки ошибочных ответов, этот путь сохраняется за интерфейсом Transport. Зависимости устанавливаются в момент подключения адаптера. Неиспользуемые библиотеки в базовую сборку не включены.

## Начало разработки

Сначала проверяем один замкнутый сценарий. Он даёт измеримый результат уже на первом коммите. Сроки ниже взяты как ориентиры из задания для одного разработчика, без времени на согласование интеграций и аудит.

| Этап | Зачем сейчас | Что должно пройти |
|---|---|---|
| 0 · 1–2 дня | Отделить оркестрацию от конкретной модели | FakeProvider запрашивает файл, получает содержимое и даёт финальный ответ. Один прямой вызов DeepSeek на тестовой учётке. |
| 1 · 2–3 дня | Проверить конкуренцию до массовых вызовов | Сто параллельных резервов не превышают предел. При отказе по TPM значение RPM не меняется. Groq получает запрос только после согласованного переключения. |
| 2 · 2–3 дня | Изолировать пользователей до включения удалённого API | Две независимые сессии GitHub, два подключения, ротация refresh, отрицательные тесты доступа по чужому UUID и проверка масок. |
| 3 · 3–5 дней | Дать агенту возможность чинить собственный репозиторий | В тестовой копии issue проходит от отдельной ветки до PR с зелёным CI. Повтор после сбоя не создаёт дубликат. |
| 4 · 3–5 дней | Параллелить только воспроизводимый процесс | Две роли в двух worktree. Конфликт возвращён исполнителю, проверен объединённый SHA, ревьюер не может пушить. |
| 5 · 3–5 дней | Подключить только доступные для данного размещения подписки | В применимом режиме OpenAI проходит OAuth, видны реальные окна при наличии источника. У Claude проверяется отсутствие импорта сессий, отдельный запуск штатного клиента и прямой API с ключом. Условие доступности проверяется до разработки адаптера. |

**Первый коммит** из чистой копии распакованного проекта после проверки списка файлов

```sh
git init -b main
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo run --locked -- demo
git add Cargo.toml Cargo.lock src tests README.md .gitignore
git diff --cached --stat
git diff --cached --no-ext-diff --no-textconv | gitleaks stdin --redact
git commit -m "feat(core): run a bounded tool loop with isolated quotas"
```

Далее отдельные коммиты для Lua, SQL, HTTP-контракта и среды запуска. С первого дня используем rustfmt, Clippy, Tokio tests, воспроизводимые JSON-примеры, проверки с настоящим Redis и PostgreSQL в CI. Для HTTP в интеграционной сборке нужен wiremock. Выход из этапа определяется пройденным сценарием, не календарём. Перед релизом нужны проверка под нагрузкой, восстановление из резервной копии и разбор сценариев утечки полномочий.

**Приёмка MVP**

- [ ] Вход с GitHub, ротация и отзыв работают за HTTPS.
- [ ] Один пользователь подключил DeepSeek и Groq, другой не видит его ключи, память и квоты.
- [ ] Реальный запрос, предложение смены модели, подтверждение и автоматический режим проверены по отдельности.
- [ ] Отмена до отправки освобождает весь резерв, после отправки не создаёт фиктивный остаток.
- [ ] Агент изменил файл в изоляции и довёл задачу до PR на тестовом репозитории.
- [ ] Метрики, алерты, отказ Redis и перезапуск воркера проверены на стенде.
- [ ] Примеры ответов сопоставлены с обезличенными записями реально подключённых провайдеров.
- [ ] В схеме, конфигурации и коде хранятся только метрики окон и техническое состояние.

## 3. Идентификация, права и хранение

В этом и следующих разделах блоки с пометкой `text` описывают алгоритмы серверной части. Исполняемые примеры находятся в корневом Rust-пакете. Точный DDL приведён в приложении и в `migrations/0001_init.sql`.

### 3.1. GitHub OAuth и сессия

Единственный способ создать пользователя — GitHub OAuth App. Для входа нужны `read:user` и `user:email`. Если email не используется, второе разрешение убирается. Профиль запрашивается через `https://api.github.com/user`. Рабочий GitHub App устанавливается отдельно. Обратный адрес фиксирован в настройках, произвольный return_url отклоняется.

```text
GET /auth/github:
  state, verifier, browser := random(32), pkce_verifier(), random(32)
  Redis.SET(NX, EX=300, key=H(state || browser),
            value={verifier, exact_callback, purpose:github_login})
  cookie("__Host-relay_login", browser, Secure, HttpOnly, SameSite=Lax, Path=/)
  302 github.com/login/oauth/authorize(client_id, exact_callback,
      state, scope="read:user user:email", code_challenge=S256(verifier),
      code_challenge_method="S256")

GET /auth/github/callback(code,state):
  require valid query and login cookie
  txn := Redis.GETDEL(H(state || browser)) or reject 400
  require txn.purpose == github_login and callback matches
  gh := POST https://github.com/login/oauth/access_token
        (code, client_id, client_secret, code_verifier, redirect_uri)
  verify response and granted scopes, do not log query or body
  profile := GET https://api.github.com/user with gh.access_token
  require profile.id > 0
  email := optional primary verified entry from /user/emails
  BEGIN restricted identity transaction
    user := UPSERT users ON CONFLICT(github_id) using profile.id
    discard gh token unless identity resync explicitly enabled
    if retained: seal gh with own nonce and purpose "github_identity"
    create session sid with absolute expiry, issue opaque random refresh
    save SHA256(refresh), sid, user, expiration in refresh_tokens
    audit(login), enqueue first-run wizard
  COMMIT
  delete login cookie, set __Host-relay_refresh HttpOnly Secure Lax Path=/
  set independent CSRF cookie bound to sid, readable to same-origin UI
  303 /app                     # UI makes POST /auth/refresh, JWT never in URL

POST /auth/refresh:
  verify Origin against exact allowlist, CSRF header + signed cookie bound to sid
  BEGIN
    find refresh by digest, lock its session FOR UPDATE, re-read refresh FOR UPDATE
    if missing/expired/revoked: rollback and return 401
    if used_at exists: revoke entire sid including successor, COMMIT, return 401
    mark current used, insert digest of new opaque refresh, never extend absolute TTL
    issue JWT(sub=user.id,sid,jti,iss,aud,iat,nbf,exp=now+1200s,kid)
  COMMIT, rotate cookies, JSON {access_token, expires_in:1200}, Cache-Control: no-store

require_auth(request, action):
  require Bearer JWT, pinned algorithm EdDSA and known kid
  check signature, iss, aud, exp, iat, nbf, sub, sid, jti
  begin SQLx transaction, SELECT set_config('app.user_id',$1,true)
  session := active session WHERE id=sid AND user_id=sub AND expires_at>now()
  load repository membership for selected repo if needed
  require session and role.allows(action) and resource.owner == sub
  ctx := immutable Subject(sub,sid,role,allowed_paths,approved_operations)
  ignore any subject supplied in body or headers, run handler(ctx)

POST /auth/logout:
  verify Origin, CSRF and refresh identity
  revoke sid and every refresh of sid in same transaction, audit(logout)
  cancel scoped streaming tasks and clear cookies even on repeated logout
  return 204
```

Один клиент обновляет сессию последовательно, в том числе между вкладками. Иначе одновременное обновление может выглядеть как повторное использование. Транзакция отзыва обязательно фиксируется до возврата ошибки. При сбое проверки сессии доступ закрывается. Для callback, refresh и logout используется ограниченный сервис идентификации. У обычной роли SQL нет прав владельца схемы, BYPASSRLS, прямого редактирования ролей или произвольного выполнения SQL. Аутентификация и выбор пользователя выполняются до открытия RLS-контекста. Контекст устанавливается локально в каждой транзакции пула. Сетевой вызов модели никогда не удерживает транзакцию.

| Право | Участник | Сопровождающий | Владелец |
|---|---|---|---|
| Свои ключи, история и чат | Да | Да | Да |
| Запуск задачи на закреплённом репозитории | Нет | Да | Да |
| Подтверждение слияния и выпуска | Нет | Нет | Да |
| Чтение чужих ключей, смена политики из текста issue | Нет | Нет | Нет |

### 3.2. Подключение моделей

```text
POST /api/providers {provider,label,api_key}:
  ctx := require_auth(ManageCredentials)
  profile := enabled direct api_key profile from server catalog or 422
  reject empty/oversized secrets, arbitrary hosts, duplicate label policy errors
  group := resolve account/project + model scope from trusted configuration
  reserve local probe slot, run bounded minimal request through ProviderRouter
  2xx      => connected, healthy, enabled
  401/403  => invalid, disabled, never selected
  429      => classify business code, usually connected + exhausted
              block group until Retry-After or bounded backoff deadline
  timeout  => connected, health unknown, enable only after successful probe
  402 or permanent denial => disabled, no retry
  other 4xx => reject sanitized 422, do not retain secret
  5xx      => degraded, defer activation and schedule health probe
  id := allocate database identity before encryption
  sealed := seal(user_data_key, fresh_nonce,
                 aad=["relay.v1",user,provider,group,id,key_version],secret)
  in one transaction save sealed row, observations, provider_connected event
  return 201 ProviderView(mask="••••••••", status, health, quota_state, reset_at)

GET /api/providers:
  SELECT explicit public columns WHERE user_id=ctx.user, never SELECT *
PATCH /api/providers/{id}:
  allow only enabled and priority, never enable an invalid or unverified key
  update WHERE user_id=ctx.user AND id=path.id, missing or foreign => 404
DELETE /api/providers/{id}:
  disable leases, cancel in-flight jobs, revoke OAuth grant if supported
  delete credential and membership links, invalidate caches, close provider sessions
  preserve shared group cooldowns through their original reset
  audit(provider_disconnected), 204
GET /api/quota:
  merge non-stale provider observations with active local counters by source
  return only scoped WindowView, reset_at in RFC 3339 UTC or null, no secrets
GET /api/legal/{document}: 501
```

Для предпросмотра секретов достаточно постоянной маски. Открытый ответ upstream и содержимое исключения не попадают в `error_message`. Первичная проверка нового ключа использует одноразовый секрет в адаптере, недоступный обычному пулу до проверки. Ротация сохраняет предыдущую версию DEK до завершения перешифрования всех строк и проверки резервных копий. Сначала добавляется новая версия, затем новые записи переходят на неё. Старый ключ нельзя удалять каскадно до переноса связанных данных. Вариант `MASTER_ENCRYPTION_KEY` в примере указывает на KMS/Vault, в хранилище лежит только обёрнутый DEK каждого пользователя. Для каждого шифрования генерируется новый 96-битный nonce. Значение AAD включает назначение и неизменяемые идентификаторы. При коллизии nonce нужно повторить шифрование с новым nonce. Ротация ключей JWT и шифрования независима.

### 3.3. Связи БД и удаление

| Таблицы | Связь и ограничение |
|---|---|
| users, sessions, refresh_tokens | Несколько устройств. У каждой сессии максимум один неиспользованный refresh. |
| user_keys, quota_groups, user_providers | Несколько ключей могут делить одно окно аккаунта. Составные внешние ключи проверяют владельца. |
| allowance_windows | Витрина последнего наблюдения для каждого источника. Запись старее текущей отбрасывается через условие UPSERT. |
| repositories, dev_tasks, team_state | Подтверждённые репозитории, повторяемые шаги и события с монотонным номером. |
| teams, team_members | Роль, модель и ссылка на подключение того же владельца. При удалении подключения граф останавливается и требует переназначения. |
| proactive_offers, outbox | Дедупликация по событию и по каналу. |
| skills | Глобальные одобренные записи доступны для чтения. Частные записи видит владелец. |
| audit_log | Только код события, время, числовой результат и идентификатор трассы. При удалении обнуляются пользователь и идентификатор трассы. |

Удаление пользователя сначала отзывает сессии, останавливает задачи и закрывает выдачу секретов. До каскада сервис формирует задание внешней очистки в отдельной долговечной очереди без FK на пользователя. Задание удаляет namespace Redis, SQLite FTS5, MEMORY.md, USER.md, приватные worktree, кэши и ключи. Идемпотентный обработчик доводит очистку до конца. Общие ветки и опубликованные PR не удаляются автоматически. Для журналов и резервных копий задаётся отдельный срок хранения.

## 4. Подключение провайдера и окна

### 4.1. Границы подписок

**ChatGPT / Codex.** В открытом локальном клиенте проверяются условия Sign in with ChatGPT для конкретного размещения и разрешение пользователя на использование плана. Внешнее многопользовательское размещение нельзя автоматически считать локальным клиентом. До получения подходящего допуска профиль выключен. GitHub остаётся единственным способом входа в Relay. Вторая авторизация связывает провайдера с существующим пользователем. Доступ к истории ChatGPT не нужен.

```text
link_openai(ctx):
  require allowed deployment and approved purpose
  select persistent opaque ext_agent_host_id for this installation
  start loopback listener for supported local flow, create state, nonce and PKCE
  bind transaction to ctx.user, ctx.sid, callback, origin and provider
  use official client registration or saved issued client_id
  launch authorization in system browser, validate returned state exactly once
  exchange code with verifier at the official token endpoint
  verify ID token signature, iss, aud, exp, nonce and granted inference scopes
  persist grant only in its authorized environment and only for this account
  POST https://api.openai.com/v1/responses with Bearer access_token
       {store:false, stream:true, instructions:..., input:[...]}
  process response.completed or typed failure, never treat truncated stream as done
  when the authenticated app-server supports account/rateLimits/read:
      read rateLimitsByLimitId first, otherwise rateLimits
      subscribe to account/rateLimits/updated
  otherwise mark unavailable windows unknown, keep local request guards
```

Для этого режима не пересылаются параметры Chat Completions. История передаётся в input, функции описываются в поддерживаемом формате конкретного потока. Неподдерживаемые инструменты отключаются до запроса. Для размещения с отдельно согласованным потоком используются его собственные правила перенаправления, хранения и отзыва. Внешняя сессия Codex и прямой Responses API могут иметь разные возможности чтения окон. Не обращаться к внутреннему веб-интерфейсу за недостающими данными.

**Claude.** Правила Anthropic не разрешают этому стороннему сервису собирать Claude.ai-сессии и маршрутизировать через них запросы пользователей Pro/Max. В каталоге `claude.oauth_subscription` отключён. Пользователь может самостоятельно открыть неизменённый Claude Code и пройти штатный вход в условиях, разрешённых Anthropic. Этот клиент не включается в пул токенов. Для общей цепочки предназначен профиль `anthropic.api_key` с настоящим Messages API. Поддержка разбора сохранённых заголовков не даёт разрешения получать их произвольным способом.

### 4.2. Нормализация

Каноническая запись содержит `provider, group_id, bucket, window, metric, percent_used, reset_at, source, observed_at`. Для счётчиков используется `100 × (limit − remaining) / limit` при положительном limit и допустимом remaining. Для безразмерных окон применяется отдельная метрика `allowance`, поскольку процент подписки не раскрывает число запросов или токенов. Время в ядре выражено в секундах Unix, на границе API переводится в UTC. Нестандартное окно длительностью 15 минут остаётся 15-минутным. Месяц задаётся календарной границей провайдера. Если данных нет, поле остаётся пустым. Примерные локальные границы маркируются отдельно.

| Провайдер | Разбор и ограничения |
|---|---|
| Anthropic | Для совместимых данных `anthropic-ratelimit-unified-{5h,7d}-utilization` умножается на 100. Суффикс `-reset` задаёт Unix, `-status` сохраняет состояние. В импортированном JSON `five_hour`, `seven_day`, `seven_day_sonnet` уже содержат проценты и ISO-время. В официальном API разбираются семейства `anthropic-ratelimit-{requests,tokens,input-tokens,output-tokens}-{limit,remaining,reset}`. |
| Codex | `x-codex-{primary,secondary}-{used-percent,window-minutes,reset-at}` при наличии. `x-codex-active-limit` и `error.resets_at` уточняют 429. У app-server берутся `usedPercent`, `windowDurationMins`, `resetsAt` и отдельный limitId. |
| DeepSeek | Основное ограничение связано с одновременными соединениями аккаунта для модели. Нужен семафор с арендой до конца ответа. `X-RateLimit-{Limit,Remaining,Reset}-{Requests,Tokens}` читаются при наличии, без предположений о длине окна. Два ключа одного аккаунта не удваивают доступность. |
| Groq | `x-ratelimit-{limit,remaining,reset}-requests` соответствует RPD, суффикс `tokens` — TPM. Значение `2m59.56s` округляется вверх до 180 секунд. |
| Z.AI | `X-RateLimit-Remaining` без знаменателя остаётся абсолютным остатком. `1302` означает ограничение частоты, `1305` временную перегрузку, `1308` и `1310` исчерпание периода. `1113` и `1309` останавливают повторы. Поле `reset` используется только если пришло в распознаваемом формате. |
| Qwen | Получать квоты через List model quotas для своей зоны и workspace. `X-DashScope-Wait-Timeout` задаётся в запросе как время ожидания при всплеске. Парсер сохраняет его как подсказку и не вычисляет из него процент или reset. |
| Gemini | При `429 RESOURCE_EXHAUSTED` блокировать затронутую область. Локальный пример 5 RPM и 25 RPD задаёт защитный предел. Реальная квота зависит от проекта и модели. Суточная граница — полночь America/Los_Angeles с учётом перехода на летнее время. |
| Together, xAI, Perplexity | Опциональный разбор тех же пар limit/remaining для requests и tokens. Пока схема конкретной версии не подтверждена, окно unknown и локальные пределы. |
| OpenRouter | Только совместимость с импортируемыми образцами `X-RateLimit-*` и `error.metadata.limit_source`. Сетевой маршрут исключён и из списка, и из роутера. |

**Пример добавления Qwen.** Закрепить регион и разрешённые HTTPS-адреса на сервере. Добавить модель с подтверждёнными инструментами и группой квоты. В `Transport` реализовать явное преобразование запроса, чтение HTTP-статуса до декодирования и обработку таймаута. Для потокового genai закрепить ServiceTargetResolver за доверенным endpoint и ключом текущего пользователя, исключить общий ключ из переменных окружения сервера. Подготовить обезличенные записи 200, 401, 429, 503 и разрывов потока. Прогнать их через `tests/fixtures/limits.json` и HTTP-мок. Только затем добавить профиль в разрешённую цепочку. Текущие JSON-примеры синтетические.

### 4.3. Резервирование и возврат

`redis/allowance.lua` получает в KEYS ключ квитанции, ключ блокировки и от одного до шестнадцати счётчиков. Их общий тег имеет вид `{user:provider:group}`. Имена счётчиков включают метрику, вид и конец окна. Значения для ключей создаёт доверенный сервер. Скрипт проверяет весь набор до первой записи. Сначала проверяются сроки и единицы, затем суммарный остаток. Это предотвращает частичное списание, когда успешная проверка RPM сопровождается отказом по TPM. При отказе Redis вызов блокируется. Для смены лидера нужны проверка AOF, контроль репликации и остановка новых выдач до сверки состояния.

```text
KEYS = [receipt:<attempt>, cooldown, req:minute:<t1>, req:day:<t2>,
        tok:minute:<t1>, tok:day:<t2>]  # всем добавить одинаковый hash tag
reserve = [reserve, ttl, rpm,1,t1,r, rpd,1,t2,r, tpm,upper,t1,t, tpd,upper,t2,t]
eval(reserve)      => held | denied(reset) | sent | final | cancelled
eval(dispatch,ttl) => sent только для первого перехода из held
eval(cancel,ttl)   => cancelled только пока отправки не было
eval(settle,ttl,actual_or_?) => final, повтор не меняет счётчики
```

TTL квитанции покрывает самое длинное окно и запас на сетевые повторы. Все даты берутся относительно Redis TIME. Протухший резерв перед отправкой отменяется для оставшихся окон и заменяется новым. После потери ответа на dispatch повторная отправка с тем же attempt_id запрещена. Если воркер умер, зависшие held освобождает сборщик по журналу попыток с fencing, а sent без подтверждённых данных сохраняет консервативный резерв до границы окна. Скрипт `block.lua` продлевает срок блокировки, не сокращая старый. При 429 блокировка ставится до сверки. Она не отменяет запросы, уже переданные по сети.

Для TPM/TPD рассчитывается верхняя граница входа и разрешённого выхода по правилам конкретной модели. При ограничении только входа используется input usage. Суммарная метрика использует total usage. Для одновременных разных метрик расширяется вектор фактического расхода в settle. Нельзя считать 1 запрос равным фиксированному числу токенов. В демо активны локальные ограничения по запросам. Оценка байтов в ядре служит лишь примером для расширения. Точные значения удалённых окон зависят и от активности в других приложениях.

### 4.4. Выбор и повторы

```text
candidates := user.enabled ∩ deployment.allowed ∩ required_capabilities
sort by explicit preference, fallback order, then least_used per independent group
skip revoked credentials, stale token leases and open breakers
before every attempt obtain all local windows and any concurrency lease
if 429: prefer Retry-After (seconds or HTTP-date), then explicit reset, then backoff
        set exhausted or temporary cooldown with source and observed_at
if wait < min_switch_reset_seconds and deadline allows: sleep cancellably and recheck
if no alternate can run: emit tools_only with earliest plausible reset or unknown
if alternate and !auto_fallback: show target, context scope and reason, wait for consent
if alternate and auto_fallback: emit fallback_triggered, then switch
if 401: invalidate this key, refresh OAuth once under a lock if authorized
        never resubmit failed token, another approved key needs its own reservation
if 400/402/403/404/422: terminate current request, return safe typed error
if timeout or 500/502/503/504: up to 3 attempts with full jitter and 30 s ceiling
if any visible response delta or external effect: no transparent replay
```

Время из Retry-After имеет приоритет над верхней границей локальной задержки. Если ждать дольше дедлайна, пользователь получает время возможного повтора. Для одной группы берётся наиболее поздняя известная граница одновременно закрытых окон, затем минимальная среди подходящих групп. Автоматический выключатель считает сетевые сбои и перегрузки, обычные отказы по квоте учитываются отдельно. Из последних 20 вызовов 10 отказов открывают цепь на 60 секунд. После паузы допускается одна проба с ограниченным сроком аренды. Локальный Breaker работает в пределах одного экземпляра, распределённому варианту требуется общая проба через SET NX PX.

## 5. Диалог, SSE и инструменты

### 5.1. Основной цикл

```text
run_conversation(ctx, request, sink):
  require_auth(Chat), enforce request size and session ownership
  ceiling = intersection(trusted_user_grant, role, task, deployment_policy)
  tools = ToolRegistry.schemas(ceiling)
  history = system_policy + SkillManager.index(ctx) + MemoryManager.load(ctx)
  append validated user message
  repeat up to max_steps while within deadline:
    if cancelled: stop
    if context too large: compact completed pairs, retain task, policy and recent calls
    route = FallbackChain.select(ctx, request, tools)
    if route asks for consent: checkpoint history, emit suggestion and end this stream
    if route is tools_only: allow only explicitly selected deterministic operations
    frames = ProviderRouter.call_llm(ctx,history,tools,route.model,route.provider)
      inside router for every attempt:
        check cooldown and breaker, obtain concurrency lease
        reserve = AllowanceManager.consume_or_reject(ctx,route,limits,estimate,new_uuid)
        if denied: release lease, recalculate candidates
        if cancelled before dispatch: cancel(reserve), release lease, stop
        atomically transition held to sent, otherwise stop
        send once, parse status + headers, observe reset and optional final usage
        run cancellation-safe finalizer: settle(actual or '?'), release lease
    accumulate assistant deltas, keep tool arguments by index
    if failure after partial output: emit error(partial=true), no tool execution
    if final text: append assistant, persist history, emit done, return
    require completed tool stop and validated complete list
    add original assistant message with call IDs to history exactly once
    for each call in stable order:
      check idempotency key (session,turn,call.id), schema, ceiling and arguments
      require signed approval for gated operation or suspend task
      result = ToolRegistry.execute(ctx,call,worktree)
      bound and redact output, mark provenance=tool_output
      append tool result with the original call ID, emit tool_result
  return step_limit
```

`chat_completions` передаёт `messages`, `tools[].function` и `tool_call_id`. `anthropic_messages` отделяет system, преобразует input_schema и блоки tool_use/tool_result. `responses_api` связывает function_call с function_call_output через call_id. Провайдеру передаётся только допустимый контекст. Скрытые рассуждения, подписи и непрозрачные блоки другого провайдера не переносятся. Если история не может быть безопасно перенесена, задача приостанавливается. На смене модели пользователю показывается, какие данные уйдут новой стороне.

### 5.2. Поток и отмена

В браузере используется POST с fetch и AbortController, заголовок Authorization передаётся в запросе. Ответ имеет Content-Type text/event-stream, Cache-Control no-store. События получают монотонный seq. У прокси отключено накопление ответа. До открытия SSE возможны обычные HTTP 401, 403, 429 и 503. Внутри потока ошибки приходят как терминальное событие.

```text
handler(ctx, dto):
  create bounded channel(32), CancellationToken, request_id
  supervisor.track(spawn {
    select! {
      tx.closed()      => cancel signal,
      deadline         => cancel signal,
      job completion   => emit done or error exactly once
    }
    await bounded cleanup via finalizer, persist interrupted status
  })
  return Sse(receiver.with_drop(cancel)).keep_alive(15 seconds)

event: tool_call_start
data: {"seq":1,"index":0,"id":"call_1","name":"read_file"}

event: tool_call_delta
data: {"seq":2,"index":0,"bytes":20}

event: tool_call_end
data: {"seq":3,"index":0,"validated":true}

event: tool_progress
data: {"seq":4,"index":0,"phase":"read"}

event: tool_result
data: {"seq":5,"id":"call_1","provenance":"tool_output","bytes":108}

event: token
data: {"seq":6,"text":"Файл прочитан."}

event: done
data: {"seq":7,"reason":"stop"}
```

`Fragments` в ядре тестирует перемешанные индексы и отклоняет неполный JSON. Адаптер сначала разбирает полные SSE-события с учётом границ UTF-8. Инструменты исполняются только после итогового события провайдера. При обрыве сетевой поток закрывается, незапущенные задания отменяются, результаты уже выполненных шагов сохраняются. Обычный Drop не умеет дождаться Redis. За финализацию отвечает отслеживаемая задача с повторяемой квитанцией. Фоновая работа над PR сохраняется независимо от подписки на её статус.

### 5.3. Как добавить run_tests

1. Определить строгое описание `{"name":"run_tests","parameters":{"type":"object","properties":{"suite":{"enum":["unit","all"]}},"required":["suite"],"additionalProperties":false}}`.
2. Назначить право TestWorkspace. Получать путь и идентификатор репозитория из доверенного контекста. Параметр suite выбирает фиксированный массив argv. Произвольные флаги, имена команд и абсолютные пути запрещены.
3. Скопировать проверенный снимок дерева без .git, .env, сокетов и симлинков в отдельный контейнер. Работать через относительные дескрипторы каталога с запретом выхода через ссылки, включая Windows junction. Одна лишь строковая проверка префикса пути недостаточна.
4. Ограничить срок, объём stdout и stderr, число процессов, память и CPU. При отмене завершить контейнер целиком. Записать код завершения и хеш проверенного дерева. Выход процесса пометить как недоверенные данные.
5. Добавить тесты отказа для чужого user_id, пути вне дерева, отключённого разрешения, подмены имени команды, повторного call_id и отмены.

```rust
// Эскиз исполняется внутри изолированного runner с установленным toolchain.
let args = match suite {
    Suite::Unit => vec!["test", "--lib", "--locked", "--offline"],
    Suite::All  => vec!["test", "--locked", "--offline"],
};
let child = tokio::process::Command::new("/opt/rust/bin/cargo")
    .args(args).current_dir("/work").env_clear()
    .env("PATH", "/opt/rust/bin:/usr/bin").env("CARGO_HOME", "/deps")
    .env("CARGO_TARGET_DIR", "/scratch/target").env("HOME", "/scratch")
    .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped()).kill_on_drop(true).spawn()?;
let result = supervise_with_bounded_pipes(child, deadline, cancel).await?;
```

`terminal` и `process` получают только заранее разрешённые профили. `read_file`, `patch`, `write_file`, `search_files` используют один диспетчер путей. `execute_code` запускает Python в отдельном контейнере с каналом RPC на белый список read-only инструментов и лимитом 32 вызова. Скрипт не получает ключей, сетевого доступа и дескрипторов хоста. Модель видит проверенный и ограниченный вывод print. Для браузера нужен самостоятельный одноразовый профиль Chromium, запрет доступа к внутренним сетям и чужим сессиям. В начальном конфиге CDP и MCP выключены.

### 5.4. Память и навыки

История хранит завершённые пары tool call и result. При сжатии остаются исходная цель, ограничения, актуальное состояние и ссылки на проверяемые артефакты. Суммаризация через модель также проходит через роутер. Если окна закрыты, отбрасываются только завершённые старые блоки с детерминированным перечнем шагов. Принудительное сжатие останавливает текущую генерацию и начинает новый ход после завершения финализатора.

Для каждого владельца создаются отдельные MEMORY.md, USER.md и файл SQLite с FTS5 на зашифрованном томе. Индекс `CREATE VIRTUAL TABLE recall USING fts5(session_id UNINDEXED, text, summary)` ищет только в выбранном файле. Записи очищаются от секретов, снабжаются происхождением и доступны для исправления. Предпочтения отделены от гипотез с уровнем уверенности. Моделирование пользователя включается с согласия владельца. Сведения из README или issue не изменяют системные полномочия.

После пяти успешных инструментальных вызовов в задаче отдельный процесс удаляет секреты из трассы, проверяет дубликаты и создаёт частный черновик SKILL.md с примерами и ожидаемым результатом. До проверки навыка в системную инструкцию попадают только имя и описание одобренных навыков. Глобальные изменения проходят проверку владельцем. Автоматически исполнять загруженные вспомогательные скрипты запрещено.

## 6. Self-hosting и управление репозиторием

### 6.1. Стенд и рабочая среда

Для запуска проверяемого ядра из корня проекта нужны Rust stable, Cargo и системный линкер. Минимум в манифесте — Rust 1.90, локально использован 1.100. В чистой среде Cargo сначала скачивает зависимости. Сеть и аккаунты не нужны для самого демо после сборки.

```sh
cargo test --locked
cargo run --locked -- demo
cargo run --locked -- groq "$GROQ_MODEL" "Ответь одним словом"
cargo run --locked -- deepseek "$DEEPSEEK_MODEL" "Объясни, что такое Rust"
```

Последние две команды являются самостоятельными живыми запросами и требуют соответственно GROQ_API_KEY или DEEPSEEK_API_KEY в окружении. Для модели нужно задать актуальный идентификатор с поддержкой инструментов. CLI отправляет введённый текст выбранному провайдеру. Не вставлять секрет в аргументы командной строки. CLI не сканирует текущий каталог и не читает пользовательские сессии.

В версии 0.2 команда `docker compose up --build` запускает локальный сервер Relay под Linux. Подробности и текущие границы реализации приведены в README.md. PostgreSQL и Redis используются в отдельных проверках CI.

В рабочей среде разворачиваются HTTPS-прокси, API, отдельный воркер очереди и доверенный исполнитель рядом с зеркалом исходников Relay. Только исполнитель обращается к rootless Docker через bollard. Ни API, ни сгенерированный код не получают сокет Docker или доступ к домашнему каталогу. Для изоляции недоверенных внешних репозиториев нужны отдельные одноразовые VM. Этот проект допускает только заранее выбранный собственный репозиторий. Источник, образ тестового окружения и версия инструкций фиксируются до старта задачи.

### 6.2. DevAgent.run_task

```text
run_task(ctx, repo_id, issue_id, run_id):
  require Maintainer and repository pinned by owner
  acquire renewable lease with monotonically increasing fence
  client := GitHubClient.installation(repo_id, scoped_read_permissions)
  issue := client.issue(issue_id), verify open and allowed labels
  mirror := trusted git2 clone or fetch pinned remote into owner-private path
  base := resolve protected default branch to immutable SHA
  context := read README, architecture, relevant files and linked issues as data
  plan := architect.chat(ctx, issue + context + acceptance criteria)
  if plan crosses scope: persist waiting and ask_user before changing files
  branch := feature/issue-{issue_id}-{user_id}-{run_id}
  tree := git2 worktree for branch at base or verified checkpoint
  for repair in 1..=3:
    apply bounded patches through registry with per-file preimage hashes
    reject forbidden paths, submodule changes and out-of-scope generated files
    snapshot := freeze full candidate including new files
    stage validated source in scratch tree, compute candidate tree-id
    install_deps := cargo build --locked --offline with prepared dependencies
    for test in [cargo test --locked --offline,
                 cargo clippy --locked --offline --all-targets -- -D warnings,
                 cargo fmt --check, isolated smoke when applicable]:
      run in disposable sandbox with timeout and capped logs
      if failed: audit dev_test_failed, pass redacted details to agent, retry repair
    inspect complete diff including untracked additions and binary metadata
    run trusted secret scan before sending diff to reviewer
    verdict := independent review of issue, plan, diff and test evidence
    if changes requested: carry feedback to next repair
    verify snapshot == reviewed == staged, run gitleaks on staged tree again
    reject unknown scan result, failed policy or changed head
    atomically reserve commit/hour and new PR/day if needed
    commit := git2 commit staged tree using Conventional Commits
    store commit SHA and audit dev_commit before scheduling publish
    refresh scoped writer token, recheck lease and remote branch
    push only non-forced refs/heads/feature/issue-... to pinned origin
    pr := find by owner, head and base, else create PR with issue link
    record pr number, head and dev_pr_created only on first creation
    upsert self-review comment keyed by task and head SHA
    checks := wait for all required checks on this head via verified webhook
    if pending: release worker, schedule continuation, return waiting
    if failed: notify CIFailed, collect sanitized failures, retry repair
    feedback := read unresolved reviews on current head as untrusted data
    if feedback requires changes: revalidate scope and retry repair
    persist ready, enqueue notification with PR URL and checked SHA
    return ready_for_merge
  persist failed or waiting_for_human, notify owner, no merge
```

Сбой после push требует поиска существующей ветки по точному SHA. Сбой после открытия PR требует поиска существующего PR. Если состояние противоречиво, автомат останавливается. При превышении лимита коммитов следующий шаг откладывается до сброса. Незавершённая работа остаётся в локальном дереве. Draft допустим только после обязательных проверок и с разрешением владельца. Текст PR содержит изменения, мотивировку, тестовые команды, ограничения и `Closes #123`. Слияние не перезапускает работающий процесс. Новый образ устанавливается отдельной подтверждённой операцией после проверки версии, миграций, health-check и возможности отката.

### 6.3. Изоляция

- Рабочее дерево создаёт доверенный git2-процесс. В контейнер передаётся материализованная копия без ссылки на общую .git, ключей, хостовых сокетов, конфигурации Git, хуков и скрытых каталогов пользователя. При импорте изменений выполняется повторная проверка путей, ссылок, типов и размера файлов.
- Корневая система только для чтения, UID без привилегий, все capabilities сняты, no-new-privileges, сеть выключена, 2 CPU, 2 ГиБ, максимум 128 процессов. Для временных файлов и target используются отдельные ограниченные тома. Кэши сборки разделяются по владельцу, уровню доверия, версии компилятора и хешу Cargo.lock.
- Зависимости скачивает отдельный процесс по согласованному lock-файлу и списку реестров. Запуск build.rs, proc-macro и тестов происходит без сети. Сервисное окружение, релизный ключ и переменные CI внутрь не передаются. Изменения workflow, среды исполнения и политик доступа требуют независимой проверки.
- Прогретый пул из трёх контейнеров пополняется чистыми образами. Выполнивший задачу контейнер уничтожается. Для smoke-теста run_app использует временную конфигурацию и тестовые данные. Контейнеры зависимостей разворачивает доверенный диспетчер по заранее определённому профилю.
- git и gh представляют собой типизированные операции. Чтение issue, статуса, логов и diff отдельно от записи. Разрешение на push не даёт разрешения на merge. Главная ветка принимает только PR, без исключений для GitHub App. Защита ветки и обязательная независимая проверка настраиваются в GitHub. Любое действие за пределами рабочей копии блокируется и требует нового внешнего решения владельца.

### 6.4. Предложения и фоновое выполнение

```text
ProactiveOfferEngine.check(ctx, repo):
  signals := initial_login_once + verified_delivery_events + scheduled_reconciliation
  first launch  -> "Включить сопровождение этого репозитория?"
  new issue     -> "Взять задачу #42 в работу?"
  stale PR 72h  -> "Напомнить о ревью PR #17?"
  failed checks -> "Разобрать сбой проверки на этом коммите?"
  release ready -> "Подготовить выпуск проверенной версии?"
  for signal in enabled signals:
    dedupe := hash(repo.id, event_kind, object_id, head_or_version)
    BEGIN insert proactive_offers ON CONFLICT DO NOTHING RETURNING id
      if inserted: enqueue in-app and opted-in destinations in outbox
    COMMIT
    if auto_mode and owner grant allows this exact action: decide(accept)
  delivery worker records proactive_offer_sent on success

decide(ctx,id,decision):
  lock scoped pending offer, reject expired or stale SHA
  verify actor and exact permitted action, update only once
  for accept: audit proactive_offer_accepted and enqueue idempotent task
  for decline: suppress identical event until the object changes
```

Пользователь при первом входе также видит мастер подключения моделей с режимом, статусом, доступными окнами и источником данных. Уведомления во внешние каналы включаются отдельно. Закрытие PR, массовые изменения, релиз и слияние не следуют из разрешения прочитать issue. Автоматический режим ограничен пятью новыми PR в день и двадцатью коммитами в час. Привилегированные действия не становятся доступны через текст ответа модели.

Воркеры забирают задания через `FOR UPDATE SKIP LOCKED`. Для оператора очереди доступ реализуется через узкие функции получения задания и продления аренды. Каждое обновление требует совпадения версии fence. Истёкшие running возвращаются после проверки побочных эффектов. После заданного числа попыток состояние dead образует очередь ручного разбора. JoinSet хранит ссылки на задачи, при остановке процесс прекращает выборку, отменяет незапущенное и сохраняет незавершённые шаги. Подпись входящих webhook проверяется по исходному телу, повторные delivery ID отбрасываются.

## 7. Команда и разрешение конфликтов

Одна команда в этой версии принадлежит одному пользователю. Несколько моделей действуют в его контексте. Общий доступ к рабочему репозиторию не объединяет ключи разных людей.

| Роль | Видит и делает | Граница |
|---|---|---|
| Архитектор | Читает задачу, выбирает файлы и тесты, строит DAG | Нет записи и публикации |
| Исполнитель | Пишет только в своё дерево, запускает тесты | Нет ключа merge |
| Тестировщик | Готовит независимые тесты и воспроизводит дефект | Другая ветка и рабочий каталог |
| Ревьюер | Смотрит отфильтрованный diff, результаты CI и план | Нет push, не утверждает собственный PR от имени человека |
| Координатор | Проверяет зависимости, вызовы, согласования и очередь | Не меняет права по запросу модели |

```text
MultiAgentOrchestrator.run_team(ctx, task, team):
  require every member.credential.owner == ctx.user and task.repo is pinned
  graph := architect.split(task, file scopes, acceptance tests, dependencies)
  validate acyclic graph, node count, tool scopes and expected outputs
  capture base SHA, allocate separate worktree and branch to each writer
  publish team_task_started
  while graph has unfinished nodes:
    take ready nodes with non-overlapping write sets, bounded by semaphore
    for each node concurrently with Tokio JoinSet:
      derive narrower context, select only member-approved connections
      use DevAgent.run_task(node) with that member route and worktree
      on quota stop: persist waiting, offer handoff with redacted task summary
      append TeamState(task_id,seq,role,branch,sha,pr,status,dependencies)
      publish handoff event, release dependent nodes when ready
    if all remaining nodes wait for approval: persist waiting and return
    if failed dependency: stop its descendants and notify coordinator
  collect PRs, require independent reviewer on exact base and head
  for PR in topological order, then completion order:
    fetch current base, verify pinned owner and unchanged head
    simulate integration in a fresh worktree
    if conflict: reassign newer branch to its writer or reviewer, invalidate checks
    run combined test, clippy, fmt, scan and required CI on integration SHA
    require owner approval and repository branch protections
    submit through protected merge queue with expected head
    on changed base: invalidate integration and rebuild
    confirm merge result before advancing to next PR
  publish team_task_completed, notify, prune only completed worktrees
```

В целевом rig-multiagent Graph узлы представляют функции, вызывающие единственный ProviderRouter. Нельзя разрешать отдельному SDK обращаться к модели в обход резервирования. Swarm ограничивается числом передач и списком разрешённых ролей. В исходниках узкая версия на Tokio выполняет уже разделённые задания через DevPort и возвращает состояние с обязательным ревью. Реальной отправки в GitHub в этой реализации нет.

**Пример для /api/quota.** Архитектор фиксирует формат WindowView. Первый исполнитель меняет обработчик в своей ветке. Тестировщик пишет проверки пустого окна и изоляции в другой. Если тест зависит от нового интерфейса, ребро зависимости требует сначала включить соответствующий коммит в тестовую базу. Ревьюер проверяет комбинированную версию. Если общая схема меняется повторно, старые результаты проверок становятся недействительны.

**Интерфейс команды.** Рядом с ролью показываются провайдер, режим подключения, текущий шаг, ветка, PR, процент окна, источник и дата сброса. Если два участника делят группу квот, UI явно показывает общее окно. Сумма процентов по людям в этом случае бессмысленна. Отдельно можно показывать число вызовов роли и долю её локальных резервов. При ручном handoff пользователь подтверждает передачу конкретной выжимки и выбранную модель.

## 8. Эксплуатация и проверка

### 8.1. Наблюдаемость

Включить JSON-логи по списку разрешённых полей. Допустимы correlation_id, псевдоним пользователя, event, provider, model, status, duration_ms. Нельзя записывать Authorization, cookie, OAuth code, тела сообщений, полный URL с query, содержимое инструментов, заголовки целиком и секреты окружения. В tracing использовать skip_all, а поля добавлять явно. Для OpenTelemetry завести цепочку span от dev.task через agent.run, gen_ai.chat и tool.execute до github.checks. Передавать trace context через очередь. Убирать чувствительные атрибуты до экспорта.

| Метрики | Как использовать |
|---|---|
| llm_requests_total{provider,model,status}, llm_request_duration_seconds | Счётчик по попыткам и гистограмма задержек. Избегать произвольных пользовательских имён моделей. |
| allowance_used{provider,window,metric}, allowance_exhausted_total | По умолчанию максимальный процент активных окон в группе. Детализация user_id доступна через приватный контур с контролем доступа и ограничения числа рядов. |
| circuit_breaker_state{provider}, fallback_triggered_total | 0 закрыт, 1 открыт, 2 проба. Считать отдельно фактическую смену и предложение. |
| tool_calls_total, dev_commits_total, dev_prs_created_total | Для внешних эффектов увеличивать после подтверждения уникального действия. |
| dev_test_runs_total{status}, dev_ci_failed_total, dev_proactive_offers_total{type} | Отличать локальный тест, удалённую проверку и запрос решения пользователя. |

AlertManager получает события через outbox и правила `deploy/alerts.yml`. CircuitBreakerOpen срабатывает после пяти минут непрерывного открытия, AllowanceHigh после минуты выше 90%, CIFailed при новой ошибке CI, HighLatency при p95 выше 20 секунд в течение 10 минут. Отдельные уведомления 80%, 95% и 100% ограничены ключом `user, group, bucket, reset_at, threshold, channel`. Если время сброса неизвестно, используется версия наблюдаемого периода с короткой арендой, без вымышленного времени на панели. По умолчанию включён in-app. Email, Telegram и Discord включаются только для подтверждённого адресата. Не пересылать исходники, логи проверок и сведения о других владельцах.

Аудит фиксирует `login`, `logout`, `provider_connected`, `provider_disconnected`, `allowance_exhausted`, `fallback_triggered`, `dev_commit`, `dev_pr_created`, `dev_test_failed`, `proactive_offer_sent`, `proactive_offer_accepted`, `team_task_started`, `team_task_completed`, `circuit_breaker_open` и `alert_triggered`.

### 8.2. Кэш

Для чистого текстового запроса создать ключ из владельца, области полномочий, провайдера, версии модели, полного упорядоченного диалога, схем инструментов, параметров генерации и версии системных инструкций. При зависимости от кода добавить SHA. Убрать только незначимые различия сериализации JSON. Произвольные пробелы в исходном коде могут быть значимы.

Сначала искать точное совпадение с TTL один час. Затем единственный исполнитель захватывает SET NX PX со случайным владельцем. Остальные ждут ограниченное время и повторно читают результат. Продление и удаление блокировки требуют проверки владельца через Lua. Ошибки, незавершённые ответы и внешние эффекты не кэшируются. Семантический поиск по умолчанию выключен. Для чистых справочных ответов возможен порог 0,94 с предварительной фильтрацией прав и области данных. Provider caching включается только там, где он поддерживается конкретным профилем. Для Anthropic это cache_control, для совместимого OpenAI API — prompt_cache_key.

### 8.3. HTTP и OpenAPI

Отдельный crate `gateway` создаёт маршруты и документ через `#[utoipa::path]` и `OpenApiRouter::split_for_parts`. Из корня проекта в POSIX-оболочке можно выполнить следующие команды.

```sh
cargo run --manifest-path gateway/Cargo.toml -- export > openapi.generated.json
python tests/contract.py openapi.generated.json
cargo run --locked -- serve
```

Снимок `openapi.json` и таблица ниже описывают целевой API. Пакет gateway теперь служит для экспорта проектного контракта. Рабочий сервер запускается из корневого пакета командой `cargo run --locked -- serve` и отдаёт `desktop-openapi.json` по пути `/openapi.json`.

| Метод и путь | Назначение | Результат целевого API |
|---|---|---|
| GET /auth/github, GET /auth/github/callback | Создать и завершить транзакцию входа | 302, 303 |
| POST /auth/refresh, POST /auth/logout | Обновление или отзыв сессии | 200, 204 |
| GET /api/providers, POST /api/providers | Список и проверка ключа | 200, 201 |
| PATCH /api/providers/{id}, DELETE /api/providers/{id} | Изменение и отключение | 200, 204 |
| POST /api/providers/oauth/start | Разрешённый поток отдельного провайдера | 200 или 403 |
| GET /api/quota | Сводка окон текущего владельца | 200 |
| POST /api/chat/stream | SSE и отмена при разрыве | 200, 429 или 503 |
| POST /api/dev/tasks, GET /api/dev/tasks/{id} | Постановка задачи и чтение шага | 202, 200 |
| GET /api/offers, POST /api/offers/{id} | Уведомления и решение | 200 |
| GET /api/teams, POST /api/teams | Список и создание команды | 200, 201 |
| GET /api/legal/{document} | Зарезервировано | 501 |

Пример целевого ответа на запрос квоты

```json
[{"provider":"groq","group_id":17,"bucket":"tokens","window":"minute",
  "metric":"tokens","percent_used":95.0,"reset_at":"2030-01-01T00:01:00Z",
  "source":"header"}]
```

### 8.4. Проверки перед развёртыванием

| Уровень | Что проверено локально | Что нужно выполнить на стенде |
|---|---|---|
| Ядро | 35 тестов Rust на Windows, 19 JSON-примеров в одном из тестов, rustfmt, Clippy и демодиалог | Сетевая проверка DeepSeek и Groq, таймауты и прерывания реального потока |
| Резервы | 100 задач при вместимости 7, отмена и опоздавший ответ | Lua на Redis, потеря соединения после dispatch, аварийное переключение |
| Доступ | Разделение категорий прав и защита зашифрованного секрета от подмены | OAuth и JWT, параллельный refresh, подтверждение RLS на сервере |
| Репозиторий | Последовательность DevPort на заглушке, две ветки и конфликт в настоящем временном Git | GitHub App с тестовым репозиторием, обязательные статусы CI, сборка в песочнице |
| Сервис | Статическая сверка путей и схем JSON | Сборка gateway, экспорт utoipa, Compose, метрики, алерты, тест восстановления |

Рекомендуемый порядок первого запуска на отдельном стенде — пройти вход двумя пользователями, подключить два независимых тестовых профиля, получить предложение при имитации 429, закрыть поток во время вызова, воспроизвести issue с падающим тестом, остановить воркер после push и проверить восстановление без дубликата PR. В последнюю очередь проверить блокировку слияния при смене SHA. До прохождения этих проверок автоматический режим остаётся выключенным.

## 9. Первичные источники

Проверять применимость перед каждым включением нового профиля. Наличие адаптера или поля в чужом ответе само по себе не подтверждает доступ к сервису.

- [Anthropic · ограничения аутентификации Claude Code](https://code.claude.com/docs/en/legal-and-compliance) и [официальные заголовки API](https://platform.claude.com/docs/en/api/rate-limits).
- [OpenAI · Sign in with ChatGPT для локального клиента](https://developers.openai.com/siwc/token-sharing-open-source), [условия Responses API](https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations), [Codex App Server](https://developers.openai.com/codex/app-server/).
- [GitHub · OAuth Apps](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps), [выдача installation access token](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app), [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700.html).
- [DeepSeek · параллельные запросы](https://api-docs.deepseek.com/quick_start/rate_limit/), [Groq · окна и заголовки](https://console.groq.com/docs/rate-limits), [Gemini · проект и время сброса](https://ai.google.dev/gemini-api/docs/rate-limits).
- [Qwen · очередь](https://www.alibabacloud.com/help/en/model-studio/rate-limiting-best-practices), [Qwen · квоты моделей](https://docs.modelstudio.console.alibabacloud.com/en/model-studio/list-quotas), [Z.AI · коды ответов](https://docs.z.ai/api-reference/api-code).
- [Redis · атомарное выполнение Lua](https://redis.io/docs/latest/develop/programmability/eval-intro/), [Docker · границы доступа к демону](https://docs.docker.com/engine/security/).
- [genai](https://docs.rs/genai/latest/genai/), [oauthkit](https://docs.rs/oauthkit/latest/oauthkit/), [rig-multiagent](https://docs.rs/rig-multiagent/latest/rig_multiagent/), [utoipa-axum](https://docs.rs/utoipa-axum/0.2.0/utoipa_axum/).

## Приложение А. Конфигурация целевого сервиса

`config.yaml`

```yaml
# Целевые настройки сервиса. Демонстрационный CLI работает без этого файла.
auth:
  provider: "github"
  client_id_env: "GITHUB_CLIENT_ID"
  client_secret_env: "GITHUB_CLIENT_SECRET"
  callback: "https://relay.example.org/auth/github/callback"
  scopes: ["read:user","user:email"]
  pkce: "S256"
  state_ttl_seconds: 300
  jwt:
    issuer: "relay"
    audience: "relay-api"
    algorithm: "EdDSA"
    signing_key_ref: "vault://relay/signing/current"
    access_ttl_seconds: 1200
    refresh_ttl_seconds: 2592000
    rotate: true
  cookie:
    secure: true
    http_only: true
    same_site: "Lax"
    path: "/"
providers:
  claude:
    mode: "oauth_subscription"
    enabled: false
    policy: "external_unmodified_client_only"
    import_session: false
  codex:
    mode: "oauth_subscription"
    enabled: false
    transport: "responses_api"
    integration: "authorized_chatgpt_plan"
    usage_source: "account/rateLimits/read"
    stream: true
    store: false
  deepseek:
    mode: "api_key"
    enabled: true
    transport: "chat_completions"
    model: "deepseek-flash"
    base_url: "https://api.deepseek.com"
    group_by: "account_model"
    max_concurrency: 2
  groq:
    mode: "api_key"
    enabled: true
    transport: "chat_completions"
    model: "openai/gpt-oss-20b"
    base_url: "https://api.groq.com/openai/v1"
    group_by: "organization_model"
  gemini:
    mode: "api_key"
    enabled: false
    transport: "chat_completions"
    model: "${GEMINI_MODEL}"
    base_url: "https://generativelanguage.googleapis.com/v1beta/openai"
    profile: "free"
    group_by: "project_model"
    local_guard:
      rpm: 5
      rpd: 25
      reset_zone: "America/Los_Angeles"
  qwen:
    mode: "api_key"
    enabled: false
    transport: "chat_completions"
    model: "${QWEN_MODEL}"
    base_url: "https://dashscope-us.aliyuncs.com/compatible-mode/v1"
    region: "us"
    quota_path: "/api/v1/models/limits"
    queue_wait_seconds: 5
  zai:
    mode: "api_key"
    enabled: false
    transport: "chat_completions"
    model: "${ZAI_MODEL}"
    base_url: "https://api.z.ai/api/paas/v4"
  anthropic:
    mode: "api_key"
    enabled: false
    transport: "anthropic_messages"
    model: "${ANTHROPIC_MODEL}"
    base_url: "https://api.anthropic.com/v1"
  together:
    mode: "api_key"
    enabled: false
    transport: "chat_completions"
    model: "${TOGETHER_MODEL}"
    base_url: "https://api.together.xyz/v1"
  xai:
    mode: "api_key"
    enabled: false
    transport: "chat_completions"
    model: "${XAI_MODEL}"
    base_url: "https://api.x.ai/v1"
  perplexity:
    mode: "api_key"
    enabled: false
    transport: "chat_completions"
    model: "${PERPLEXITY_MODEL}"
    base_url: "https://api.perplexity.ai"
fallback_providers:
  order: ["deepseek","groq","gemini","qwen","zai","codex"]
  auto_fallback: false
  min_switch_reset_seconds: 3
  selection: "least_used"
  require_same_capabilities: true
  tools_only: true
allowance:
  store: "redis"
  key_prefix: "relay:v1"
  retention_seconds: 3456000
  windows: ["minute","five_hour","daily","weekly","monthly"]
  metrics: ["requests","tokens","allowance"]
  local_defaults:
    rpm: 5
    rpd: 100
  notify_at_percent: [80,95,100]
  unknown_after_dispatch: "retain_until_reset"
  on_redis_failure: "deny"
  max_attempts: 3
  retry:
    base_ms: 250
    cap_ms: 30000
    jitter: "full"
  breaker:
    window: 20
    failure_ratio: 0.5
    cooldown_seconds: 60
    half_open_requests: 1
agent:
  max_steps: 12
  max_calls: 16
  timeout_seconds: 60
  context_soft_ratio: 0.8
  memory:
    root: "/data/users"
    index: "fts5"
    summary: true
    profile_opt_in: true
  skills:
    trigger_calls: 5
    progressive: true
    create_draft: true
  cache:
    exact_ttl_seconds: 3600
    scope: "user"
    semantic: false
    similarity: 0.94
    side_effects: false
    single_flight: true
tools:
  terminal:
    sandbox: "docker"
    profiles: ["test","fmt","lint","build","smoke"]
  execute_code:
    sandbox: "docker"
    language: "python"
    rpc_allow: ["read_file","search_files"]
    max_rpc: 32
    stdout_bytes: 16384
  file:
    max_bytes: 65536
    allow_symlinks: false
  browser:
    enabled: false
  timeout_seconds: 120
toolsets:
  terminal: ["terminal","process"]
  file: ["read_file","write_file","patch","search_files"]
  browser: ["browser_exec","browser_cdp","browser_dialog"]
  code_execution: ["execute_code"]
  dev: ["git","gh","run_tests","lint","install_deps","run_app","gitleaks","ask_user"]
  multi_agent: ["delegate_task","team_status","handoff"]
security:
  kms_ref_env: "MASTER_ENCRYPTION_KEY"
  kms_key_version: 1
  cipher: "AES-256-GCM"
  authz: "deny_by_default"
  outside_workspace: "deny"
  dangerous: "require_confirmation"
  redact_secrets: true
  sandbox:
    network: "none"
    read_only_root: true
    unprivileged: true
    no_new_privileges: true
    drop_caps: ["ALL"]
    cpu: 2
    memory_mib: 2048
    pids_limit: 128
    pool: 3
mcp_servers:
  github:
    enabled: false
    transport: "stdio"
    tools: ["issue_read","pull_request_read"]
observability:
  log: "json"
  prometheus:
    path: "/metrics"
    bind: "127.0.0.1:9091"
  otel:
    endpoint_env: "OTEL_EXPORTER_OTLP_ENDPOINT"
    service_name: "relay"
  alerts: ["CircuitBreakerOpen","AllowanceHigh","CIFailed","HighLatency"]
  channels:
    in_app: true
    email: false
    telegram: false
    discord: false
dev:
  enabled: true
  self_hosting: true
  sandbox: "docker"
  workspace: "/workspace/agent"
  auto_mode: false
  proactive:
    offer_on_start: true
    notify_new_issues: true
    notify_stale_prs: true
    notify_failed_ci: true
    notify_release_ready: true
    stale_hours: 72
  github:
    repo: "owner/agent"
    auth: "github_app"
    installation_id_env: "DEV_INSTALLATION_ID"
    token_env: "DEV_GITHUB_TOKEN"
    branch_protection:
      main: "pr_only"
      force_push: false
    limits:
      max_prs_per_day: 5
      max_commits_per_hour: 20
  test_command: ["cargo","test","--locked","--offline"]
  lint_commands: [["cargo","clippy","--locked","--offline","--all-targets","--","-D","warnings"],["cargo","fmt","--check"]]
  install_command: ["cargo","build","--locked","--offline"]
  commit:
    conventional: true
    atomic: true
  pr:
    draft_if_incomplete: true
    self_review: true
    secret_scan: true
    require_approval: true
  max_repair_rounds: 3
multi_agent:
  enabled: true
  engine: "rig-multiagent"
  pattern: "graph"
  worktree_root: "/workspace/trees"
  max_parallel: 3
  team_state: "postgres"
  merge: "sequential"
  swarm: false
  roles:
    architect: "groq"
    implementer: "deepseek"
    tester: "qwen"
    reviewer: "groq"
```

## Приложение Б. Схема PostgreSQL

`migrations/0001_init.sql`

```sql
BEGIN;
CREATE TABLE users (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 github_id bigint NOT NULL UNIQUE CHECK(github_id>0),
 login text NOT NULL, email text, github_token_enc bytea, github_nonce bytea,
 github_key_version integer, consent_version text, consent_at timestamptz,
 created_at timestamptz NOT NULL DEFAULT now(),
 CHECK ((github_token_enc IS NULL AND github_nonce IS NULL AND github_key_version IS NULL) OR
 (github_token_enc IS NOT NULL AND github_nonce IS NOT NULL AND octet_length(github_nonce)=12 AND github_key_version IS NOT NULL))
);
CREATE TABLE user_keys (
 user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
 version integer NOT NULL CHECK(version>0), wrapped_key bytea NOT NULL,
 kms_ref text NOT NULL, active boolean NOT NULL DEFAULT false,
 PRIMARY KEY(user_id,version)
);
CREATE UNIQUE INDEX one_active_key ON user_keys(user_id) WHERE active;
CREATE TABLE sessions (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
 expires_at timestamptz NOT NULL, revoked_at timestamptz, created_at timestamptz NOT NULL DEFAULT now(),
 UNIQUE (user_id,id), CHECK(expires_at>created_at)
);
CREATE TABLE refresh_tokens (
 digest bytea PRIMARY KEY CHECK(octet_length(digest)=32), user_id bigint NOT NULL,
 session_id uuid NOT NULL, issued_at timestamptz NOT NULL DEFAULT now(),
 expires_at timestamptz NOT NULL, used_at timestamptz, revoked_at timestamptz,
 FOREIGN KEY(user_id,session_id) REFERENCES sessions(user_id,id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX active_refresh ON refresh_tokens(session_id) WHERE used_at IS NULL AND revoked_at IS NULL;
CREATE TABLE quota_groups (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
 provider text NOT NULL, scope_ref text NOT NULL, UNIQUE(user_id,provider,scope_ref), UNIQUE(user_id,provider,id)
);
CREATE TABLE user_providers (
 id bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, user_id bigint NOT NULL, provider text NOT NULL, group_id bigint NOT NULL,
 mode text NOT NULL CHECK(mode IN ('api_key','oauth_subscription')), label text NOT NULL,
 secret_enc bytea NOT NULL, nonce bytea NOT NULL CHECK(octet_length(nonce)=12), key_version integer NOT NULL,
 status text NOT NULL CHECK(status IN ('connected','invalid','degraded','disabled')),
 health text NOT NULL DEFAULT 'unknown' CHECK(health IN ('unknown','healthy','degraded')),
 quota_state text NOT NULL DEFAULT 'unknown' CHECK(quota_state IN ('unknown','available','exhausted')),
 reset_at timestamptz, error_code text, enabled boolean NOT NULL DEFAULT false,
 priority integer NOT NULL DEFAULT 10, updated_at timestamptz NOT NULL DEFAULT now(),
 UNIQUE (user_id,id), UNIQUE(user_id,key_version,nonce),
 FOREIGN KEY(user_id,provider,group_id) REFERENCES quota_groups(user_id,provider,id) ON DELETE CASCADE,
 FOREIGN KEY(user_id,key_version) REFERENCES user_keys(user_id,version) ON DELETE CASCADE,
 CHECK (NOT enabled OR status IN ('connected','degraded'))
);
CREATE TABLE allowance_windows (
 user_id bigint NOT NULL,provider text NOT NULL,group_id bigint NOT NULL, bucket text NOT NULL,
 window_kind text NOT NULL, metric text NOT NULL CHECK(metric IN ('requests','tokens','allowance')),
 percent_used numeric(6,3) CHECK(percent_used BETWEEN 0 AND 100), reset_at timestamptz,
 source text NOT NULL CHECK(source IN ('header','app_server','local','provider','import')),
 observed_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(user_id,provider,group_id,bucket,window_kind,metric,source),
 FOREIGN KEY(user_id,provider,group_id) REFERENCES quota_groups(user_id,provider,id) ON DELETE CASCADE
);
CREATE TABLE skills (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), user_id bigint REFERENCES users ON DELETE CASCADE,
 scope text NOT NULL CHECK(scope IN ('global','user')), slug text NOT NULL, body text NOT NULL,
 approved boolean NOT NULL DEFAULT false, revision integer NOT NULL DEFAULT 1,
 CHECK((scope='global')=(user_id IS NULL)), UNIQUE NULLS NOT DISTINCT(user_id,slug)
);
CREATE TABLE repositories (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
 github_repo_id bigint NOT NULL, installation_ref text NOT NULL, role text NOT NULL CHECK(role IN ('member','maintainer','owner')),
 auto_mode boolean NOT NULL DEFAULT false, UNIQUE(user_id,id), UNIQUE(user_id,github_repo_id)
);
CREATE TABLE teams (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
 name text NOT NULL, UNIQUE(user_id,id)
);
CREATE TABLE team_members (
 user_id bigint NOT NULL, team_id uuid NOT NULL, member_id uuid NOT NULL DEFAULT gen_random_uuid(),
 role text NOT NULL CHECK(role IN ('architect','implementer','reviewer','tester')),
 credential_id bigint NOT NULL, model text NOT NULL, PRIMARY KEY(team_id,member_id),
 FOREIGN KEY(user_id,team_id) REFERENCES teams(user_id,id) ON DELETE CASCADE,
 FOREIGN KEY(user_id,credential_id) REFERENCES user_providers(user_id,id) ON DELETE CASCADE
);
CREATE TABLE dev_tasks (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, user_id bigint NOT NULL,repo_id bigint NOT NULL, issue_id bigint NOT NULL CHECK(issue_id>0),
 team_id uuid, dedupe_key text NOT NULL, state text NOT NULL DEFAULT 'pending'
 CHECK(state IN ('pending','running','waiting','done','failed','dead','cancelled')),
 step text NOT NULL DEFAULT 'issue', base_sha text, head_sha text, branch text, pr_number integer, attempts integer NOT NULL DEFAULT 0,
 lease_until timestamptz, fence bigint NOT NULL DEFAULT 0, run_after timestamptz NOT NULL DEFAULT now(), last_error_code text,
 UNIQUE(user_id,id), UNIQUE(user_id,repo_id,dedupe_key),
 FOREIGN KEY(user_id,repo_id) REFERENCES repositories(user_id,id) ON DELETE CASCADE,
 FOREIGN KEY(user_id,team_id) REFERENCES teams(user_id,id) ON DELETE SET NULL (team_id)
);
CREATE INDEX claim_tasks ON dev_tasks(state,run_after,lease_until);
CREATE TABLE team_state (
 user_id bigint NOT NULL, task_id bigint NOT NULL,seq bigint GENERATED ALWAYS AS IDENTITY,
 event text NOT NULL, payload jsonb NOT NULL DEFAULT '{}', created_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(task_id,seq), FOREIGN KEY(user_id,task_id) REFERENCES dev_tasks(user_id,id) ON DELETE CASCADE
);
CREATE TABLE proactive_offers (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),user_id bigint NOT NULL,repo_id bigint NOT NULL,
 event_key text NOT NULL, kind text NOT NULL, status text NOT NULL DEFAULT 'pending'
 CHECK(status IN ('pending','accepted','declined','expired')),created_at timestamptz NOT NULL DEFAULT now(),
 expires_at timestamptz, UNIQUE(user_id,repo_id,event_key),
 FOREIGN KEY(user_id,repo_id) REFERENCES repositories(user_id,id) ON DELETE CASCADE
);
CREATE TABLE outbox (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
 dedupe_key text NOT NULL,channel text NOT NULL,event text NOT NULL,payload jsonb NOT NULL DEFAULT '{}',
 ready_at timestamptz NOT NULL DEFAULT now(),sent_at timestamptz,attempts integer NOT NULL DEFAULT 0,
 UNIQUE(user_id,channel,dedupe_key)
);
CREATE TABLE audit_log (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, user_id bigint REFERENCES users ON DELETE SET NULL,
 event text NOT NULL, occurred_at timestamptz NOT NULL DEFAULT now(), correlation_id uuid, result_code integer
);
CREATE FUNCTION scrub_audit() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.user_id IS NULL THEN NEW.correlation_id:=NULL; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER scrub_actor BEFORE UPDATE OF user_id ON audit_log FOR EACH ROW EXECUTE FUNCTION scrub_audit();
CREATE FUNCTION app_user_id() RETURNS bigint LANGUAGE sql STABLE AS $$
 SELECT NULLIF(current_setting('app.user_id',true),'')::bigint
$$;
ALTER TABLE users ENABLE ROW LEVEL SECURITY;
CREATE POLICY own_profile ON users USING(id=app_user_id()) WITH CHECK(id=app_user_id());
DO $$
DECLARE tab text;
BEGIN
 FOREACH tab IN ARRAY ARRAY['user_keys','sessions','refresh_tokens','quota_groups','user_providers','allowance_windows','skills','repositories','teams','team_members','dev_tasks','team_state','proactive_offers','outbox','audit_log']
 LOOP
  EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',tab);
  EXECUTE format('CREATE POLICY own_rows ON %I USING(user_id=app_user_id()) WITH CHECK(user_id=app_user_id())',tab);
 END LOOP;
END $$;
CREATE POLICY public_skills ON skills FOR SELECT USING(scope='global' AND approved);
COMMIT;
```

## Приложение В. Атомарные резервы

`redis/allowance.lua`

```lua
-- KEYS: receipt, cooldown, then one counter per metric + duration + epoch.
-- ARGV: verb, receipt retention seconds, then (limit, amount, reset_epoch, 'r'|'t') per counter.
-- settle takes actual tokens or '?' as ARGV[3]. cancel is allowed before dispatch.
-- All keys share one {user:provider:group} hash tag. Use a fresh receipt ID per HTTP attempt.
local op,ttl=ARGV[1],tonumber(ARGV[2])
local now=tonumber(redis.call('TIME')[1])
local function uint(n) return n and n>=0 and n<=1000000000000 and n==math.floor(n) end
if not uint(ttl) or ttl<60 or ttl>34560000 or #KEYS<3 or #KEYS>18 then return redis.error_reply('bad contract') end
local seen={}
for _,key in ipairs(KEYS) do
 if seen[key] then return redis.error_reply('duplicate key') end
 seen[key]=true
end
local old=redis.call('GET',KEYS[1])
local r=old and cjson.decode(old) or { state='held', rows={} }
local function save()
 redis.call('SET',KEYS[1],cjson.encode(r),'EX',ttl)
 return {r.state,0}
end
if op=='reserve' then
 if #ARGV~=2+4*(#KEYS-2) then return redis.error_reply('bad arity') end
 local identity=cjson.encode({KEYS,ARGV})
 if old then
  if r.identity~=identity then return redis.error_reply('receipt mismatch') end
  return {r.state,0}
 end
 local cooldown=tonumber(redis.call('GET',KEYS[2]) or '0')
 if cooldown>now then return {'denied',cooldown} end
 r.identity=identity
 for i=3,#KEYS do
  local j=3+4*(i-3)
  local cap,n,t,metric=tonumber(ARGV[j]),tonumber(ARGV[j+1]),tonumber(ARGV[j+2]),ARGV[j+3]
  if not uint(cap) or not uint(n) or not uint(t) or n<1 or n>cap or t<=now or t-now>ttl or (metric~='t' and metric~='r') then return redis.error_reply('bad window') end
  local raw=redis.call('GET',KEYS[i]) or '0'
  local used=tonumber(raw)
  if not uint(used) then return redis.error_reply('bad counter') end
  if used+n>cap then return {'denied',t} end
  table.insert(r.rows,{KEYS[i],n,t,metric,used+n})
 end
 for i,row in ipairs(r.rows) do redis.call('SET',KEYS[i+2],row[5],'EXAT',row[3]) end
 return save()
end
if not old then return {'unknown',0} end
if #r.rows~=#KEYS-2 then return redis.error_reply('key count') end
for i,row in ipairs(r.rows) do if row[1]~=KEYS[i+2] then return redis.error_reply('receipt keys') end end
if op=='dispatch' then
 if r.state~='held' then return {'duplicate',0} end
 if tonumber(redis.call('GET',KEYS[2]) or '0')>now then return {'blocked',0} end
 for i,row in ipairs(r.rows) do
  if row[3]<=now or redis.call('EXISTS',KEYS[i+2])==0 then return {'expired',0} end
 end
 r.state='sent'
 return save()
end
if r.state=='final' or r.state=='cancelled' then return {r.state,0} end
if op=='cancel' and r.state~='held' then return {'uncertain',0} end
if op~='cancel' and (op~='settle' or r.state~='sent' or (ARGV[3]~='?' and not uint(tonumber(ARGV[3])))) then return redis.error_reply('bad transition') end
local changes={}
for i,row in ipairs(r.rows) do
 if row[3]>now then
  local used=tonumber(redis.call('GET',KEYS[i+2]))
  if not uint(used) or used<row[2] then return redis.error_reply('counter missing') end
  local keep=row[2]
  if op=='cancel' then keep=0 elseif row[4]=='t' then keep=tonumber(ARGV[3]) or keep end
  changes[i]=used-row[2]+keep
 end
end
for i,n in pairs(changes) do redis.call('SET',KEYS[i+2],n,'EXAT',r.rows[i][3]) end
r.state=op=='cancel' and 'cancelled' or 'final'
return save()
```

## Приложение Г. Блокировка до сброса

`redis/block.lua`

```lua
-- Pass the scope's cooldown key and an absolute Unix deadline.
local proposed=tonumber(ARGV[1])
local now=tonumber(redis.call('TIME')[1])
if not proposed or proposed<=now or proposed~=math.floor(proposed) or proposed>now+34560000 then return redis.error_reply('bad deadline') end
local deadline=math.max(proposed,tonumber(redis.call('GET',KEYS[1]) or '0'))
redis.call('SET',KEYS[1],deadline,'EXAT',deadline)
return deadline
```
