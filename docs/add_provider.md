## 4. Подключение провайдера и окна

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
