# zapret-hub

Небольшое десктопное приложение (Rust + [GPUI Kit](https://gpui-kit.com)) для
управления [zapret2](https://github.com/bol-van/zapret2) на Linux и Windows.

[![CI](https://github.com/Jexelus/zapret-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/Jexelus/zapret-hub/actions/workflows/ci.yml)

[English version](README.en.md)

## Скриншоты

<details>
<summary>Показать скриншоты</summary>

### Engine settings

![Engine settings](docs/screenshots/engine.png)

### Strategies

![Strategies](docs/screenshots/strategies.png)

### Hosts

![Hosts](docs/screenshots/hosts.png)

### Telegram

![Telegram](docs/screenshots/telegram.png)

### Settings

![Settings](docs/screenshots/settings.png)

</details>

## Что умеет

Вкладка **Engine settings** — главная панель:

- живой график **трафика ядра**: суммарная пропускная способность всех
  не-loopback интерфейсов, выборка из `/proc/net/dev` каждые 2 с за последние
  3 минуты, ниже — текущие скорости Down/Up;
- **управление systemd**: `Start`, `Stop` и `Restart` выполняют
  `systemctl <action> <unit>` в фоновом потоке. Ошибки прав и polkit
  показываются прямо в интерфейсе, а не теряются;
- **проверки целей** для запущенного движка: HTTP, TLS 1.2, TLS 1.3 и ping по
  адресам из `check/targets.txt`, со статусами `OK` / `SSL` / `UNSUP` /
  `ERROR`. Пока идёт проверка, кнопка показывает спиннер, а прошлые результаты
  очищаются, чтобы не оставалось устаревших зелёных отметок. Карточка и нижняя
  информационная панель показывают, какую стратегию сейчас загружает конфиг;
- закреплённая внизу карточка со **стратегией**, **версией**, путём к активному
  **конфигу** и временем **последней проверки**;
- автообновление каждые 2 с.

Вкладка **Strategies** показывает по карточке на каждый пресет:

- 24 встроенных пресета Flowseal, а также загрузчик git-репозитория, который
  по умолчанию указывает на
  [`Jexelus/zapret-hub-strategies`](https://github.com/Jexelus/zapret-hub-strategies)
  и обновляет набор в пользовательском кэше;
- у каждой карточки есть кнопка **Check**, которая запускает пресет против
  целевых адресов в изолированном network namespace. Модалка открывается сразу
  и показывает пробы по мере поступления; **Switch to strategy** устанавливает
  пресет и перезапускает сервис. Пока проверка идёт, **Check** на карточке
  превращается в **Cancel**, а в модалке есть **Отменить проверку**. **Switch**
  на карточке применяет пресет сразу, без проверки. **Check all** прогоняет
  пресеты по очереди и обновляет каждую карточку по ходу; рядом с ней во время
  серии появляется **Cancel**, отменяющий всю проверку;
- клик по карточке разворачивает полный набор опций `nfqws2`.

Вкладка **Hosts** перечисляет файлы списков хостов и IP, используемые
пресетами, и открывает любой из них в текстовом редакторе с кнопками `Save` и
`Reload`. Сохранённые списки также копируются в применённый runtime
(`<config dir>/zapret-hub/lists`); чтобы сервис их подхватил, его нужно
перезапустить (`Restart` на вкладке Engine или в меню трея).

Вкладка **Telegram** запускает встроенный MTProto WebSocket-прокси
[Flowseal tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy):

- `Start`, `Stop` и `Restart` управляют прокси. Прокси входит в скачиваемый
  bundle движка: это готовый бинарник `tg-ws-proxy` (`tg-ws-proxy.exe` на
  Windows), поэтому Python и виртуальное окружение не нужны; вывод прокси
  показывается в live-логе. Если бинарника ещё нет, кнопка **Download proxy**
  скачивает bundle (см. раздел «Движки по требованию»). На Linux уже запущенный
  прокси (например, после перезапуска приложения или падения) находится по
  командной строке в `/proc` и подхватывается, поэтому `Stop` и `Restart`
  продолжают работать. На Windows прокси всегда остаётся дочерним процессом
  приложения: он добавляется в job object, который завершает его вместе с
  приложением (включая аварийное), а `Stop` снимает всё дерево процессов через
  `taskkill /T /F`;
- карточка **Connection** редактирует host, port, secret и необязательный
  Fake TLS domain. Настройки хранятся в
  `$XDG_CONFIG_HOME/zapret-hub/tg-proxy.conf` (на Windows —
  `%APPDATA%\zapret-hub\tg-proxy.conf`); `Regenerate secret` создаёт новый
  32-символьный MTProto secret, а `Copy link` и `Open in Telegram` используют
  получившуюся ссылку `tg://proxy`. Включите прокси в Telegram → Settings →
  Advanced → Connection type → Proxy или импортируйте ссылку;
- `Install dependencies` нужен только сборкам из исходников без бинарника:
  он создаёт виртуальное окружение в `$XDG_DATA_HOME/zapret-hub/tg-ws-proxy/venv`
  (на Windows — `%LOCALAPPDATA%\zapret-hub\tg-ws-proxy\venv`) через `uv`, если
  он есть, иначе `python3 -m venv` (`python -m venv` на Windows), и
  устанавливает вендоренный `requirements.txt`. Если бинарник найден, кнопка
  скрыта, а карточка **Runtime** показывает **Proxy binary** вместо **Python
  environment**.

Прокси работает как вместе с zapret2, так и без него.

### Движки по требованию

Standalone-исполняемый файл не требует папок рядом с собой. Если каталог
`engines/` не найден, вкладка **Engine** показывает карточку **Engine files are
not downloaded** с кнопкой **Download engine**, а вкладка **Telegram** — кнопку
**Download proxy** (обе скачивают один bundle). Архив для текущей версии и
платформы берётся из GitHub Releases и распаковывается в
`%TEMP%\zapret-hub\engines` (Linux: `/tmp/zapret-hub/engines`). Bundle содержит
движок, стратегии, списки хостов и бинарник прокси.

После **Install service** движок копируется в постоянное место
(`C:\ProgramData\zapret` на Windows, `/opt/zapret2` на Linux), поэтому очистка
временного каталога не ломает службу. Если временные файлы всё же удалены,
кнопка загрузки появится снова; установленная служба продолжит работать. Для
зеркала можно задать переменную `ZAPRET_HUB_ENGINE_BUNDLE_URL` — полный URL
архива для скачивания. Если Windows не может проверить отзыв TLS-сертификата
(`CRYPT_E_REVOCATION_OFFLINE`), загрузка автоматически повторяется без этой
проверки.

Вкладка **Settings** разделена на категории **Appearance**, **Language**,
**Window**, **Startup** и **Paths** (в русском интерфейсе — **Оформление**,
**Язык**, **Окно**, **Автозапуск** и **Пути**). **Language** переключает язык
интерфейса между **English** и **Русский**: выбор сразу применяется к окну и
меню трея и сохраняется в `$XDG_CONFIG_HOME/zapret-hub/settings` как
`language = en` или `language = ru` (по умолчанию — English). **Appearance**
предлагает темы `System`, `Light` и `Dark`: приложение стартует в **System** и
следует светлой/тёмной теме рабочего стола (в том числе изменениям во время
работы). **Window** содержит **Close to
tray** — закрытие окна оставляет приложение работать в системном трее.
**Startup** объединяет автозапуск: **Start with the system** (при входе в
систему: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` на Windows и
XDG-файл `$XDG_CONFIG_HOME/autostart/zapret-hub.desktop` на Linux) и **Start
Telegram proxy on launch** — прокси запускается вместе с приложением;
переключатель доступен только при включённом автозапуске приложения. В **Paths**
кнопки **Open** открывают папку движка, папку стратегий и папку watchdog-лога, а
также показан полный путь к файлу `/tmp/zapret-hub/watchdog.log`. Здесь же
можно задать свои пути (кнопка **Apply**; пустое поле или **Auto** возвращают
автоматический выбор):

- **Custom engine folder** — папка движка с `engine.conf` или корень с папками
  движков; она проверяется первой, остальные пути поиска остаются запасными.
  Путь сохраняется в настройках как `engine_path`;
- **Custom strategies folder** — папка с `*.strategy` или репозиторий с
  подпапкой `strategies/`; её пресеты имеют приоритет над встроенными и
  кэшированным репозиторием. Путь сохраняется как `strategies_path`;
- **Logs folder** — папка, куда пишется `watchdog.log`; при смене watchdog
  сразу переключается на `<папка>/watchdog.log`, включая panic hook. Путь
  сохраняется как `log_dir` (по умолчанию `/tmp/zapret-hub`).

Начальный `~` в путях раскрывается в домашний каталог. До установки службы
папка движка и стратегий по умолчанию — загруженный bundle, после **Install
service** — постоянный каталог (`C:\ProgramData\zapret` или `/opt/zapret2`).

## Запуск

### Из релиза

Готовые сборки лежат в [Releases](https://github.com/Jexelus/zapret-hub/releases).
Архив `zapret-hub-<version>-linux-x86_64.tar.gz` содержит бинарник и каталог
`engines/`; каталог можно удалить — приложение предложит скачать bundle в
`/tmp/zapret-hub/engines`:

```bash
tar -xzf zapret-hub-0.1.0-linux-x86_64.tar.gz
cd zapret-hub-0.1.0-linux-x86_64
./zapret-hub
```

Требуется Linux x86_64 с systemd и Wayland или X11. Для установки и управления
сервисом нужны права root: приложение использует `sudo -n`, при недоступности —
`pkexec`. Контрольная сумма архива лежит рядом в файле `.sha256`.

### Arch Linux (AUR)

Пакет `zapret-hub-bin` публикуется в AUR (имя `zapret-hub` уже занято другим,
не связанным приложением):

```bash
yay -S zapret-hub-bin
```

Пока регистрация новых аккаунтов в AUR закрыта, тот же пакет публикуется в
собственном pacman-репозитории на GitHub Pages (ветка `gh-pages`). Добавьте
репозиторий одной командой:

```bash
grep -q '^\[zapret-hub\]' /etc/pacman.conf || printf '\n[zapret-hub]\nSigLevel = Optional TrustAll\nServer = https://jexelus.github.io/zapret-hub/$arch\n' | sudo tee -a /etc/pacman.conf
```

затем `sudo pacman -Sy && yay -S zapret-hub-bin` (или
`sudo pacman -S zapret-hub-bin`). Обновления приходят как обычно:
`yay -Syu` или `sudo pacman -Syu zapret-hub-bin`. Готовый `.pkg.tar.zst` также
прикрепляется к каждому релизу — его можно поставить через
`sudo pacman -U ./zapret-hub-bin-*-x86_64.pkg.tar.zst`. Пакет ставит бинарник и
`engines/` в `/opt/zapret-hub`, симлинк `/usr/bin/zapret-hub`, `.desktop`-файл и
иконку.

### Из исходников

```bash
cd ~/Projects/zapret-hub
cargo run
```

Проект закреплён на Rust 1.100.0 через `rust-toolchain.toml` (в этой версии
`gpui-pre-macros` собирается на stable); rustup установит нужный toolchain
автоматически. Первая сборка компилирует GPUI и его зависимости, поэтому
занимает время.

## Windows

Windows-сборки публикуются в [Releases](https://github.com/Jexelus/zapret-hub/releases).
Основной вариант — отдельный `zapret-hub.exe` без папок: движок, стратегии и
прокси скачиваются кнопкой в `%TEMP%\zapret-hub\engines`, а при установке
службы копируются в `C:\ProgramData\zapret`. Zip
`zapret-hub-<версия>-windows-x86_64.zip` с готовым `engines/` остаётся для
офлайн-установки. Уже работают:

- вендоренная сборка Flowseal в `engines/zapret2-windows/`: `winws2.exe`,
  `cygwin1.dll`, WinDivert, списки, Lua и 24 пресета с `--wf-*` фильтрами;
- определение статуса через `tasklist` (процесс `winws2.exe`); версия берётся
  из `version.txt`, потому что `winws2.exe` требует прав администратора даже
  для `--version`;
- **Install service** копирует движок в `C:\ProgramData\zapret` и создаёт
  службу `zapret` с выбранным пресетом;
- **Switch** обновляет `binPath` службы и перезапускает её одним запросом UAC,
  а при ошибке возвращает предыдущий `strategy.args`;
- `Start` / `Stop` / `Restart` через `sc.exe` с запросом прав администратора;
- проверки целей с Windows-флагами `curl` и `ping`;
- проверки стратегий: скрипт на время останавливает службу, запускает каждый
  пресет, параллельно пробует цели и возвращает службу в исходное состояние
  (один запрос UAC);
- график трафика из `GetIfTable2` (все не-loopback интерфейсы);
- системный трей: иконка в области уведомлений, меню **Open** / Start / Stop /
  Restart / **Strategies** / Quit и **Close to tray**;
- автозапуск при входе в систему через
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`;
- единственный экземпляр через именованные mutex/event;
- настройки и данные в `%APPDATA%\zapret-hub` и
  `%LOCALAPPDATA%\zapret-hub`.

Ограничения:

- проверка стратегий на время останавливает службу `zapret` и требует UAC;
- Telegram-прокси всегда остаётся дочерним процессом приложения: внешний
  процесс не подхватывается и завершается вместе с приложением.

Запись `strategy.args` хранится в `%LOCALAPPDATA%\zapret-hub`, поэтому сам
бандл движка может быть доступен только на чтение. Подробности — в
[`engines/zapret2-windows/README.md`](engines/zapret2-windows/README.md).

Логику ядра можно проверить и на Windows:

```bash
cargo test -p zapret-hub-core
```

## Встроенный движок

`engines/zapret2/` содержит **zapret2 v1.0.8** из
[bol-van/zapret2](https://github.com/bol-van/zapret2) как движок DPI-обхода по
умолчанию: бинарник `nfqws2` для Linux x86_64, лицензию MIT и сведения об
источнике. Приложение читает `engines/<id>/engine.conf` и откатывается к
системной установке (`/opt/zapret2`), если бандл не найден.

Другие движки добавляются как `engines/<id>/engine.conf`; выберите нужный через
`ZAPRET_HUB_ENGINE=<id>` или укажите другой каталог бандла в
`ZAPRET_HUB_ENGINE_DIR`. Формат манифеста описан в
[`engines/README.md`](engines/README.md).

Если zapret2 в системе не установлен, вкладка **Engine settings** показывает
карточку установки. Кнопка **Install zapret2**:

- копирует встроенный runtime (`nfqws2`, блобы, Lua-хелперы и списки) в
  `/opt/zapret2`;
- устанавливает upstream init-скрипты, хелперы `ipset/` (`create_ipset.sh`,
  `def.sh`), которые создают nft-множества для правил файрвола, и unit
  `zapret2.service`;
- генерирует `/opt/zapret2/config` из пресета `flowseal-general-alt` и
  определяет WAN-интерфейс по маршруту по умолчанию;
- включает и запускает сервис (через `sudo -n` или `pkexec`).

Существующий `/opt/zapret2/config` не перезаписывается. Если установка
неполная (нет бинарника, конфига или unit), карточка предлагает её починить.

## Встроенные стратегии

`engines/zapret2/strategies/*.strategy` содержит пресеты стратегий, которые
показывает приложение. Каждый файл — небольшой манифест `key = value`; обратный
слэш `\` в конце строки продолжает длинное значение на следующей:

```ini
id = flowseal-general-alt
name = Flowseal ALT
description = Profile set from Flowseal's general (ALT).bat
args = --lua-init=@<LUA>/blobs.lua --lua-init=@<LUA>/zapret-lib.lua \
    --filter-tcp=443 --hostlist=<LISTS>/list-general.txt \
    --payload=tls_client_hello --lua-desync=fake:blob=fake_default_tls
```

В комплекте 24 пресета `flowseal-general*` — все наборы профилей
`general*.bat` из
[Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
(General, ALT, ALT2–ALT14, EXP, Fake TLS Auto, Simple Fake и их варианты).
Удалены Windows-only фильтры `--wf-*` и игровые профили, а пути к спискам и Lua
используют плейсхолдеры `<LISTS>`, `<LUA>` и `<BIN>`. Стартовые пресеты
`default`, `tls-only` и `http-only` удалены: они не отрабатывали как надо.
Актуальный набор загружается и обновляется из
[Jexelus/zapret-hub-strategies](https://github.com/Jexelus/zapret-hub-strategies).
На Windows вендоренные пресеты остаются в приоритете при совпадении id: они
содержат обязательные фильтры `--wf-*`, которых нет в общем репозитории.

В том же каталоге лежат списки хостов Flowseal (`lists/`), Lua-хелперы и блобы
фейковых пакетов (`lua/`, `bin/`), а также список целей по умолчанию
(`check/targets.txt`). Полный формат, структура репозитория и происхождение
описаны в [`engines/README.md`](engines/README.md) и
[`engines/zapret2/SOURCE-flowseal.md`](engines/zapret2/SOURCE-flowseal.md).

### Загрузка стратегий из git

Карточка **Strategies** уже заполнена URL
`https://github.com/Jexelus/zapret-hub-strategies` по умолчанию. Приложение
делает неглубокий клон в `$XDG_CACHE_HOME/zapret-hub/strategies` (или
`~/.cache/...`) либо сбрасывает существующий checkout на удалённую вершину при
последующих загрузках. При старте приложение читает уже склонированный кэш без
обращения к сети, поэтому обновлённый набор сохраняется между запусками;
кнопка **Load** обновляет его. Файлы стратегий читаются из `strategies/`, если
такой каталог есть, иначе из корня репозитория. Пресеты из репозитория
переопределяют встроенные с тем же id; остальной встроенный набор остаётся
доступен.

## Проверка целей

Кнопка **Run check** на вкладке **Engine settings** проверяет каждый адрес из
`check/targets.txt`:

- для записей `NAME = "https://host"` выполняются HTTP/1.1, TLS 1.2 и TLS 1.3
  запросы через `curl` плюс ICMP ping;
- для записей `NAME = "PING:1.2.3.4"` выполняется только ping.

Классификация повторяет `utils/test zapret.ps1` из Flowseal: ошибки сертификата
и DNS-подмены становятся `SSL`, неподдерживаемые опции curl/TLS — `UNSUP`,
успешные запросы — `OK`, остальное — `ERROR`. Прокси не используется, у каждого
запроса таймаут 5 с.

Проверки идут против **того движка, который запущен сейчас**; карточка
показывает, какую стратегию загружает конфиг.

## Изолированные проверки стратегий

Каждая кнопка **Check** на карточке стратегии запускает пресет, не затрагивая
активный:

1. Приложение копирует бинарник движка, Lua-хелперы и списки во временный
   каталог и записывает развёрнутые аргументы пресета по одному на строку.
2. `check/run-strategy.sh` запускается от root (`sudo -n`, с откатом на
   `pkexec`).
3. Скрипт создаёт одноразовый network namespace с парой veth и NAT и ставит в
   очередь HTTP/TLS трафик внутри этого namespace. Отдельный `nfqws2`
   запускается **в том же namespace** на своём NFQUEUE, потому что очереди
   NFQUEUE привязаны к network namespace. Имена хостов резолвятся на хосте и
   закрепляются через `curl --resolve`, так как из namespace недоступен
   `127.0.0.53` от `systemd-resolved`.
4. Подсеть песочницы помечается `0x40000000`, поэтому запущенный на хосте
   zapret2 пропускает эти пакеты. Активная стратегия продолжает работать без
   изменений.
5. Каждая цель проходит те же проверки HTTP / TLS 1.2 / TLS 1.3, что и обычная
   проверка, затем namespace, правила и `nfqws2` удаляются.

**Check all** повторяет это для каждого пресета последовательно в одном запуске
песочницы и может занять несколько минут. Каждая карточка обновляется сразу
после завершения своего пресета — результаты видны независимо, не дожидаясь
конца всей серии. Итог на карточке — число успешных проб, например `36/36 OK`.

Проверку можно отменить как для одного пресета, так и для всей серии: во время
**Check** кнопка на карточке меняется на **Cancel**, в модалке появляется
**Отменить проверку**, а рядом с **Check all** — кнопка **Cancel**. Уже
завершённые пресеты сохраняют результат, незавершённые помечаются как
«отменено». На Linux скрипту отправляется `SIGTERM`, и его `trap cleanup`
удаляет network namespace, правила nftables и `nfqws2`; на Windows повышенный
скрипт не прерывается снаружи, а доигрывает с восстановлением службы, пока
интерфейс уже показывает отмену.

Root нужен для создания namespace и временной очереди nftables. Приложение
сначала пробует `sudo -n` без пароля, затем `pkexec`; ошибки обоих показываются
в интерфейсе. Скрипт проверки лежит в
[`engines/zapret2/check/run-strategy.sh`](engines/zapret2/check/run-strategy.sh).

## Применение стратегии

Проверка одной стратегии сразу открывает модалку с живым списком проб. Кнопка
**Switch to strategy** устанавливает этот пресет:

1. Приложение копирует runtime движка и записывает аргументы пресета,
   развёрнутые относительно постоянного каталога рядом с конфигом
   (`<config dir>/zapret-hub`).
2. `check/apply-strategy.sh` запускается от root (`sudo -n`, с откатом на
   `pkexec`). Он устанавливает runtime, копирует блобы фейковых пакетов в
   каталог, из которого запускается zapret2 (`$ZAPRET_BASE/nfq2`), и в цель
   канонической симлинки, проверяет аргументы через `nfqws2 --dry-run`, делает
   резервную копию конфига и переписывает `NFQWS2_OPT`.
3. Скрипт перезапускает systemd-юнит. Если перезапуск не удался, он
   восстанавливает резервную копию и запускает предыдущую конфигурацию.

Кнопка **Cancel** закрывает модалку после проверки (во время проверки она
отменяет её), не трогая сервис. На каждой карточке также есть **Switch**, который
применяет пресет сразу, без проверки. **Check all** не открывает модалку;
счётчики на карточках обновляются по ходу пакетного прогона.

## Watchdog-лог

Ошибки подключений и проверок складываются в `/tmp/zapret-hub/watchdog.log`
(на Windows — `%TEMP%\zapret-hub\watchdog.log`; папку можно изменить в
**Settings → Paths**). Каждая запись содержит
UTC-время, тип (`connection`, `check`, `panic` или `lifecycle`), контекст,
подробности (stderr/сообщение ошибки); у записей об ошибках есть полный
backtrace, снятый в момент ошибки, а информационные записи `lifecycle` его не
содержат. Символы в release-сборке не удаляются, чтобы в backtrace были имена
функций. Пишутся:

- потери соединений: обрыв службы между опросами, аварийный выход Telegram-прокси,
  ошибки запуска/остановки прокси и сервиса;
- ошибки проверок и тестов: неудачные пробы целей, проваленные проверки стратегий,
  ошибки применения стратегии, загрузки репозитория стратегий и установки;
- необработанные паники — через установленный panic hook.

Лог ограничен одной неделей: при каждой записи (и при запуске приложения) блоки
старше 7 суток удаляются целиком вместе с их backtrace. Файл создаётся
автоматически вместе с каталогом.

## Системный трей и единственный экземпляр

zapret-hub регистрирует StatusNotifierItem, поэтому его иконка появляется в
панели Ryoku (или в любом другом StatusNotifier-хосте). Клик по иконке
открывает окно; меню по правой кнопке предлагает:

- **Open zapret-hub**;
- текущее состояние `zapret2` и быстрые действия **Start** / **Stop** /
  **Restart** (через `sudo -n` без пароля, с откатом на `pkexec`);
- подменю **Strategies** со всеми пресетами; активный отмечен, клик по другому
  сразу применяет его;
- **Quit zapret-hub**.

Закрытие окна сворачивает его в трей, если включён **Close to tray** (по
умолчанию). На Hyprland, где тайловые окна игнорируют xdg-запрос на
сворачивание, окно переносится на отдельный workspace `special:zapret-hub` и
возвращается на прежний workspace при открытии. Настройка хранится в
`$XDG_CONFIG_HOME/zapret-hub/settings`. Если StatusNotifier-хост недоступен,
настройка игнорируется, и закрытие окна завершает приложение.

На Windows используется нативный `Shell_NotifyIconW` с тем же меню и тем же
каналом действий. Иконка добавляется скрытым top-level окном (это нужно, чтобы
меню корректно закрывалось по клику вне его) и восстанавливается после
перезапуска Explorer (`TaskbarCreated`). Если иконку не удалось добавить,
**Close to tray** не скрывает окно, чтобы приложение не осталось без доступа к
нему.

Одновременно работает только один экземпляр. На Linux второй запуск
подключается к сокету работающего экземпляра
(`$XDG_RUNTIME_DIR/zapret-hub-<user>.sock`), просит показать окно и завершается.
На Windows для этого используются именованные mutex и auto-reset event. На
Hyprland приложение также использует `hyprctl`, чтобы сфокусировать своё окно,
если xdg-activation отклонён.

## Текущий охват

Бинарник движка, его манифест, встроенные пресеты стратегий и их списки
поставляются вместе с приложением. Проверенный пресет можно применить к живому
сервису `nfqws2` (см. выше); предыдущий конфиг сохраняется рядом как резервная
копия.

На Windows приложение создаёт службу `zapret` с вендоренным `winws2.exe`,
переключает пресеты через `binPath` службы, проверяет их с временной
остановкой службы и работает из системного трея.

## Планы

- Показ последних строк `journalctl -u zapret2`.
- Переключение отдельных профилей (Discord, QUIC, медиа-порты).
- Готовая Windows-сборка в релизах и подпись бинарника.

## Благодарности

- **zapret / zapret2** — [bol-van](https://github.com/bol-van/zapret2).
  Встроенный движок, Lua-хелперы и оригинальные техники DPI-обхода.
- **Стратегии и списки хостов** —
  [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
  (MIT). Пресеты `flowseal-*`, `lists/`, `lua/`, блобы фейковых пакетов и
  `check/targets.txt` адаптированы из этого проекта. Сведения об источнике и
  лицензия лежат в
  [`engines/zapret2/SOURCE-flowseal.md`](engines/zapret2/SOURCE-flowseal.md) и
  [`engines/zapret2/LICENSE-flowseal.txt`](engines/zapret2/LICENSE-flowseal.txt).
  Windows-сборка (`winws2.exe`, WinDivert, списки, Lua) лежит в
  [`engines/zapret2-windows/`](engines/zapret2-windows/); лицензия WinDivert
  (LGPLv3/GPLv2) описана в `LICENSE-flowseal.txt` и `SOURCE-flowseal.md`.
- **Механизм проверки** — проверка целей и классификация статусов повторяют
  `utils/test zapret.ps1` из Flowseal.
- **Telegram-прокси** —
  [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) (MIT).
  Вендоренный пакет `proxy/` и его лицензия лежат в
  [`engines/tg-ws-proxy/`](engines/tg-ws-proxy/).

## Тесты

Логика живёт в `crates/core` и покрыта быстрыми unit-тестами без GPUI:

```bash
cargo test -p zapret-hub-core
```

Выполнение команд абстрагировано трейтом `CommandRunner`, поэтому тесты
используют заранее заданный stdout и никогда не вызывают настоящие
`systemctl`/`pgrep`/`nfqws2`/`git`/`curl`. Тесты трафика разбирают заготовленный
текст `/proc/net/dev`; тесты проверки целей — вывод curl и ping; тесты песочницы
— вывод скрипта и готовят фейковые деревья движка. Разбор стратегий, управление
сервисом, кэш git, разбор целей, классификация статусов, модель меню трея,
сохранение настроек и сокет единственного экземпляра покрыты так же. Отдельные
тесты проверяют отмену потоковой команды (`CancelToken`) и watchdog-лог:
формат записей, наличие backtrace, обрезку записей старше недели и переходы
состояния службы, смену каталога логов, раскрытие `~`, пользовательские пути
движка/стратегий и их приоритет при загрузке.

`cargo test --workspace` дополнительно собирает и тестирует GUI-крейт
(компилирует GPUI, поэтому долго).

## Структура

- `src/main.rs` — точка входа: single-instance сокет, запуск трея и окна.
- `src/app/` — GPUI-интерфейс по модулям: `mod.rs` (состояние и конструктор),
  `engine.rs`, `strategies.rs`, `hosts.rs`, `telegram.rs`, `settings.rs`,
  `shell.rs` (сайдбар и `Render`), `tray_actions.rs`, `tasks.rs` (блокирующая
  работа), `hypr.rs` (Hyprland), `check_modal.rs` (модалка проверки
  стратегии) и `model.rs`; общие импорты — `prelude.rs`.
- `src/tray/` — системный трей: `unix.rs` — адаптеры StatusNotifierItem и
  DBusMenu, `windows.rs` — нативный `Shell_NotifyIconW` с Win32 popup-меню.
- `crates/core/` (`zapret-hub-core`) — логика без GPUI по модулям:
  `platform`/`paths`/`engine`/`manifest`/`runtime`/`engine_bundle`,
  `command`/`status`/`traffic`,
  `strategy`/`catalog`/`sandbox`, `checks`/`hosts`, `settings`/`instance`/
  `tray`/`theme`/`i18n`/`autostart`, `telegram`, `watchdog` и `install`; unit-тесты разложены по `tests/` по
  модулям (общие заглушки — в `tests/common.rs`).
- `engines/` — встроенные DPI-движки, их манифесты, пресеты стратегий, списки и
  цели проверок (по умолчанию `zapret2` и Windows-сборка в
  `engines/zapret2-windows`), а также вендоренный `tg-ws-proxy` и собранный из
  него бинарник прокси для вкладки Telegram.

## Лицензия

Код проекта распространяется по лицензии MIT — см. [`LICENSE`](LICENSE).
Вендоренные движки и прокси сохраняют собственные лицензии
(`engines/.../LICENSE*`).
