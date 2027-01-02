<div align="center">

[English](README.md) · **Português**

<img src="assets/icons/icon-256.png" width="128" height="128" alt="Ícone do Any Browser">

# Any Browser

**Cliente desktop rápido para Amazon S3 e serviços compatíveis.**
Interface nativa inspirada no Finder, escrita 100% em Rust, para Linux, Windows e macOS.

![Rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange?logo=rust)
![egui](https://img.shields.io/badge/UI-egui%20%2B%20OpenGL-blue)
![Plataformas](https://img.shields.io/badge/plataformas-Linux%20%7C%20Windows%20%7C%20macOS-lightgrey)
![Licença MIT](https://img.shields.io/badge/licen%C3%A7a-MIT-green)
![Status](https://img.shields.io/badge/status-em%20desenvolvimento-yellow)

[Recursos](#recursos) ·
[Capturas](#capturas) ·
[Instalação](#instalação) ·
[Atalhos](#atalhos) ·
[Desenvolvimento](#desenvolvimento)

<img src="docs/screenshots/lista.png" alt="Any Browser mostrando uma pasta em lista com o painel de informações" width="860">

</div>

## Sobre

O Any Browser é um gerenciador de arquivos para buckets S3: Amazon S3, MinIO,
Cloudflare R2, Wasabi, Backblaze B2, DigitalOcean Spaces e qualquer serviço
compatível. Não usa navegador embutido: a interface é desenhada direto na GPU
com [egui](https://github.com/emilk/egui), abre em menos de um segundo e lista
dezenas de milhares de arquivos sem travar.

## Recursos

**Navegação**
- Abas, histórico (voltar e avançar) e barra de caminho
- Três visualizações: lista, ícones e galeria
- Miniaturas das imagens, desligadas por padrão (menu "Mais ações"): para gerar
  cada uma, o app baixa a imagem inteira. Sem elas, aparece o ícone do tipo
- Visualização Rápida (Espaço) para imagens e textos, sem baixar o arquivo
- Ordenação natural, seleção com Ctrl/Shift e ir para um item digitando o nome
- Modo claro e escuro, seguindo o sistema
- Interface em português e inglês, no idioma do sistema ou no escolhido no
  menu da conta
- Pastas grandes carregam aos poucos, conforme você rola, para gastar menos
  requisições

**Busca**
- Filtro instantâneo na pasta aberta (nos itens já carregados)
- Busca pelo nome na pasta e subpastas ou no bucket inteiro (arquivos e pastas),
  com uma pausa a cada 50 mil objetos para limitar o custo

**Transferências**
- Envio e download de arquivos e pastas, também arrastando para a janela
- Fila com 4 transferências em paralelo, progresso, velocidade e tempo restante
- Painel na parte de baixo da janela para acompanhar a fila toda enquanto navega:
  progresso geral, filtros (ativas, pausadas, falhas, encerradas) e ações para
  tudo que está no filtro. Abre pelo botão de transferências
- Pausar, retomar ou cancelar um a um ou tudo de uma vez; nova tentativa
  automática depois de falhas de rede
- A fila sobrevive a reinícios: o envio continua da última parte confirmada
  pelo servidor e o download dos bytes já baixados
- Arquivos acima de 16 MB vão em partes (multipart)

**Organização**
- Nova pasta, renomear no lugar, copiar, recortar e colar (também entre buckets)
- Arrastar itens para pastas, abas, buckets ou a barra de caminho
- Lixeira por bucket, com "Pôr de volta" e "Esvaziar"
- Desfazer (`Ctrl+Z`) para apagar, mover, renomear, copiar e criar pasta

**Recursos do S3**
- Links temporários (presigned URLs)
- Metadados e cabeçalhos (Content-Type, Cache-Control…)
- Permissões (ACL privado ou público)
- Versões: listar, baixar, restaurar e apagar; ligar ou suspender o versionamento
- Sincronização de pastas nos dois sentidos, com prévia do que vai mudar

**Contas**
- Várias contas, AWS ou endpoint compatível, com path-style opcional
- Desconectar, reconectar e remover contas pelo menu da conta, na barra lateral.
  Remover tira a conta só do Any Browser: nada muda no S3
- Somente leitura por padrão: dá para ver, baixar e gerar links. Enviar, criar,
  renomear, mover e apagar só depois de habilitar a edição, conta por conta, no
  menu da conta ou no cadeado da barra de ferramentas. Contas salvas por versões
  anteriores também começam em somente leitura
- A secret key fica no cofre de senhas do sistema (Secret Service no Linux,
  Credential Manager no Windows, Keychain no macOS)

## Capturas

<table>
  <tr>
    <td><img src="docs/screenshots/icones.png" alt="Visualização em ícones com miniaturas"></td>
    <td><img src="docs/screenshots/galeria.png" alt="Visualização em galeria no modo escuro"></td>
  </tr>
  <tr>
    <td align="center">Ícones com miniaturas</td>
    <td align="center">Galeria (modo escuro)</td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/busca.png" alt="Busca no bucket inteiro"></td>
  </tr>
  <tr>
    <td colspan="2" align="center">Busca no bucket inteiro</td>
  </tr>
</table>

## Instalação

Baixe o pacote do seu sistema na
[última versão](https://github.com/mauriciofsnts/any-browser/releases/latest):

| Sistema | Pacote |
| --- | --- |
| Fedora, RHEL/AlmaLinux 9+ | `any-browser-linux-x86_64.rpm` |
| Ubuntu 22.04+, Debian 12+ | `any-browser-linux-x86_64.deb` |
| Outras distribuições (glibc 2.34+) | `any-browser-linux-x86_64.tar.gz` |
| Windows 10 e 11 | `any-browser-windows-x86_64-setup.exe` |
| macOS 11+ (Apple Silicon e Intel) | `any-browser-macos-universal.dmg` |

No Linux em ARM, troque `x86_64` por `aarch64`.

**Fedora, RHEL e AlmaLinux**

```sh
sudo dnf install https://github.com/mauriciofsnts/any-browser/releases/latest/download/any-browser-linux-x86_64.rpm
```

**Ubuntu e Debian**

```sh
curl -fLo /tmp/any-browser.deb https://github.com/mauriciofsnts/any-browser/releases/latest/download/any-browser-linux-x86_64.deb
sudo apt install /tmp/any-browser.deb
```

**Windows e macOS**

Os pacotes ainda não têm assinatura digital paga, então o sistema avisa na
primeira abertura:

- Windows: no aviso do SmartScreen, clique em "Mais informações" e "Executar assim mesmo".
- macOS: arraste o app para Aplicativos, tente abrir uma vez e depois libere em
  Ajustes do Sistema → Privacidade e Segurança → "Abrir Mesmo Assim".

Para atualizar, instale a versão nova por cima.

## Compilar do código

### Requisitos

- [Rust](https://rustup.rs) 1.85 ou mais novo
- Um compilador C e o CMake (usados pela biblioteca de criptografia do SDK da AWS)

<details>
<summary><b>Linux: dependências do sistema</b></summary>

Debian/Ubuntu:

```sh
sudo apt install build-essential cmake pkg-config \
  libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libgl1-mesa-dev
```

Fedora/RHEL/AlmaLinux:

```sh
sudo dnf install gcc gcc-c++ cmake pkgconf-pkg-config \
  libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel \
  mesa-libGL-devel
```

Para guardar a secret key no cofre é preciso um serviço Secret Service rodando
(GNOME Keyring ou KWallet). Sem ele o programa funciona, mas guarda a chave no
arquivo de configuração e avisa.

Os diálogos de abrir e salvar usam o XDG Desktop Portal
(`xdg-desktop-portal` com `xdg-desktop-portal-gtk` ou `-kde`).

</details>

### Compilar e rodar

```sh
git clone https://github.com/mauriciofsnts/any-browser.git
cd any-browser
cargo build --release
./target/release/any-browser
```

<details>
<summary><b>Linux: atalho no menu de aplicativos</b></summary>

```sh
install -Dm755 target/release/any-browser ~/.local/bin/any-browser
install -Dm644 assets/icons/icon-256.png ~/.local/share/icons/hicolor/256x256/apps/any-browser.png
install -Dm644 assets/any-browser.desktop ~/.local/share/applications/any-browser.desktop
```

</details>

## Atalhos

`Ctrl` no Windows e Linux, `⌘` no macOS.

| Ação | Atalho |
| --- | --- |
| Abrir | Duplo clique, `Ctrl+O`, `Ctrl+↓` |
| Visualização Rápida | `Espaço` (as setas trocam de arquivo) |
| Renomear | `Enter`, `F2` ou clicar no nome já selecionado |
| Pasta acima | `Ctrl+↑`, `Backspace` |
| Voltar / Avançar | `Ctrl+[` / `Ctrl+]` |
| Lista / Ícones / Galeria | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| Nova aba / Fechar aba | `Ctrl+T` / `Ctrl+W` |
| Próxima / anterior aba | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Abrir pasta em nova aba | `Ctrl` + duplo clique |
| Nova pasta | `Ctrl+Shift+N` |
| Enviar arquivos | `Ctrl+Shift+U` |
| Copiar / Recortar / Colar | `Ctrl+C` / `Ctrl+X` / `Ctrl+V` |
| Copiar caminho | `Ctrl+Shift+C` |
| Mover para a Lixeira | `Delete`, `Ctrl+Backspace` |
| Apagar para sempre | `Shift+Delete`, `Ctrl+Alt+Backspace` |
| Desfazer | `Ctrl+Z` |
| Buscar | `Ctrl+F` |
| Informações | `Ctrl+I` |
| Contas | `Ctrl+,` |
| Atualizar | `Ctrl+R`, `F5` |
| Selecionar tudo | `Ctrl+A` |

Ao arrastar itens, segure `Alt` para copiar em vez de mover.

## Onde ficam os dados

| Sistema | Pasta |
| --- | --- |
| Linux | `~/.config/any-browser/` |
| Windows | `%APPDATA%\anybrowser\any-browser\config\` |
| macOS | `~/Library/Application Support/dev.anybrowser.any-browser/` |

- `accounts.json`: contas (a secret key fica no cofre do sistema)
- `state.json`: preferências da janela
- `transfers.json`: transferências não terminadas

A Lixeira fica dentro de cada bucket, no prefixo oculto `.anybrowser-trash/`,
que o app esconde da lista, da busca e da sincronização. Mover para a Lixeira
copia os objetos no servidor: pastas muito grandes levam um tempo, e objetos
acima de 5 GB não podem ser movidos assim (use "Apagar para sempre").

## Desenvolvimento

### Estrutura

```
src/
├── main.rs            janela e runtime assíncrono
├── i18n.rs            idiomas da interface
├── core/              tudo que não é interface
│   ├── accounts.rs    contas e cofre de senhas
│   ├── s3/            operações no S3 (buckets, listagem e busca, objetos, versões, ACL)
│   ├── transfer/      fila de transferências com pausa, retomada e persistência
│   ├── sync.rs        plano de sincronização de pastas
│   ├── trash.rs       Lixeira por bucket
│   └── local_files.rs pastas do computador
├── ui/                aparência e controles reutilizáveis
│   ├── theme.rs       tema no estilo Apple (cores, fontes)
│   ├── widgets/       botões, campos, folhas, menus…
│   ├── format.rs      tamanhos, datas e durações em texto
│   └── file_kind.rs   ícone e tipo de um arquivo pelo nome
├── app/               as telas, que juntam core e ui
│   ├── mod.rs         App, mensagens das tarefas em segundo plano, montagem da janela
│   ├── state.rs       tipos de estado
│   ├── session.rs     conectar, contas, somente leitura
│   ├── browse.rs      navegação, listagem, busca, seleção
│   ├── visited.rs     pastas visitadas, guardadas para voltar na hora
│   ├── file_ops.rs    enviar, baixar, copiar, renomear, Lixeira, desfazer
│   ├── tabs.rs        abas
│   ├── input.rs       teclado, arrastar e soltar
│   ├── preview.rs     Visualização Rápida e miniaturas
│   ├── inspector.rs   painel de informações
│   ├── demo.rs        modo de demonstração
│   ├── views/         lista, ícones, galeria
│   ├── chrome/        barra de ferramentas, lateral, caminho, transferências, avisos
│   └── sheets/        diálogos: contas, confirmação, nome, link, sincronização
└── tests.rs           testes de ponta a ponta
```

`app` usa `core` e `ui`; `core` e `ui` não usam `app` nem um ao outro. Os três
usam `i18n`.

### Idiomas

Todo texto da interface é escrito em todos os idiomas no lugar em que é usado:

```rust
tr!("Empty folder", "Pasta vazia")
trf!("{n} items", "{n} itens")
```

Para acrescentar um idioma, inclua-o em `Lang` e nas duas macros de
`src/i18n.rs`: o compilador aponta cada texto que falta traduzir.

### Testes

Os testes de ponta a ponta rodam contra um servidor S3 de verdade. Um jeito
rápido é o [`s3s-fs`](https://github.com/Nugine/s3s):

```sh
cargo install s3s-fs --features binary
s3s-fs --host 127.0.0.1 --port 8014 --access-key testkey --secret-key testsecret123 /tmp/s3data
S3_TEST_ENDPOINT=http://127.0.0.1:8014 S3_TEST_ACCESS_KEY=testkey S3_TEST_SECRET_KEY=testsecret123 cargo test
```

Sem essas variáveis, os testes de ponta a ponta são pulados e só os testes de
unidade rodam.

### Modo de demonstração

Para gerar capturas de tela há um modo que conecta numa conta só em memória
(não grava configurações), abre uma pasta, tira uma captura e fecha:

```sh
ANYBROWSER_DEMO=http://127.0.0.1:8014,testkey,testsecret123 \
ANYBROWSER_DEMO_BUCKET=fotos ANYBROWSER_DEMO_SELECT=foto.png \
ANYBROWSER_DEMO_SHOW=info ANYBROWSER_THEME=dark \
ANYBROWSER_SCREENSHOT=tela.png ./target/debug/any-browser
```

| Variável | Valores |
| --- | --- |
| `ANYBROWSER_DEMO_SHOW` | `info`, `quicklook`, `accounts`, `confirm`, `share`, `sync`, `transfers`, `queue`, `toast`, `undo`, `tabs`, `readonly`, `thumbs`, `disconnected`, `trash` (este move a seleção para a Lixeira no servidor de teste) |
| `ANYBROWSER_DEMO_VIEW` | `icons`, `gallery` |
| `ANYBROWSER_DEMO_SEARCH` | texto a buscar no bucket inteiro |
| `ANYBROWSER_DEMO_PREFIX` | pasta a abrir dentro do bucket |
| `ANYBROWSER_LANG` | `en`, `pt` |
| `ANYBROWSER_THEME` | `light`, `dark` |

### Publicar uma versão

Atualize `version` no `Cargo.toml` (e o `Cargo.lock`, com `cargo check`), faça o
commit e envie uma tag com o mesmo número:

```sh
git tag v0.1.0
git push origin v0.1.0
```

O workflow `Release` gera os pacotes de Linux, Windows e macOS e publica a
release. Para só testar os pacotes, rode o workflow à mão na aba Actions. Os
scripts ficam em `packaging/`; os pacotes de Linux também saem localmente:

```sh
podman run --rm -v "$PWD:/src:Z" -w /src almalinux:9 packaging/linux.sh
```

## Créditos

- Fonte [Inter](https://rsms.me/inter/), SIL Open Font License 1.1 (`assets/fonts/Inter-OFL.txt`)
- Ícones [Phosphor](https://phosphoricons.com), licença MIT
- Interface com [egui/eframe](https://github.com/emilk/egui) e acesso ao S3 com o
  [AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust)

## Licença

Distribuído sob a licença MIT. Veja [LICENSE](LICENSE).
