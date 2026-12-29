# Quadro

Браузер на Rust по `DESIGN.md`. Движок системный: WebView2 (Chromium) на Windows, WebKitGTK на Linux.

## Сборка

Windows 10/11 x64, нужен [Rust](https://rustup.rs):

    cargo build --release

Рядом с `quadro.exe` должен лежать `WebView2Loader.dll`, если собираешь под `x86_64-pc-windows-gnu` (для MSVC он вшивается сам).

Установщик собирает `scripts/pack.sh <quadro.exe> <WebView2Loader.dll> <куда>`: сам скачает ядро [Xray v26.7.11](https://github.com/XTLS/Xray-core/releases/tag/v26.7.11), сверит его сумму, ужмёт геобазы и запустит [NSIS 3](https://nsis.sourceforge.io).

## Как выпустить новую версию

1. Поменяй `version` в `Cargo.toml` и допиши раздел в `CHANGELOG.md`.
2. Загрузи изменения в `main`.
3. На странице Releases нажми Draft a new release, впиши новый тег, например `v0.3.1`, и нажми Publish release. Или отправь тег из консоли: `git tag v0.3.1 && git push origin v0.3.1`.

GitHub Actions сам прогонит тесты, соберёт установщик и опубликует релиз. Установленные браузеры найдут его за несколько часов. Репозиторий должен быть открытым: иначе браузер не сможет скачать обновление.

Linux (Ubuntu 24.04): `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev build-essential`, затем `cargo build --release`.

Проверки: `cargo test`.

## Запуск

    quadro [--incognito] [--profile ПАПКА] [адрес…]

Профиль: `%LOCALAPPDATA%\Quadro` на Windows, `~/.local/share/Quadro` на Linux. Если программа упала, причина лежит там в `crash.log`.

## Где что

| Файл | Что внутри |
|---|---|
| `src/app.rs` | окна, вкладки, команды |
| `src/plat/windows.rs`, `linux.rs` | работа с движком |
| `src/ext.rs`, `src/app_ext.rs`, `ui/ext_shim.js` | расширения |
| `src/net.rs` | адресная строка, список блокировки |
| `src/vpn/` | VPN и прокси: шлюз (`gate.rs`), ядро и подписки (`mod.rs`), разбор ссылок и конфиг из Quadro VPN |
| `src/theme.rs` | цветовые темы: чтобы добавить свою, допиши строку в `PALETTES` |
| `ui/` | интерфейс |
| `installer/quadro.nsi` | установщик |

## Как работает VPN

    вкладки → шлюз 127.0.0.1 → напрямую | xray → сервер | никуда, если VPN оборвался

Конфиг с ключами уходит ядру через stdin. Серверы лежат в `vpn.json` в профиле.

Проверка конфигов настоящим ядром: `QUADRO_XRAY=путь/к/xray cargo test`.

Шрифты Manrope и Unbounded — OFL, значки Material Symbols — Apache 2.0, тексты лицензий в `ui/fonts`.
