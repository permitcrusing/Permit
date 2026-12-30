## 5. Диалог, SSE и инструменты

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
