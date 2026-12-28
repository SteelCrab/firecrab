<p align="center">
  <a href="https://firecrab.dev/pt-BR/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Um pequeno Linux dentro do seu computador</strong><br>
  Escolha uma distribuição Linux e ela inicia na hora. Se algo der errado, exclua o sandbox e crie outro. Seu computador continua do mesmo jeito.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Última versão" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Plataformas" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Licença" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/pt-BR/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Escolha uma distribuição Linux, abra o terminal, inicie aplicativos e contêineres e passe uma tarefa a um agente de IA no sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/pt-BR/">Site</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Baixar</a> ·
  <a href="https://firecrab.dev/en/docs/">Documentação (em inglês)</a> ·
  <a href="CHANGELOG.md">Histórico de alterações</a>
</p>

## O que dá para fazer

- **É só escolher.** O Firecrab define o nome, a CPU e a memória. Digite algumas letras e veja as imagens correspondentes com seus ícones.
- **Linux de verdade.** Cada sandbox é um pequeno computador com seu próprio kernel. Se um deles parar, os outros continuam funcionando.
- **Dá para mudar depois.** Edite o nome, a CPU, a memória, o disco, as redes e as portas do sandbox. Você também pode escolher um ícone para ele.
- **Tudo igual no Mac, no Windows e no Linux.** Você usa o mesmo aplicativo, os mesmos comandos e o mesmo Linux. Os aplicativos para Windows e Linux ainda estão em versão preliminar.
- **Aplicativos Linux em janelas comuns.** Clique em um aplicativo no sandbox para abri-lo em uma janela na sua tela.
- **Terminais no aplicativo.** Abra um sandbox em uma aba. Você não precisa de outro aplicativo de terminal.
- **Contêineres com um clique.** Use as imagens do Docker Hub sem precisar alterar nada. Quando o contêiner iniciar, abra o endereço dele em localhost.
- **A IA trabalha no sandbox.** Entre na sua conta do Codex, do Claude, do Cursor, do GitHub Copilot ou de outro provedor. Escolha um modelo na conversa. Você e o agente podem usar o mesmo sandbox ao mesmo tempo. Você decide o que o agente pode fazer.
- **Chaves SSH.** Crie uma chave no aplicativo para [se conectar a um sandbox](public-docs/guides/ssh-keys.md) ou para conectar o sandbox ao GitHub.
- **Atualizações no aplicativo.** O Firecrab avisa que há uma nova versão e a instala quando você escolhe “Atualizar”. Um vídeo curto apresenta cada novo recurso.
- **Seus arquivos ficam de fora.** O sandbox não tem acesso às suas fotos, aos documentos nem às senhas. Mesmo se você excluir o sandbox, tudo continua no lugar.
- **Janela, terminal ou navegador.** Acesse os mesmos sandboxes pela interface que preferir. Se você se conectar a um servidor por SSH, use a interface do terminal.
- **Conexões à vista.** As animações do aplicativo mostram como as redes e o armazenamento se conectam.

Você também pode fazer agendamentos e gerenciar redes e volumes. Cada comando tem um vídeo curto que mostra como usá-lo. O aplicativo está disponível em 18 idiomas.

## Baixar

| Computador | Requisitos | Arquivo |
| --- | --- | --- |
| **Mac** | Apple M3 ou posterior, macOS 15 ou posterior | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (versão preliminar)** | x86_64 ou arm64 com acesso a `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 ou versões posteriores | [`.deb` ou `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (versão preliminar)** | Intel ou AMD (x64), WSL2 e virtualização de hardware | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Na primeira vez que você abre o aplicativo, ele verifica se o computador atende aos requisitos. Use [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS) para verificar o arquivo baixado.

> [!NOTE]
> A Apple ainda não verificou esta versão. Por isso, o macOS bloqueia a primeira tentativa de abrir o aplicativo. Tente abrir o Firecrab uma vez. Depois, acesse **Ajustes** > **Privacidade e Segurança** e escolha **Abrir Mesmo Assim**.

## Seu primeiro sandbox

Um sandbox é um pequeno computador Linux que roda dentro do seu.

