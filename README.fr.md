<p align="center">
  <a href="https://firecrab.dev/fr/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Un petit Linux dans votre ordinateur</strong><br>
  Choisissez une distribution Linux, elle démarre aussitôt. En cas de pépin, supprimez le bac à sable et créez-en un autre. Rien ne change sur votre ordinateur.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Plateformes" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Licence" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/fr/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Choisir une distribution Linux, ouvrir le terminal, lancer des apps et des conteneurs, puis confier une tâche à un agent d’IA dans le bac à sable"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/fr/">Site web</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Télécharger</a> ·
  <a href="https://firecrab.dev/en/docs/">Documentation (en anglais)</a> ·
  <a href="CHANGELOG.md">Historique des modifications</a>
</p>

## Ce que vous pouvez faire

- **Il suffit de choisir.** Firecrab s’occupe du nom, du processeur et de la mémoire. Tapez quelques lettres pour voir les images correspondantes et leurs icônes.
- **Un vrai Linux.** Chaque bac à sable est un petit ordinateur avec son propre noyau. Si l’un tombe en panne, les autres continuent de fonctionner.
- **Réglages modifiables après la création.** Changez le nom du bac à sable, le nombre de processeurs, la mémoire, la taille du disque, les réseaux ou les ports. Vous pouvez aussi choisir une icône.
- **Les mêmes repères sur Mac, Windows et Linux.** Vous retrouvez la même app, les mêmes commandes et le même Linux. Les apps pour Windows et Linux sont encore en version préliminaire.
- **Des apps Linux dans des fenêtres ordinaires.** Cliquez sur une app dans le bac à sable. Elle s’ouvre dans sa propre fenêtre sur votre écran.
- **Des terminaux dans l’app.** Ouvrez un bac à sable dans un onglet. Pas besoin d’une autre app de terminal.
- **Des conteneurs en un clic.** Les images de Docker Hub s’utilisent telles quelles. Une fois le conteneur lancé, ouvrez son adresse sur localhost.
- **L’IA travaille dans le bac à sable.** Connectez-vous à Codex, Claude, Cursor, GitHub Copilot ou à un autre fournisseur. Choisissez un modèle dans la discussion. Pendant que l’agent travaille, vous pouvez aussi utiliser ce bac à sable. Vous décidez de ce qu’il peut faire.
- **Clés SSH.** Créez une clé dans l’app pour [vous connecter à un bac à sable](public-docs/guides/ssh-keys.md) ou pour vous connecter à GitHub depuis le bac à sable.
- **Mises à jour dans l’app.** Firecrab vous signale la nouvelle version et l’installe quand vous choisissez « Mettre à jour ». Une courte vidéo présente chaque nouvelle fonctionnalité.
- **Vos fichiers restent à l’extérieur.** Le bac à sable n’a accès ni à vos photos, ni à vos documents, ni à vos mots de passe. Tout reste en place quand vous le supprimez.
- **Fenêtre, terminal ou navigateur.** Retrouvez les mêmes bacs à sable dans l’interface qui vous convient. Si vous vous connectez à un serveur en SSH, utilisez l’interface du terminal.
- **Les connexions en images.** Des animations dans l’app vous montrent les liens entre les réseaux et le stockage.

L’app permet aussi de planifier des tâches et de gérer des réseaux et des volumes. Une courte vidéo explique chaque commande. L’app est disponible en 18 langues.

## Télécharger

