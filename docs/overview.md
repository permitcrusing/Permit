# Relay · self-hosted агент разработки на Rust

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