1. Abra o **Firecrab** e escolha **Configurar**.
2. Clique no <kbd>+</kbd> ao lado de **Sandboxes** e escolha uma distribuição Linux.
3. Escolha **Criar e ligar**.
4. Escolha **Abrir terminal**. Pronto, você já está no Linux.

O guia [Primeiros passos](https://firecrab.dev/en/docs/start) mostra cada etapa e explica também como usar aplicativos Linux, contêineres e IA.

## Pelo terminal

No Mac, basta uma linha para abrir o interpretador de comandos do Ubuntu. Na primeira vez, o Firecrab cria o sandbox para você.

```sh
firecrab shell
```

Tudo o que vem depois de `--` roda como um único comando dentro do sandbox.

```sh
firecrab shell -- uname -a
```

Consulte o [guia do interpretador de comandos](public-docs/guides/shell.md) e a [lista completa de comandos](public-docs/reference/cli.md).

## Em um servidor Linux

O comando e o serviço funcionam sem o aplicativo. Nenhum dos dois está em versão preliminar. O servidor precisa de systemd e de acesso a `/dev/kvm`. Execute o instalador com sua conta de usuário comum, sem `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Depois, abra o painel em `http://127.0.0.1:5523/`. Nele você pode criar microVMs, redes e imagens e [implantar imagens de contêiner como serviços](public-docs/guides/microservices.md). Para instalar uma nova versão, execute `sudo firecrab update --apply`.

Saiba mais sobre [instalação](public-docs/getting-started/installation.md), [painel](public-docs/guides/dashboard.md), [operação do servidor](public-docs/guides/operations.md) e [API REST](public-docs/reference/api.md).

## Como funciona

Cada sandbox é uma microVM do [Firecracker](https://firecracker-microvm.github.io/) com kernel e disco próprios. No Linux, o Firecrab usa o KVM diretamente. No macOS e no Windows, ele gerencia uma instalação mínima do Debian e inicia os sandboxes dentro dela.

![No Linux, o Firecrab roda diretamente. No macOS e no Windows, ele roda em um sistema Debian gerenciado pelo Firecrab.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Os logotipos do Linux, da Apple e do Debian vêm do simple-icons (CC0). O ícone de engrenagem é do Lucide (ISC). Todos os logotipos e marcas pertencem aos respectivos proprietários.</sub>

Veja os detalhes no [guia de arquitetura](public-docs/reference/architecture.md).

## Limitações conhecidas

- Os aplicativos para Linux e Windows ainda estão em versão preliminar. Nesta versão, não testamos o aplicativo para Windows nem a janela do Linux em computadores físicos.
- Ainda não dá para compartilhar uma pasta entre o computador e um sandbox.
- Cada aplicativo Linux abre em uma janela própria. Os aplicativos que precisam do X11 não abrem.
- Os agentes do Antigravity, do Cursor e do Kimi não funcionam no Alpine.
- Alguns agentes de IA leem arquivos ou executam comandos sem perguntar. Em “Permissões”, o aplicativo marca essas ações com um ponto.
- `firecrab shell` só funciona no macOS e só cria sandboxes do Ubuntu.

[Ver todas as limitações conhecidas](https://firecrab.dev/en/docs/known-limits)

## Documentação (em inglês)

| | |
| --- | --- |
| [Primeiros passos](https://firecrab.dev/en/docs/start) | Da instalação à abertura do primeiro terminal |
| [Comandos](https://firecrab.dev/en/docs/commands) | Os comandos mais usados e seus vídeos |
| [Por dentro de um sandbox](https://firecrab.dev/en/docs/sandbox) | Sandboxes, kernels, redes e armazenamento |
| [A IA e seus limites](https://firecrab.dev/en/docs/ai) | O que um agente pode fazer em um sandbox |
| [Guias do servidor e da API](public-docs/README.md) | Instalação, operação e solução de problemas (em inglês) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Perguntas sobre o código-fonte |

## Como contribuir

Você pode relatar problemas, melhorar a documentação ou contribuir com código. O arquivo [CONTRIBUTING.md](CONTRIBUTING.md) explica como executar o Firecrab a partir do código-fonte e testar uma alteração.

O Firecrab é gratuito e de código aberto, distribuído sob a licença [Apache License 2.0](LICENSE).
