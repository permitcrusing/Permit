## 6. Self-hosting и управление репозиторием

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
