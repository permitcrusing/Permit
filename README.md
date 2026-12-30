# Permit!

Локальное приложение для подключения аккаунтов ИИ через браузер. Пароль остаётся на странице сервиса.

## Исходники и запуск

[Открыть ветку с приложением](https://github.com/permitcrusing/Permit/tree/feature/permit-account-login) · [Инструкция](https://github.com/permitcrusing/Permit/blob/feature/permit-account-login/README.md) · [Скачать исходники](https://github.com/permitcrusing/Permit/archive/refs/heads/feature/permit-account-login.zip)

Для запуска чата понадобится Node.js 22 или новее. Для работы с файлами проекта собери встроенное ядро на Rust.

```sh
git clone --branch feature/permit-account-login https://github.com/permitcrusing/Permit.git
cd Permit
npm start
```

Список моделей зависит от прав подключённого аккаунта. Для Gemini нужен клиент Google OAuth Desktop, для Qwen — Qwen Code с поддержкой входа через подписку.
