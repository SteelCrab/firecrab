<p align="center">
  <a href="https://firecrab.dev/ru/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Маленький Linux на вашем компьютере</strong><br>
  Выберите дистрибутив Linux, и он запустится. Что-то сломалось? Удалите песочницу и создайте новую. На вашем компьютере всё останется как было.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Последняя версия" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Платформы" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Лицензия" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
  <a href="https://codecov.io/gh/SteelCrab/firecrab"><img alt="Codecov" src="https://codecov.io/gh/SteelCrab/firecrab/branch/main/graph/badge.svg"></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.ko.md">한국어</a> ·
  <a href="README.ja.md">日本語</a> ·
  <a href="README.zh.md">简体中文</a> ·
  <a href="README.zh-Hant.md">繁體中文</a> ·
  <a href="README.es.md">Español</a> ·
  <a href="README.fr.md">Français</a> ·
  <a href="README.de.md">Deutsch</a> ·
  <a href="README.it.md">Italiano</a><br>
  <a href="README.pt-BR.md">Português</a> ·
  <a href="README.ru.md">Русский</a> ·
  <a href="README.pl.md">Polski</a> ·
  <a href="README.tr.md">Türkçe</a> ·
  <a href="README.ar.md">العربية</a> ·
  <a href="README.hi.md">हिन्दी</a> ·
  <a href="README.id.md">Bahasa Indonesia</a> ·
  <a href="README.vi.md">Tiếng Việt</a> ·
  <a href="README.th.md">ไทย</a>
</p>

<p align="center">
  <a href="https://firecrab.dev/ru/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Как выбрать дистрибутив Linux, открыть терминал, запустить приложения и контейнеры и дать задание ИИ-агенту в песочнице"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/ru/">Сайт</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Скачать</a> ·
  <a href="https://firecrab.dev/en/docs/">Документация (на английском)</a> ·
  <a href="CHANGELOG.md">История изменений</a>
</p>

## Что умеет Firecrab

- **Вам остаётся только выбрать.** Firecrab сам задаст имя, число процессоров и объём памяти. Введите несколько букв, и появятся подходящие образы со значками.
- **Настоящий Linux.** Каждая песочница — небольшой компьютер со своим ядром. Если одна выйдет из строя, остальные продолжат работать.
- **Настройки можно изменить позже.** Задайте другое имя песочницы, число процессоров, объём памяти или размер диска. Настройте сети и порты, выберите значок.
- **Всё одинаково на Mac, Windows и Linux.** То же приложение, те же команды, тот же Linux. Приложения для Windows и Linux пока доступны в предварительных версиях.
- **Приложения Linux в обычных окнах.** Нажмите на значок приложения в песочнице. Оно откроется в отдельном окне на вашем экране.
- **Терминалы в приложении.** Откройте песочницу во вкладке. Отдельное приложение для терминала не понадобится.
- **Контейнеры в один клик.** Образы из Docker Hub можно использовать без изменений. Когда контейнер запустится, откройте его адрес на localhost.
- **ИИ работает в песочнице.** Войдите в Codex, Claude, Cursor, GitHub Copilot или другой сервис. Выберите модель в чате. Вы можете работать в одной песочнице одновременно с агентом. Вы решаете, что ему разрешено.
- **Ключи SSH.** Создайте в приложении ключ для [подключения к песочнице](public-docs/guides/ssh-keys.md) или для подключения из песочницы к GitHub.
- **Обновления в приложении.** Firecrab сообщит о новой версии и установит её, когда вы нажмёте «Обновить». Для каждой новой функции есть короткий ролик.
- **Ваши файлы остаются снаружи.** Песочница не видит ваши фотографии, документы и пароли. Даже если вы удалите песочницу, всё останется на месте.
- **Окно, терминал или браузер.** Работайте с теми же песочницами там, где вам удобно. При подключении к серверу по SSH используйте интерфейс в терминале.
- **Наглядные схемы.** Анимация в приложении показывает, как связаны сети и хранилища.

В приложении можно настраивать расписания, сети и тома. Для каждой команды есть короткая видеоинструкция. Приложение доступно на 18 языках.

## Скачать

| Компьютер | Системные требования | Файл |
| --- | --- | --- |
| **Mac** | Apple M3 или новее, macOS 15 или новее | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (предварительная версия)** | x86_64 или arm64 с доступом к `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 или новее | [`.deb` или `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (предварительная версия)** | Intel или AMD (x64), WSL2 и аппаратная виртуализация | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

