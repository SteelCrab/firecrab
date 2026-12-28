<p align="center">
  <a href="https://firecrab.dev/it/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Un piccolo Linux dentro il tuo computer</strong><br>
  Scegli una distribuzione Linux e si avvia subito. Se qualcosa va storto, elimina il sandbox e creane un altro. Il tuo computer resta com’era.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Ultima versione" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Piattaforme" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Licenza" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/it/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Scegli una distribuzione Linux, apri il terminale, avvia app e container e affida un compito a un agente di IA nel sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/it/">Sito web</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Scarica</a> ·
  <a href="https://firecrab.dev/en/docs/">Documentazione (in inglese)</a> ·
  <a href="CHANGELOG.md">Cronologia delle modifiche</a>
</p>

## Cosa puoi fare

- **Ti basta scegliere.** Firecrab imposta il nome, la CPU e la memoria. Digita qualche lettera per vedere le immagini corrispondenti con le loro icone.
- **Linux a tutti gli effetti.** Ogni sandbox è un piccolo computer con un kernel tutto suo. Se uno si blocca, gli altri continuano a funzionare.
- **Modifiche anche dopo la creazione.** Cambia il nome, la CPU, la memoria, il disco, le reti e le porte del sandbox. Puoi anche assegnargli un’icona.
- **Tutto uguale su Mac, Windows e Linux.** Ritrovi la stessa app, gli stessi comandi e lo stesso Linux. Le app per Windows e Linux sono ancora in anteprima.
- **App Linux in normali finestre.** Fai clic su un’app nel sandbox e si aprirà in una finestra sullo schermo.
- **Terminali nell’app.** Apri un sandbox in una scheda. Non ti serve un’altra app per il terminale.
- **Container con un clic.** Puoi usare le immagini di Docker Hub così come sono. Una volta avviato il container, apri il suo indirizzo su localhost.
- **L’IA lavora nel sandbox.** Accedi a Codex, Claude, Cursor, GitHub Copilot o al servizio di un altro fornitore. Scegli un modello nella chat. Tu e l’agente potete usare lo stesso sandbox contemporaneamente. Decidi tu cosa può fare l’agente.
- **Chiavi SSH.** Crea una chiave nell’app per [connetterti a un sandbox](public-docs/guides/ssh-keys.md) o per connetterti a GitHub dal sandbox.
- **Aggiornamenti nell’app.** Firecrab ti segnala la nuova versione e la installa quando scegli «Aggiorna». Un breve video illustra ogni nuova funzione.
- **I tuoi file restano fuori.** Il sandbox non ha accesso alle tue foto, ai documenti o alle password. Anche se lo elimini, tutto resta al suo posto.
- **Finestra, terminale o browser.** Accedi agli stessi sandbox dall’interfaccia che preferisci. Se ti colleghi a un server via SSH, usa l’interfaccia del terminale.
- **Tutto a colpo d’occhio.** Le animazioni nell’app mostrano i collegamenti tra le reti e lo spazio di archiviazione.

Puoi anche pianificare attività e gestire reti e volumi. Un breve video spiega come usare ciascun comando. L’app è disponibile in 18 lingue.

## Scarica

| Computer | Requisiti | File |
| --- | --- | --- |
| **Mac** | Apple M3 o successivo, macOS 15 o successivo | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (anteprima)** | x86_64 o arm64 con accesso a `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 o versioni successive | [`.deb` o `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (anteprima)** | Intel o AMD (x64), WSL2 e virtualizzazione hardware | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Al primo avvio l’app verifica che il computer soddisfi i requisiti. Usa [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS) per verificare il file scaricato.

> [!NOTE]
> Apple non ha ancora verificato questa versione, quindi macOS ne blocca il primo avvio. Prova ad aprire Firecrab una volta. Poi vai in **Impostazioni di Sistema** > **Privacy e sicurezza** e scegli **Apri comunque**.

## Il tuo primo sandbox

Un sandbox è un piccolo computer Linux che funziona all’interno del tuo.

