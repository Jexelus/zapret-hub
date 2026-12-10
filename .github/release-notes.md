## zapret-hub 0.1.0

Первый релиз: управление zapret2, изолированные проверки стратегий, вкладка Hosts,
встроенный Telegram MTProto-прокси, системный трей и автоматическая установка
zapret2.

### Установка

1. Скачайте `zapret-hub-0.1.0-linux-x86_64.tar.gz` и проверьте контрольную сумму:

   ```bash
   sha256sum -c zapret-hub-0.1.0-linux-x86_64.tar.gz.sha256
   ```

2. Распакуйте архив:

   ```bash
   tar -xzf zapret-hub-0.1.0-linux-x86_64.tar.gz
   cd zapret-hub-0.1.0-linux-x86_64
   ```

3. Запустите приложение:

   ```bash
   ./zapret-hub
   ```

Каталог `engines/` должен лежать рядом с бинарником — в архиве он уже на месте.

### Требования

- Linux x86_64 с systemd (glibc 2.35 или новее, как в Ubuntu 22.04);
- Wayland или X11;
- `nftables` или `iptables` для zapret2;
- права root для установки/управления сервисом: приложение использует
  `sudo -n`, при недоступности — `pkexec`.

Если zapret2 ещё не установлен, вкладка **Engine settings** покажет карточку
**Install zapret2**. Приложение скопирует встроенный runtime в `/opt/zapret2`,
создаст конфиг и запустит `zapret2.service`.

### Стратегии

Набор стратегий по умолчанию загружается из
[Jexelus/zapret-hub-strategies](https://github.com/Jexelus/zapret-hub-strategies).
Во вкладке **Strategies** поле URL уже заполнено; кнопка **Load** обновляет
набор.
