<p align="center">
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset=".github/brand/mobile-dark.png">
  <source media="(max-width: 600px)" srcset=".github/brand/mobile.png">
  <source media="(prefers-color-scheme: dark)" srcset=".github/brand/banner-dark.png">
  <img width="100%" src=".github/brand/banner.png" alt="Permit! 0.3 — ChatGPT, Gemini и Qwen в одном окне. Локальный клиент с входом через браузер без ручного ввода API-ключей.">
</picture>
</p>

<p align="center">
  <a href="https://github.com/permitcrusing/Permit/archive/refs/heads/feature/permit-account-login.zip"><img src=".github/brand/download.png" alt="Скачать исходники в ZIP" width="95"></a>
  <a href="https://github.com/permitcrusing/Permit/tree/feature/permit-account-login"><img src=".github/brand/code.png" alt="Исходный код" width="65"></a>
  <a href="https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/docs/guide.md"><img src=".github/brand/guide.png" alt="Инструкция по настройке" width="108"></a>
</p>

**Permit!** показывает ответы в одной ленте, а контекст хранит отдельно для каждого сервиса. При переключении с ChatGPT на Gemini переписка и файлы из ChatGPT не передаются в Gemini.

## Быстрый старт

Для чата нужен [Node.js 22 или новее](https://nodejs.org/). Код версии 0.3 лежит в [отдельной ветке](https://github.com/permitcrusing/Permit/tree/feature/permit-account-login).

```sh
git clone https://github.com/permitcrusing/Permit.git
cd Permit
git switch feature/permit-account-login
npm start
```

**В Windows** можно [скачать ZIP с исходниками](https://github.com/permitcrusing/Permit/archive/refs/heads/feature/permit-account-login.zip), распаковать его и запустить `Permit.cmd`. Оставьте консоль открытой на время работы.

1. В окне Permit! нажмите **Подключить аккаунт** и выберите сервис.
2. На сайте сервиса войдите в свой аккаунт и подтвердите доступ. Пароль вводите только там.
3. Вернитесь в Permit! и отправьте сообщение. Чтобы сменить модель, нажмите **•••** рядом с аккаунтом.

Для проверки без входа отправьте `/check`. Команда работает локально.

<details>
<summary><strong>Посмотреть интерфейс Permit!</strong></summary>

<br>
<img width="100%" src=".github/brand/workspace.png" alt="Стартовый экран Permit! в Windows. Слева находятся аккаунты и автопереход, по центру — подключение, диагностика и файлы проекта.">

На снимке показана версия для Windows с файловым ядром на Rust.

</details>

## Подключение сервисов

Для каждого сервиса доступно одно подключение. Список моделей зависит от прав аккаунта.

| Сервис | Что понадобится |
| --- | --- |
| **ChatGPT** | Аккаунт с доступом к моделям ChatGPT в сторонних приложениях. |
| **Gemini** | Проект Google Cloud с включённым Gemini API и [клиентом OAuth Desktop](https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/docs/guide.md#google-gemini). Одной подписки Gemini недостаточно. |
| **Qwen** | [Qwen Code](https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/docs/guide.md#qwen) с поддержкой входа через подписку и аккаунт Qwen Plus или Pro. |

## Работа с данными

- **Запросы.** Клиент работает на вашем компьютере. Текст сообщения получает выбранный облачный сервис. Permit! хранит в памяти до 12 последних сообщений для каждого сервиса.
- **Вложения.** Перед отправкой файла Permit! запрашивает подтверждение. Запрос с вложением не добавляется в контекст и не перенаправляется другим сервисам.
- **Автопереход.** По умолчанию выключен. Если его включить и сервис исчерпает лимит до начала ответа (ошибка 429), Permit! отправит следующему сервису только текст последнего запроса.

<details>
<summary><strong>Как включить работу с файлами проекта</strong></summary>

Установите [Rust](https://rustup.rs/), остановите клиент сочетанием Ctrl+C и выполните две команды в папке проекта.

```sh
cargo build --locked --release
npm start
```

Ядро Relay выполняет команды локально. Введите `/files`, чтобы увидеть доступные файлы, `/read README.md` для чтения или `/stats` для статистики. Эти команды не обращаются к моделям.

</details>

---

[Если не удаётся войти](https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/docs/guide.md#когда-что-то-не-получается) · [Хранение данных](https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/docs/guide.md#что-и-где-хранится) · [Разработка и тесты](https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/docs/guide.md#локальные-команды-и-разработка) · [Сообщить об ошибке](https://github.com/permitcrusing/Permit/issues/new)
