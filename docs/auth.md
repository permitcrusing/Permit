## 3. Идентификация, права и хранение

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
