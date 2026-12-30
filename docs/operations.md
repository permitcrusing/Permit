## 8. Эксплуатация и проверка

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
