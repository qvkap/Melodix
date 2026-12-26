# Melodix для десктопа на Rust

Ветка `rust-rewrite` содержит самостоятельное приложение. Интерфейс — Slint 1.19.1, воспроизведение — `libmpv`, теги — `lofty`, системное управление — `souvlaki`. Для запуска не нужны Node.js, npm и Electron. Исходники React/Electron и проекты Android/iOS оставлены для сравнения и мобильных сборок.

## Запуск

Понадобятся актуальный стабильный Rust с Cargo, компилятор C, `pkg-config`, библиотека `libmpv` с заголовками и на Linux — D-Bus, OpenGL, Wayland или X11 и портал для диалогов выбора файлов. Для поиска и сетевого воспроизведения установите актуальный `yt-dlp` в `PATH`.

```sh
# Debian / Ubuntu
sudo apt install build-essential pkg-config libmpv-dev libdbus-1-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev xdg-desktop-portal yt-dlp
git clone --branch rust-rewrite https://github.com/qvkap/Melodix.git
cd Melodix
cargo run --locked
```

Можно сразу передать папку или несколько файлов: `cargo run --locked -- ~/Music`. Для оптимизированного бинарника — `cargo build --release --locked`, затем `./target/release/melodix`.

## Использование

- Добавьте файлы или папки в разделе «Мои файлы» или перетащите их в окно. Сканер проходит до четырёх уровней подпапок и пропускает скрытые каталоги. Поддерживаются MP3, FLAC, WAV, M4A, OGG, AAC, Opus и WMA. Чтение тегов и декодирование зависят от формата и сборки библиотек.
- Нажмите на строку трека, чтобы начать воспроизведение. Видимый список станет очередью. `Пробел` переключает паузу, `←` и `→` перематывают на 5 секунд. Кнопка `♥` меняет избранное, меню `•••` добавляет трек в очередь или плейлист. Удаление из списка не удаляет файл с диска.
- Нажмите на обложку в нижней панели, чтобы развернуть плеер. `Esc` вернёт к списку. В настройках можно выбрать акцентный цвет и отключить фон в цвет обложки.
- Синхронный текст берётся из одноимённого `.lrc` рядом с аудио или из тегов. Нажатие на строку перематывает запись. В настройках можно разрешить поиск текста по исполнителю и названию в LRCLIB и отдельно передачу текста в Google для перевода на язык интерфейса. Оба сервиса по умолчанию выключены.
- Поиск использует YouTube и резервный SoundCloud через `yt-dlp`. Импорт поддерживает публичные ссылки на Spotify, Apple Music, Яндекс Музыку и YouTube с параметром `list`. Для первых трёх импортируются названия и исполнители: при воспроизведении поиск по этим данным может подобрать другую запись. Используйте доступные вам материалы. Работа зависит от доступности сервисов и их текущей разметки.
- Last.fm включается в настройках. `LASTFM_API_KEY`, `LASTFM_SECRET` и `LASTFM_SESSION_KEY` читаются из окружения процесса. Для запросов и поиска можно задать адрес прокси. Проксирование самого потока в libmpv ограничено HTTP. Вводите адрес без учётных данных: настройки лежат в открытом JSON.

Библиотека, очередь, история и настройки хранятся отдельно: на Linux — `${XDG_CONFIG_HOME:-~/.config}/melodix-rust/library.json`. Версия на Electron использует другой профиль. Автоматического переноса данных нет.

## Проверка

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo build --locked --example parity
cargo install rust-anything --version 6.4.0 --locked
rust-anything app replay . --build target/debug/examples/parity
```

[`rust-anything`](https://github.com/erkamyaman/rust-anything) сравнивает 11 функций `src/utils.ts` с Rust через два адаптера из `verification/`. В `rust/app-cases/` сохранены входы и вывод оригинала. Сценарии охватывают разбор обычного и расширенного LRC, тайминги, паузы, активную строку, формат времени, склонения, очистку названий, исполнителей, фильтрацию и обложки. Погрешность для дробных значений — `1e-12`. Для повторной записи эталона из TypeScript нужен Node.js 24+:

```sh
rust-anything analyze .
rust-anything app record . --no-traps --normalize json --float-tolerance 1e-12 --inputs verification/cases.jsonl -- node --disable-warning=ExperimentalWarning verification/original.mjs
```

Сравнение ограничено этими функциями. Отдельные Rust-тесты используют временную медиатеку, тестовые ответы сервисов, программную отрисовку Slint и WAV с тишиной через `ao=null` без звуковой карты.

## Интерфейс

Разметка находится в `native/ui/`. `build.rs` компилирует её и встраивает в приложение шрифт [Inter 4.1](ui/fonts/LICENSE.txt) и значки [Material UI](ui/material/LICENSE) из `@mui/icons-material`. Связь с плеером и медиатекой описана в `native/app/ui.rs`.

Для визуальной проверки без доступа к личной библиотеке в `verification/preview.slint` есть примеры с вымышленными данными: `HomePreview`, `LibraryPreview`, `LyricsPreview`, `SettingsPreview` и `PlaylistsPreview`. Пример для `slint-viewer` 1.19.1:

```sh
slint-viewer --edition 1.19 --component LyricsPreview --size 1280x800 verification/preview.slint
```

Проверено на Linux. Версия на Rust пока не воспроизводит весь дизайн и все настройки Electron, отдельный онлайн-каталог альбомов и исполнителей, автообновления или мобильный интерфейс. Инсталляторы и релизы из основного README относятся к исходной версии.
