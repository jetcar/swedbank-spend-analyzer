# MCP

После запуска:

```text
docker compose up -d --build
```

MCP endpoint:

```text
http://localhost:8001/mcp
```

Для MCP-клиента с поддержкой Streamable HTTP укажи этот URL.
В production сервер отвечает OAuth challenge, публикует protected-resource metadata
на `/.well-known/oauth-protected-resource/mcp` и направляет клиента в Passi.
Полученный Passi access token имеет audience `https://finance.passi.cloud/mcp`;
MCP передаёт тот же bearer token в REST API. Подпись, issuer, audience, срок действия,
scope `email` и разрешённый email проверяются на обеих границах.

MCP требует Passi OAuth и при локальном запуске. Режим `PASSI_AUTH_ENABLED=0`
разрешает только локальную разработку REST API; привилегированного MCP fallback нет.

Доступные операции:

- подключение и статус Swedbank;
- синхронизация;
- список счетов и включение/выключение наблюдения;
- операции и расходы;
- месячные категории, бюджет, иконка, включение, удаление;
- назначение и split трат;
- сводка и группировка по дням.

`start_bank_authorization` возвращает `/connect` на публичном адресе приложения.
Его нужно открыть в браузере и войти через Passi: это привязывает банковский callback
к инициировавшему браузеру и владельцу данных. После этого можно вызвать
`get_connection_status` и `sync_transactions`.

## Тестовые операции и автообновление

Демо запускается через `/auth/demo`: данные хранятся только в памяти и истекают
в полночь UTC. Прежние Python-команды `app.seed_demo` и `app.categorize_demo`
не входят в Rust-образ. Для проверок используется отдельная локальная PostgreSQL
с синтетическими записями — см. [проверки миграции](docs/rust-typescript-migration.md).

`GET /api/events` — поток SSE с событием `changed` и пустым JSON `{}`.
Триггеры PostgreSQL на счетах, операциях, категориях и split-частях отправляют
уведомление после commit, включая прямой импорт и изменения через MCP.
Откат транзакции не отправляет уведомления. Подписка создаётся до первого события;
после переподключения фронтенд заново загружает актуальные данные.
События объединяются, пока выполняется загрузка; неудачная загрузка повторяется.
Открытая форма split и активное поле ввода откладывают автоматическую перерисовку
до завершения редактирования. Выбранная категория, фильтр и раскрытые дни сохраняются.
Каждая открытая страница занимает отдельное соединение PostgreSQL для LISTEN.
Авторизация перепроверяется перед уведомлением и каждые 15 секунд; после выхода
или истечения сессии поток отправляет `expired` и закрывается.

Проверки:

```powershell
rtk npm test
Set-Location backend
# TEST_DATABASE_URL должен указывать только на отдельную тестовую базу.
rtk cargo test --locked --all-targets -- --include-ignored
```

Основание реализации: [PostgreSQL NOTIFY](https://www.postgresql.org/docs/16/sql-notify.html),
[SQLx PgListener](https://docs.rs/sqlx/0.8.6/sqlx/postgres/struct.PgListener.html),
[Axum SSE](https://docs.rs/axum/0.8.9/axum/response/sse/index.html).

Сервис слушает только локальный Docker-порт, проверяет Bearer-токен, Host и Origin.
Не публикуй `8001` наружу: входная авторизация дополняет, а не заменяет сетевую изоляцию.
