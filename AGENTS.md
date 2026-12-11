# AGENTS.md

Инструкции для AI-агентов и людей, работающих в репозитории `zapret-hub`.

## О проекте

`zapret-hub` — desktop-приложение (Rust + GPUI Kit), которое показывает статус
`zapret2` на Linux и Windows: активность сервиса, PID/версию движка (`nfqws2`
или `winws2`), путь к конфигу и время последней проверки, управляет сервисом,
хранит стратегии обхода, проверяет доступность целей через активный движок и
запускает встроенный MTProto WebSocket-прокси `tg-ws-proxy` для Telegram.
Платформенные различия собраны в `Platform` и `paths` ядра: systemd/sudo на
Linux, `sc.exe`/UAC на Windows.

## Структура

- `src/main.rs` — точка входа: single-instance сокет, запуск трея и окна.
- `src/app/` — UI по модулям: `mod.rs` (состояние `ZapretHub` и конструктор),
  `engine.rs`, `strategies.rs`, `hosts.rs`, `telegram.rs`, `settings.rs`,
  `shell.rs` (сайдбар и `Render`), `tray_actions.rs`, `tasks.rs` (блокирующая
  работа), `hypr.rs` (Hyprland), `check_modal.rs` (модалка проверки) и
  `model.rs`; общие импорты — `prelude.rs`.
- `src/tray/` — системный трей: `unix.rs` — адаптеры StatusNotifierItem/
  DBusMenu, `windows.rs` — нативный Win32 Shell_NotifyIcon с popup-меню.
  Меню и его действия описаны в ядре.
- `crates/core/` (`zapret-hub-core`) — логика без зависимостей от GPUI по
  модулям: `platform`/`paths`/`engine`/`manifest`/`runtime`/`engine_bundle`,
  `command`/`status`/`traffic`, `strategy`/`catalog`/`sandbox`, `checks`/`hosts`,
  `settings`/`instance`/`tray`/`theme`/`autostart`, `telegram` и `install`; unit-тесты — в
  `tests/` (по модулям, общие заглушки в `tests/common.rs`).
- `engines/zapret2-windows/` — вендоренная сборка Flowseal для Windows:
  `winws2.exe`, WinDivert, списки, Lua, `strategies/*.strategy` с `--wf-*`
  фильтрами, лицензия и сведения об источнике.
- `engines/tg-ws-proxy/` — вендоренный пакет Flowseal `tg-ws-proxy` (MIT),
  который запускает вкладка **Telegram**; релизные архивы содержат собранный
  Nuitka-бинарник `tg-ws-proxy` (`tg-ws-proxy.exe` на Windows), Python для него
  не требуется.
- `AGENTS.md` — этот файл.

Правило разделения: если код можно проверить без окна — он должен жить в
`crates/core`, а не в `main.rs`.

## Обязательные правила

1. **Весь новый функционал обязан быть покрыт тестами.**
   - Любая новая функция, ветка, парсер, форматтер, константа поведения или
     изменение существующего поведения сопровождается тестами в том же
     изменении.
   - Исправление бага начинается с теста, воспроизводящего баг; тест должен
     падать до фикса и проходить после.
   - Изменение без тестов на новый код считается незавершённым.
   - Нельзя удалять, отключать или ослаблять тесты, чтобы «позеленить» сборку.
     Если тест устарел — обновите его вместе с поведением и объясните причину.
2. **Тесты должны быть детерминированными и изолированными.**
   - Не запускайте реальные `systemctl`, `pgrep`, `date`, `nfqws2` и не
     обращайтесь к сети из тестов.
   - Внешние команды в тестах подменяются через trait `CommandRunner`
     (см. `Stub` в `crates/core/src/lib.rs`).
   - Тесты не должны требовать root-прав, systemd или установленного zapret2.
3. **Логика отделена от UI.**
   - Новую проверяемую логику добавляйте в `zapret-hub-core` с публичным API и
     тестами; в `main.rs` оставляйте только вызовы и отрисовку.
   - `crates/core` не должен зависеть от `gpui-kit` или других GUI-крейтов.
4. **Публичное поведение документируется.**
   - Новые публичные элементы ядра получают doc-комментарии.
   - Изменения поведения отражаются в `README.md`.

## Команды

```bash
cargo test -p zapret-hub-core    # быстрые тесты логики (основная проверка)
cargo test --workspace           # всё, включая GUI-крейт (долго: компилирует GPUI)
cargo check -p zapret-hub        # проверка типов UI-крейта
cargo clippy -p zapret-hub-core --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run                        # запуск приложения
```

Перед завершением задачи обязательно должны проходить:

```bash
cargo test -p zapret-hub-core
cargo clippy -p zapret-hub-core --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Definition of Done

- [ ] Новый функционал покрыт тестами (позитивные и негативные сценарии).
- [ ] `cargo test -p zapret-hub-core` проходит.
- [ ] `cargo clippy -p zapret-hub-core --all-targets -- -D warnings` проходит.
- [ ] `cargo fmt --all -- --check` проходит.
- [ ] Затронутая документация (`README.md`, doc-комментарии) обновлена.