| Ordinateur | Configuration requise | Fichier |
| --- | --- | --- |
| **Mac** | Puce Apple M3 ou plus récente, macOS 15 ou version ultérieure | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (version préliminaire)** | x86_64 ou arm64 avec accès à `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 ou versions ultérieures | [`.deb` ou `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (version préliminaire)** | Intel ou AMD (x64), WSL2 et virtualisation matérielle | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Au premier lancement, l’app vérifie la configuration de votre ordinateur. Vérifiez le fichier téléchargé à l’aide de [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Apple n’a pas encore vérifié cette version. macOS bloque donc la première ouverture. Essayez d’ouvrir Firecrab une fois. Allez ensuite dans **Réglages Système** > **Confidentialité et sécurité** et choisissez **Ouvrir quand même**.

## Votre premier bac à sable

Un bac à sable est un petit ordinateur sous Linux qui fonctionne à l’intérieur du vôtre.

1. Ouvrez **Firecrab** et choisissez **Configurer**.
2. Cliquez sur le <kbd>+</kbd> à côté de **Bacs à sable** et choisissez une distribution Linux.
3. Choisissez **Créer et allumer**.
4. Choisissez **Terminal**. Vous voilà sous Linux.

Le guide [Premiers pas](https://firecrab.dev/en/docs/start) détaille chaque étape. Il explique aussi comment utiliser les apps Linux, les conteneurs et l’IA.

## Depuis le terminal

Sur Mac, une seule commande ouvre l’interpréteur de commandes d’Ubuntu. La première fois, Firecrab crée le bac à sable pour vous.

```sh
firecrab shell
```

Tout ce qui suit `--` s’exécute en une seule commande dans le bac à sable.

```sh
firecrab shell -- uname -a
```

Consultez le [guide de l’interpréteur de commandes](public-docs/guides/shell.md) et la [liste complète des commandes](public-docs/reference/cli.md).

## Sur un serveur Linux

La commande et le service fonctionnent sans l’app. Ce ne sont pas des versions préliminaires. Le serveur a besoin de systemd et de `/dev/kvm`. Lancez le programme d’installation avec votre compte habituel, sans `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Ouvrez ensuite le tableau de bord à l’adresse `http://127.0.0.1:5523/`. Vous pouvez y créer des microVM, des réseaux et des images, et [déployer des images de conteneurs en tant que services](public-docs/guides/microservices.md). Pour installer une nouvelle version, exécutez `sudo firecrab update --apply`.

Pour en savoir plus, consultez les guides sur l’[installation](public-docs/getting-started/installation.md), le [tableau de bord](public-docs/guides/dashboard.md), l’[exploitation](public-docs/guides/operations.md) et l’[API REST](public-docs/reference/api.md).

## Fonctionnement

Chaque bac à sable est une microVM [Firecracker](https://firecracker-microvm.github.io/) avec son propre noyau et son propre disque. Sous Linux, Firecrab utilise directement KVM. Sous macOS et Windows, il gère un système Debian minimal et y démarre les bacs à sable.

![Sous Linux, Firecrab s’exécute directement. Sous macOS et Windows, il s’exécute dans un système Debian géré par Firecrab.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Les logos de Linux, d’Apple et de Debian proviennent de simple-icons (CC0). L’icône d’engrenage vient de Lucide (ISC). Les logos et les marques appartiennent à leurs propriétaires respectifs.</sub>

Le [guide d’architecture](public-docs/reference/architecture.md) explique le fonctionnement en détail.

## Limites connues

- Les apps pour Linux et Windows sont encore en version préliminaire. Pour cette version, nous n’avons testé ni l’app Windows ni la fenêtre Linux sur des machines physiques.
- Vous ne pouvez pas encore partager de dossier entre votre ordinateur et un bac à sable.
- Chaque application Linux s’ouvre dans sa propre fenêtre. Les applications qui nécessitent X11 ne s’ouvrent pas.
- Les agents d’Antigravity, de Cursor et de Kimi ne peuvent pas s’exécuter sous Alpine.
- Certains agents d’IA lisent des fichiers ou exécutent des commandes sans demander votre accord. Dans « Autorisations », l’app signale ces actions par un point.
- `firecrab shell` fonctionne uniquement sous macOS et ne crée que des bacs à sable Ubuntu.

[Voir toutes les limites connues](https://firecrab.dev/en/docs/known-limits)

## Documentation (en anglais)

| | |
| --- | --- |
| [Premiers pas](https://firecrab.dev/en/docs/start) | De l’installation à l’ouverture du premier terminal |
| [Commandes](https://firecrab.dev/en/docs/commands) | Les commandes courantes et leurs vidéos |
| [Dans un bac à sable](https://firecrab.dev/en/docs/sandbox) | Bacs à sable, noyaux, réseaux et stockage |
| [L’IA et ses limites](https://firecrab.dev/en/docs/ai) | Ce qu’un agent a le droit de faire dans un bac à sable |
| [Guides du serveur et de l’API](public-docs/README.md) | Installation, exploitation et dépannage (en anglais) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Questions sur le code source |

## Contribuer

Vous pouvez signaler un problème, améliorer la documentation ou proposer du code. Le fichier [CONTRIBUTING.md](CONTRIBUTING.md) explique comment lancer Firecrab à partir du code source et tester une modification.

Firecrab est un logiciel libre et gratuit distribué sous licence [Apache License 2.0](LICENSE).