1. Apri **Firecrab** e scegli **Configura**.
2. Fai clic sul <kbd>+</kbd> accanto a **Sandbox** e scegli una distribuzione Linux.
3. Scegli **Crea e accendi**.
4. Scegli **Apri terminale**. Ora sei in Linux.

La guida [Primi passi](https://firecrab.dev/en/docs/start) ti accompagna in ogni passaggio e spiega anche come usare le app Linux, i container e l’IA.

## Dal terminale

Su Mac basta un comando per aprire una shell di Ubuntu. La prima volta Firecrab crea il sandbox per te.

```sh
firecrab shell
```

Tutto quello che scrivi dopo `--` viene eseguito come un unico comando nel sandbox.

```sh
firecrab shell -- uname -a
```

Consulta la [guida alla shell](public-docs/guides/shell.md) e l’[elenco completo dei comandi](public-docs/reference/cli.md).

## Su un server Linux

Il comando e il servizio funzionano anche senza l’app. Nessuno dei due è in anteprima. Il server richiede systemd e `/dev/kvm`. Esegui il programma di installazione con il tuo normale account utente, senza `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Poi apri il pannello di controllo all’indirizzo `http://127.0.0.1:5523/`. Da lì puoi creare microVM, reti e immagini e [distribuire immagini dei container come servizi](public-docs/guides/microservices.md). Per installare una nuova versione, esegui `sudo firecrab update --apply`.

Per saperne di più, consulta le guide su [installazione](public-docs/getting-started/installation.md), [pannello di controllo](public-docs/guides/dashboard.md), [gestione del server](public-docs/guides/operations.md) e [API REST](public-docs/reference/api.md).

## Come funziona

Ogni sandbox è una microVM [Firecracker](https://firecracker-microvm.github.io/) con un kernel e un disco propri. Su Linux, Firecrab usa direttamente KVM. Su macOS e Windows gestisce un sistema Debian minimale e avvia i sandbox al suo interno.

![Su Linux, Firecrab viene eseguito direttamente. Su macOS e Windows viene eseguito in un sistema Debian gestito da Firecrab.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>I loghi di Linux, Apple e Debian provengono da simple-icons (CC0). L’icona dell’ingranaggio è di Lucide (ISC). Tutti i loghi e i marchi appartengono ai rispettivi proprietari.</sub>

Trovi i dettagli nella [guida all’architettura](public-docs/reference/architecture.md).

## Limiti noti

- Le app per Linux e Windows sono ancora in anteprima. In questa versione non abbiamo testato su computer fisici né l’app per Windows né la finestra di Linux.
- Non puoi ancora condividere una cartella tra il tuo computer e un sandbox.
- Ogni app Linux si apre in una finestra separata. Le app che richiedono X11 non si aprono.
- Gli agenti di Antigravity, Cursor e Kimi non funzionano su Alpine.
- Alcuni agenti di IA leggono file o eseguono comandi senza chiedere conferma. In «Autorizzazioni», l’app contrassegna queste azioni con un punto.
- `firecrab shell` funziona solo su macOS e crea soltanto sandbox Ubuntu.

[Tutti i limiti noti](https://firecrab.dev/en/docs/known-limits)

## Documentazione (in inglese)

| | |
| --- | --- |
| [Primi passi](https://firecrab.dev/en/docs/start) | Dall’installazione all’apertura del primo terminale |
| [Comandi](https://firecrab.dev/en/docs/commands) | I comandi più usati e i relativi video |
| [Dentro un sandbox](https://firecrab.dev/en/docs/sandbox) | Sandbox, kernel, reti e spazio di archiviazione |
| [L’IA e i suoi limiti](https://firecrab.dev/en/docs/ai) | Cosa può fare un agente in un sandbox |
| [Guide al server e alle API](public-docs/README.md) | Installazione, gestione e risoluzione dei problemi (in inglese) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Domande sul codice sorgente |

## Come contribuire

Puoi segnalare problemi, migliorare la documentazione o contribuire con del codice. In [CONTRIBUTING.md](CONTRIBUTING.md) trovi le istruzioni per eseguire Firecrab a partire dal codice sorgente e provare le tue modifiche.

Firecrab è gratuito e a codice aperto. È distribuito con licenza [Apache License 2.0](LICENSE).
