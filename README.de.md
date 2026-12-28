<p align="center">
  <a href="https://firecrab.dev/de/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Ein kleines Linux auf Ihrem Rechner</strong><br>
  Linux auswählen, und schon geht’s los. Geht etwas schief, löschen Sie die Sandbox und legen eine neue an. Ihr Rechner bleibt, wie er ist.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Aktuelle Version" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Plattformen" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Lizenz" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/de/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Linux auswählen, Terminal öffnen, Apps und Container starten und einem KI-Agenten in der Sandbox eine Aufgabe geben"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/de/">Website</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Herunterladen</a> ·
  <a href="https://firecrab.dev/en/docs/">Dokumentation (auf Englisch)</a> ·
  <a href="CHANGELOG.md">Änderungen</a>
</p>

## Was Firecrab kann

- **Einfach auswählen.** Firecrab legt Namen, CPU und Arbeitsspeicher fest. Schon nach wenigen Buchstaben sehen Sie passende Images mit ihren Symbolen.
- **Ein echtes Linux.** Jede Sandbox ist ein kleiner Rechner mit eigenem Kernel. Fällt eine aus, laufen die anderen weiter.
- **Später anpassen.** Ändern Sie den Namen, die CPU-Anzahl, den Arbeitsspeicher und die Größe der Festplatte. Sie können auch Netzwerke und Ports anpassen und der Sandbox ein Symbol geben.
- **Auf Mac, Windows und Linux gleich.** Dieselbe App, dieselben Befehle, dasselbe Linux. Die Apps für Windows und Linux sind noch Vorabversionen.
- **Linux-Apps in ganz normalen Fenstern.** Klicken Sie in der Sandbox auf eine App. Sie öffnet sich in einem eigenen Fenster auf Ihrem Bildschirm.
- **Terminals in der App.** Öffnen Sie eine Sandbox in einem Tab. Sie brauchen keine weitere Terminal-App.
- **Container mit einem Klick starten.** Images aus Docker Hub lassen sich unverändert verwenden. Nach dem Start erreichen Sie den Container über seine localhost-Adresse.
- **Die KI arbeitet in der Sandbox.** Melden Sie sich bei Codex, Claude, Cursor, GitHub Copilot oder einem anderen Anbieter an. Wählen Sie im Chat ein Modell. Sie und der Agent können dieselbe Sandbox gleichzeitig nutzen. Sie bestimmen, was der Agent tun darf.
- **SSH-Schlüssel.** [Verbinden Sie sich mit einer Sandbox](public-docs/guides/ssh-keys.md) oder von dort aus mit GitHub. Den passenden Schlüssel erstellen Sie in der App.
- **Updates in der App.** Firecrab zeigt eine neue Version an und installiert sie, wenn Sie „Aktualisieren“ wählen. Zu jeder neuen Funktion gibt es ein kurzes Video.
- **Ihre Dateien bleiben draußen.** Die Sandbox hat keinen Zugriff auf Ihre Fotos, Dokumente oder Passwörter. Auch wenn Sie die Sandbox löschen, bleibt alles erhalten.
- **Fenster, Terminal oder Browser.** Wählen Sie die Ansicht, die Ihnen am besten passt. Die Sandboxen bleiben dieselben. Wenn Sie sich per SSH mit einem Server verbinden, nutzen Sie die Terminaloberfläche.
- **Verbindungen auf einen Blick.** Animationen in der App zeigen, wie Netzwerke und Speicher miteinander verbunden sind.

In der App können Sie auch Zeitpläne, Netzwerke und Volumes verwalten. Zu jedem Befehl gibt es ein kurzes Erklärvideo. Die App ist in 18 Sprachen verfügbar.

## Herunterladen

