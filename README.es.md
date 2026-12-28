<p align="center">
  <a href="https://firecrab.dev/es/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Un pequeño Linux dentro de tu ordenador</strong><br>
  Elige una distribución de Linux y se pondrá en marcha. Si algo falla, borra el sandbox y crea otro. Tu ordenador queda tal como estaba.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Última versión" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Plataformas" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Licencia" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/es/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Elige una distribución de Linux, abre el terminal, inicia aplicaciones y contenedores y encarga una tarea a un agente de IA en el sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/es/">Sitio web</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Descargar</a> ·
  <a href="https://firecrab.dev/en/docs/">Documentación (en inglés)</a> ·
  <a href="CHANGELOG.md">Historial de cambios</a>
</p>

## Qué puedes hacer

- **Solo tienes que elegir.** Firecrab se encarga del nombre, la CPU y la memoria. Escribe unas letras y verás las imágenes que coincidan, cada una con su icono.
- **Linux de verdad.** Cada sandbox es un pequeño ordenador con su propio núcleo. Si uno falla, los demás siguen funcionando.
- **Puedes hacer cambios después.** Edita el nombre, la CPU, la memoria, el disco, las redes y los puertos del sandbox. También puedes elegir un icono.
- **Igual en Mac, Windows y Linux.** Usas la misma aplicación, los mismos comandos y el mismo Linux. Las aplicaciones para Windows y Linux aún son versiones preliminares.
- **Aplicaciones de Linux en ventanas normales.** Haz clic en una aplicación del sandbox y se abrirá en su propia ventana.
- **Terminales en la aplicación.** Abre un sandbox en una pestaña. No necesitas otra aplicación de terminal.
- **Contenedores con un clic.** Puedes usar las imágenes de Docker Hub tal cual. Cuando arranque el contenedor, abre su dirección de localhost.
- **La IA trabaja en el sandbox.** Inicia sesión en Codex, Claude, Cursor, GitHub Copilot u otro proveedor. Elige un modelo en el chat. El agente y tú podéis usar el mismo sandbox a la vez. Tú decides qué puede hacer el agente.
- **Claves SSH.** Crea una clave en la aplicación para [conectarte a un sandbox](public-docs/guides/ssh-keys.md) o para conectarte a GitHub desde el sandbox.
- **Actualizaciones en la aplicación.** Firecrab te avisa si hay una versión nueva y la instala cuando eliges «Actualizar». Cada función nueva se explica en un vídeo corto.
- **Tus archivos se quedan fuera.** El sandbox no tiene acceso a tus fotos, documentos ni contraseñas. Aunque borres el sandbox, todo sigue en su sitio.
- **Ventana, terminal o navegador.** Accede a los mismos sandboxes desde donde te resulte más cómodo. Si te conectas a un servidor por SSH, usa la interfaz del terminal.
- **Conexiones a la vista.** Las animaciones de la aplicación te muestran cómo se conectan las redes y el almacenamiento.

También puedes programar tareas y gestionar redes y volúmenes. Cada comando tiene un vídeo corto que explica cómo usarlo. La aplicación está disponible en 18 idiomas.

## Descargar

| Equipo | Requisitos | Archivo |
| --- | --- | --- |
| **Mac** | Apple M3 o posterior, macOS 15 o posterior | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (versión preliminar)** | x86_64 o arm64 con acceso a `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 o versiones posteriores | [`.deb` o `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (versión preliminar)** | Intel o AMD (x64), WSL2 y virtualización por hardware | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

La primera vez que abras la aplicación, comprobará si tu equipo cumple los requisitos. Usa [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS) para verificar el archivo descargado.

> [!NOTE]
> Apple aún no ha revisado esta versión, así que macOS bloquea el primer intento de abrirla. Intenta abrir Firecrab una vez. Luego ve a **Ajustes del Sistema** > **Privacidad y seguridad** y elige **Abrir igualmente**.

## Tu primer sandbox

Un sandbox es un pequeño ordenador con Linux que funciona dentro del tuyo.

1. Abre **Firecrab** y elige **Configurar**.
2. Haz clic en el signo <kbd>+</kbd> junto a **Sandboxes** y elige una distribución de Linux.
3. Elige **Crear y encender**.
4. Elige **Abrir terminal**. Ya estás en Linux.