При первом запуске приложение проверит, подходит ли ваш компьютер. Сверьте контрольную сумму скачанного файла со значением в [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Apple ещё не проверила эту версию, поэтому macOS блокирует первый запуск. Попробуйте открыть Firecrab один раз. Затем перейдите в **Системные настройки** > **Конфиденциальность и безопасность** и нажмите **Все равно открыть**.

## Ваша первая песочница

Песочница — это маленький компьютер с Linux, который работает внутри вашего компьютера.

1. Откройте **Firecrab** и нажмите **Начать настройку**.
2. Нажмите <kbd>+</kbd> рядом с разделом **Песочницы** и выберите дистрибутив Linux.
3. Нажмите **Создать и включить**.
4. Нажмите **Терминал**. Теперь вы в Linux.

Руководство [Первые шаги](https://firecrab.dev/en/docs/start) проведёт вас через всю настройку. В нём также описано, как работать с приложениями Linux, контейнерами и ИИ.

## Из терминала

На Mac достаточно одной команды, чтобы открыть оболочку Ubuntu. При первом запуске Firecrab сам создаст песочницу.

```sh
firecrab shell
```

Всё, что идёт после `--`, выполняется в песочнице как одна команда.

```sh
firecrab shell -- uname -a
```

Посмотрите [руководство по работе с оболочкой](public-docs/guides/shell.md) и [полный список команд](public-docs/reference/cli.md).

## На сервере Linux

Команда и служба работают без приложения. Это не предварительные версии. На сервере нужны systemd и доступ к `/dev/kvm`. Запустите установщик от имени обычного пользователя, без `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Затем откройте панель управления по адресу `http://127.0.0.1:5523/`. Здесь можно создавать microVM, сети и образы, а также [развёртывать образы контейнеров как службы](public-docs/guides/microservices.md). Чтобы установить новую версию, выполните `sudo firecrab update --apply`.

Подробнее об [установке](public-docs/getting-started/installation.md), [панели управления](public-docs/guides/dashboard.md), [эксплуатации](public-docs/guides/operations.md) и [REST API](public-docs/reference/api.md).

## Как это работает

Каждая песочница — это microVM на базе [Firecracker](https://firecracker-microvm.github.io/) со своим ядром и диском. В Linux Firecrab использует KVM напрямую. В macOS и Windows он управляет небольшой системой Debian и запускает в ней песочницы.

![В Linux Firecrab работает напрямую, а в macOS и Windows — внутри системы Debian, которой управляет сам Firecrab.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Логотипы Linux, Apple и Debian взяты из simple-icons (CC0), значок шестерёнки — из Lucide (ISC). Все логотипы и товарные знаки принадлежат их владельцам.</sub>

Подробности — в [руководстве по архитектуре](public-docs/reference/architecture.md).

## Известные ограничения

- Приложения для Linux и Windows пока доступны в предварительных версиях. В этом выпуске мы не проверяли приложение для Windows и окно в Linux на физических компьютерах.
- Пока нельзя настроить общую папку для компьютера и песочницы.
- Приложения Linux открываются в отдельных окнах. Приложения, которым нужен X11, не открываются.
- В Alpine нельзя запустить агентов Antigravity, Cursor и Kimi.
- Некоторые ИИ-агенты читают файлы или выполняют команды, не спрашивая разрешения. В разделе «Разрешения» приложение отмечает такие действия точкой.
- `firecrab shell` работает только в macOS и создаёт песочницы только с Ubuntu.

[Все известные ограничения](https://firecrab.dev/en/docs/known-limits)

## Документация (на английском)

| | |
| --- | --- |
| [Первые шаги](https://firecrab.dev/en/docs/start) | От установки до первого запуска терминала |
| [Команды](https://firecrab.dev/en/docs/commands) | Часто используемые команды и видеоинструкции |
| [Как устроена песочница](https://firecrab.dev/en/docs/sandbox) | Песочницы, ядра, сети и хранилища |
| [Возможности и ограничения ИИ](https://firecrab.dev/en/docs/ai) | Что разрешено агенту в песочнице |
| [Руководства по серверу и API](public-docs/README.md) | Установка, эксплуатация и устранение неполадок (на английском) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Вопросы об исходном коде |

## Как помочь проекту

Вы можете сообщить об ошибке, дополнить документацию или предложить изменения в коде. В [CONTRIBUTING.md](CONTRIBUTING.md) описано, как запустить Firecrab из исходного кода и проверить изменения.

Firecrab — бесплатная программа с открытым исходным кодом. Она распространяется по лицензии [Apache License 2.0](LICENSE).
