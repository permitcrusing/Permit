## 7. Команда и разрешение конфликтов

> **Статус версии 0.2**. Это проект целевой архитектуры. Реализованные функции, способ запуска и результаты проверок текущей локальной сборки указаны в [README.md](../README.md).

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