| Rechner | Voraussetzungen | Datei |
| --- | --- | --- |
| **Mac** | Apple M3 oder neuer, macOS 15 oder neuer | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (Vorabversion)** | x86_64 oder arm64 mit Zugriff auf `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 oder neuer | [`.deb` oder `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (Vorabversion)** | Intel oder AMD (x64), WSL2 und Hardwarevirtualisierung | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Beim ersten Start prüft die App, ob Ihr Rechner die Voraussetzungen erfüllt. Prüfen Sie die heruntergeladene Datei anhand von [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Apple hat diese Version noch nicht geprüft. Deshalb blockiert macOS den ersten Start. Versuchen Sie einmal, Firecrab zu öffnen. Gehen Sie dann zu **Systemeinstellungen** > **Datenschutz & Sicherheit** und wählen Sie **Dennoch öffnen**.

## Ihre erste Sandbox

Eine Sandbox ist ein kleiner Linux-Rechner, der auf Ihrem Rechner läuft.

1. Öffnen Sie **Firecrab** und wählen Sie **Einrichtung starten**.
2. Klicken Sie neben **Sandboxen** auf das <kbd>+</kbd> und wählen Sie eine Linux-Distribution.
3. Wählen Sie **Erstellen und einschalten**.
4. Wählen Sie **Terminal**. Jetzt können Sie mit Linux arbeiten.

Die Anleitung [Erste Schritte](https://firecrab.dev/en/docs/start) führt Sie durch die Einrichtung und zeigt auch, wie Sie Linux-Apps, Container und KI nutzen.

## Im Terminal

Auf dem Mac öffnet ein einziger Befehl eine Ubuntu-Shell. Beim ersten Aufruf legt Firecrab die Sandbox für Sie an.

```sh
firecrab shell
```

Alles nach `--` wird als ein einziger Befehl in der Sandbox ausgeführt.

```sh
firecrab shell -- uname -a
```

Mehr dazu finden Sie in der [Anleitung zur Shell](public-docs/guides/shell.md) und in der [Übersicht aller Befehle](public-docs/reference/cli.md).

## Auf einem Linux-Server

Der Befehl und der Dienst funktionieren ohne die App. Beide sind keine Vorabversionen. Der Server braucht systemd und `/dev/kvm`. Führen Sie das Installationsprogramm mit Ihrem normalen Benutzerkonto aus, ohne `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Öffnen Sie dann das Dashboard unter `http://127.0.0.1:5523/`. Dort können Sie microVMs, Netzwerke und Images erstellen und [Container-Images als Dienste bereitstellen](public-docs/guides/microservices.md). Mit `sudo firecrab update --apply` installieren Sie eine neue Version.

Weitere Informationen zu [Installation](public-docs/getting-started/installation.md), [Dashboard](public-docs/guides/dashboard.md), [Betrieb](public-docs/guides/operations.md) und [REST-API](public-docs/reference/api.md).

## So funktioniert es

Jede Sandbox ist eine microVM von [Firecracker](https://firecracker-microvm.github.io/) mit eigenem Kernel und eigener Festplatte. Unter Linux nutzt Firecrab KVM direkt. Unter macOS und Windows verwaltet Firecrab ein kleines Debian-System und startet darin die Sandboxen.

![Unter Linux läuft Firecrab direkt, unter macOS und Windows in einem von Firecrab verwalteten Debian-System.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Die Logos von Linux, Apple und Debian stammen von simple-icons (CC0), das Zahnrad von Lucide (ISC). Alle Logos und Marken gehören ihren jeweiligen Inhabern.</sub>

Einzelheiten stehen im [Leitfaden zur Architektur](public-docs/reference/architecture.md).

## Bekannte Einschränkungen

- Die Apps für Linux und Windows sind noch Vorabversionen. Für diese Version haben wir weder die Windows-App noch das Fenster unter Linux auf echter Hardware getestet.
- Ordner lassen sich noch nicht zwischen Ihrem Rechner und einer Sandbox freigeben.
- Linux-Apps öffnen sich in eigenen Fenstern. Apps, die X11 benötigen, lassen sich nicht öffnen.
- Die Agenten von Antigravity, Cursor und Kimi laufen nicht unter Alpine.
- Einige KI-Agenten lesen Dateien oder führen Befehle aus, ohne vorher zu fragen. Unter „Berechtigungen“ markiert die App diese Aktionen mit einem Punkt.
- `firecrab shell` funktioniert nur unter macOS und erstellt ausschließlich Ubuntu-Sandboxen.

[Alle bekannten Einschränkungen anzeigen](https://firecrab.dev/en/docs/known-limits)

## Dokumentation (auf Englisch)

| | |
| --- | --- |
| [Erste Schritte](https://firecrab.dev/en/docs/start) | Von der Installation bis zum ersten Terminal |
| [Befehle](https://firecrab.dev/en/docs/commands) | Häufig verwendete Befehle mit Erklärvideos |
| [In der Sandbox](https://firecrab.dev/en/docs/sandbox) | Sandboxen, Kernel, Netzwerke und Speicher |
| [KI und ihre Grenzen](https://firecrab.dev/en/docs/ai) | Was ein Agent in einer Sandbox tun darf |
| [Anleitungen für Server und API](public-docs/README.md) | Installation, Betrieb und Fehlerbehebung (auf Englisch) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Fragen zum Quellcode |

## Mitmachen

Fehlerberichte, Beiträge zur Dokumentation und Code sind willkommen. In [CONTRIBUTING.md](CONTRIBUTING.md) erfahren Sie, wie Sie Firecrab aus dem Quellcode starten und Änderungen testen.

Firecrab ist kostenlos und quelloffen. Die Software steht unter der [Apache License 2.0](LICENSE).