La guía [Primeros pasos](https://firecrab.dev/en/docs/start) detalla cada paso y también explica cómo usar aplicaciones de Linux, contenedores e IA.

## Desde el terminal

En un Mac, con un solo comando puedes abrir el intérprete de comandos de Ubuntu. La primera vez, Firecrab crea el sandbox por ti.

```sh
firecrab shell
```

Todo lo que escribas después de `--` se ejecutará como un solo comando dentro del sandbox.

```sh
firecrab shell -- uname -a
```

Consulta la [guía del intérprete de comandos](public-docs/guides/shell.md) y la [lista de comandos](public-docs/reference/cli.md).

## En un servidor Linux

El comando y el servicio funcionan sin la aplicación. Ninguno de los dos está en fase preliminar. El servidor necesita systemd y `/dev/kvm`. Ejecuta el instalador con tu cuenta de usuario habitual, sin `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Después, abre el panel en `http://127.0.0.1:5523/`. Desde ahí puedes crear microVM, redes e imágenes y [desplegar imágenes de contenedor como servicios](public-docs/guides/microservices.md). Para instalar una versión nueva, ejecuta `sudo firecrab update --apply`.

Consulta las guías de [instalación](public-docs/getting-started/installation.md), [panel](public-docs/guides/dashboard.md), [administración del servidor](public-docs/guides/operations.md) y [API REST](public-docs/reference/api.md).

## Cómo funciona

Cada sandbox es una microVM de [Firecracker](https://firecracker-microvm.github.io/) con su propio núcleo y su propio disco. En Linux, Firecrab usa KVM directamente. En macOS y Windows, gestiona una instalación mínima de Debian y arranca los sandboxes dentro de ella.

![En Linux, Firecrab se ejecuta directamente. En macOS y Windows, se ejecuta dentro de un sistema Debian gestionado por Firecrab.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Los logotipos de Linux, Apple y Debian proceden de simple-icons (CC0). El icono del engranaje es de Lucide (ISC). Los logotipos y las marcas comerciales pertenecen a sus respectivos titulares.</sub>

Encontrarás más detalles en la [guía de arquitectura](public-docs/reference/architecture.md).

## Limitaciones conocidas

- Las aplicaciones para Linux y Windows aún son versiones preliminares. En esta versión no hemos probado la aplicación de Windows ni la ventana de Linux en equipos físicos.
- Aún no puedes compartir una carpeta entre tu ordenador y un sandbox.
- Cada aplicación de Linux se abre en su propia ventana. Las que necesitan X11 no se pueden abrir.
- Los agentes de Antigravity, Cursor y Kimi no pueden ejecutarse en Alpine.
- Algunos agentes de IA leen archivos o ejecutan comandos sin preguntar. En «Permisos», la aplicación marca estas acciones con un punto.
- `firecrab shell` solo funciona en macOS y solo crea sandboxes de Ubuntu.

[Ver todas las limitaciones conocidas](https://firecrab.dev/en/docs/known-limits)

## Documentación (en inglés)

| | |
| --- | --- |
| [Primeros pasos](https://firecrab.dev/en/docs/start) | De la instalación al primer terminal |
| [Comandos](https://firecrab.dev/en/docs/commands) | Los comandos más usados y sus vídeos |
| [Dentro de un sandbox](https://firecrab.dev/en/docs/sandbox) | Sandboxes, núcleos, redes y almacenamiento |
| [La IA y sus límites](https://firecrab.dev/en/docs/ai) | Qué puede hacer un agente en un sandbox |
| [Guías del servidor y de la API](public-docs/README.md) | Instalación, administración y solución de problemas (en inglés) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Preguntas sobre el código fuente |

## Cómo contribuir

Puedes informar de errores, mejorar la documentación o aportar código. En [CONTRIBUTING.md](CONTRIBUTING.md) se explica cómo ejecutar Firecrab desde el código fuente y probar tus cambios.

Firecrab es gratuito y de código abierto. Se distribuye bajo [Apache License 2.0](LICENSE).
