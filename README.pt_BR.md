<div align="center">

[English](README.md) · [Español](README.es.md) · [Français](README.fr.md) · [Deutsch](README.de.md) · [Italiano](README.it.md) · **Português (Brasil)** · [Русский](README.ru.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [简体中文](README.zh_CN.md) · [繁體中文](README.zh_TW.md)

<img src="data/icons/scalable/apps/io.github.oxakromax.SwellPlayer.svg" width="112" alt="">

# Swell

**Um cliente nativo e rápido do TIDAL, com reprodução Hi-Res bit-perfect.**

[![CI](https://github.com/oxakromax/swell-player/actions/workflows/ci.yml/badge.svg)](https://github.com/oxakromax/swell-player/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/oxakromax/swell-player)](https://github.com/oxakromax/swell-player/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](COPYING)

![Swell tocando uma música: a capa é um sol que se põe no mar e o volume da música é a onda em que você avança](docs/screenshots/now-playing.png)

</div>

O Swell é escrito em Rust com [GPUI](https://gpui.rs) e
[GStreamer](https://gstreamer.freedesktop.org/). A capa do que está tocando
colore a janela inteira e se põe como um sol conforme a música avança. Sua
biblioteca abre instantaneamente a partir de um cache local, o FLAC Hi-Res
chega ao servidor de som sem ser alterado, e a interface se adapta de
janelas do tamanho de um celular a desktops largos.

> [!NOTE]
> O Swell não é afiliado, endossado nem suportado pelo TIDAL. Ele usa as
> APIs não oficiais do TIDAL, que podem mudar sem aviso, e requer uma
> assinatura paga do TIDAL.

## Índice

- [Recursos](#recursos)
- [Capturas de tela](#capturas-de-tela)
- [Instalação](#instalação)
- [Login e qualidade de áudio](#login-e-qualidade-de-áudio)
- [Reprodução bit-perfect](#reprodução-bit-perfect)
- [Idiomas](#idiomas)
- [Privacidade](#privacidade)
- [Desenvolvimento](#desenvolvimento)
- [Licença](#licença)

## Recursos

**Navegar**
- Início: seu feed personalizado do TIDAL (atalhos, mixes, recomendações,
  reproduzidas recentemente), que carrega mais conforme você rola. Explorar:
  páginas editoriais, gêneros, climas e décadas.
- Pesquisa enquanto você digita, com filtros (faixas, álbuns, artistas,
  playlists), um melhor resultado, pesquisas recentes e paginação; colar um
  link do TIDAL o abre.
- Páginas de álbum, artista, playlist, mix e rádio, com créditos, resenhas,
  biografias, artistas semelhantes e páginas “Ver tudo”.
- Links `tidal://` e `https://tidal.com/…` abrem no Swell.

**Sua coleção**
- Milhares de faixas favoritas, virtualizadas, com filtro e ordenação
  instantâneos; álbuns, artistas, playlists e mixes favoritos; reproduzidas
  recentemente.
- Corações em tudo (faixas, álbuns, artistas, playlists, mixes), a partir de
  uma única requisição para a biblioteca inteira.
- Crie, renomeie, descreva, publique e exclua playlists; adicione faixas por
  um menu ou arrastando-as para uma playlist da barra lateral; remova e
  reordene, com opção de desfazer.

**Reprodução**
- Hi-Res Lossless (FLAC de até 24 bits/192 kHz), [bit-perfect](#reprodução-bit-perfect).
- Reprodução sem pausas, ReplayGain opcional (faixa ou álbum), escolha do
  dispositivo de saída.
- Uma fila de verdade: reproduzir em seguida, adicionar à fila, pular,
  remover, reordenar, limpar com opção de desfazer; aleatório, repetir
  tudo/uma, histórico.
- Sobrevive a quedas de rede e a URLs de stream expiradas, retomando na
  mesma posição.
- Letras sincronizadas que acompanham a música e permitem pular com um
  clique.
- Restaura a fila e a posição ao iniciar; temporizador de sono; notificações
  da área de trabalho; mantém o sistema ativo durante a reprodução.
- MPRIS no Linux: teclas de mídia, widgets da área de trabalho e `playerctl`
  funcionam.

**Interface**
- A janela usa as cores da capa, sempre com texto legível. A capa, animada
  se o álbum tiver uma, se põe conforme a música avança, e o volume da
  própria música é a onda em que você se desloca, no ritmo dela.
- Três visões à mão: sua coleção, o que está tocando e a letra, com uma barra
  lateral e um painel da fila que abrem em qualquer uma delas.
- Em repouso quando não é visto: em pausa ou com a janela oculta, nada é
  desenhado.
- Controle total pelo teclado (Espaço, ←/→, 1/2/3, /, Q…; Ctrl+? lista todos
  os atalhos), menus com o botão direito e arrastar e soltar.
- Inglês, espanhol, francês, alemão, italiano, português (Brasil), russo,
  japonês, coreano e chinês (simplificado e tradicional).

## Capturas de tela

| Um álbum | Letras sincronizadas |
|---|---|
| ![A página de um álbum com as faixas, a barra lateral e o player](docs/screenshots/album.png) | ![Letras sincronizadas saindo da água](docs/screenshots/lyrics.png) |
| **Pesquisa** | **A fila** |
| ![Resultados da pesquisa com um melhor resultado e faixas](docs/screenshots/search.png) | ![O painel da fila aberto ao lado de um álbum](docs/screenshots/queue.png) |

<p align="center">
  <img src="docs/screenshots/narrow.png" width="300" alt="O player em uma janela estreita">
</p>

As músicas, os artistas e as capas destas imagens são inventados.

## Instalação

Os pacotes de cada versão estão na
[página de Releases](https://github.com/oxakromax/swell-player/releases).
O Swell requer um driver gráfico com Vulkan ou OpenGL ES e GStreamer com os
plugins base e good; os pacotes instalam essas dependências.

### Arch Linux (AUR)

O pacote do AUR está a caminho. Até lá, compile o mesmo PKGBUILD a partir
deste repositório:

```bash
git clone https://github.com/oxakromax/swell-player.git
cd swell-player/packaging/aur/swell-player   # or swell-player-git
makepkg -si
```

Quando estiver no AUR: `yay -S swell-player` (ou `swell-player-git`).

### Flatpak

Baixe o pacote `.flatpak` na página de Releases e instale-o (ele usa o
runtime do GNOME do Flathub). Uma página no Flathub está nos planos.

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user ./swell-player-*.flatpak
flatpak run io.github.oxakromax.SwellPlayer
```

### Debian e Ubuntu

Requer Ubuntu 24.04, Debian 13 (trixie) ou mais recente. Baixe o `.deb` na
página de Releases:

```bash
sudo apt install ./swell-player_*.deb
```

### Fedora

Baixe o `.rpm` na página de Releases:

```bash
sudo dnf install ./swell-player-*.rpm
```

### Windows

Baixe o instalador (ou o `.zip` portátil) na página de Releases. As builds
ainda não são assinadas, então o SmartScreen pode avisar sobre um app não
reconhecido: escolha **Mais informações → Executar assim mesmo**.

### macOS

Baixe o `.dmg` na página de Releases e arraste o Swell para Aplicativos. O
app ainda não é notarizado, então, na primeira vez, clique com o botão
direito (ou com Control) nele e escolha **Abrir**; no macOS 15 e posteriores,
abra-o uma vez e depois permita-o em **Ajustes do Sistema → Privacidade e
Segurança → Abrir Mesmo Assim**. Como cada versão é assinada ad hoc, o macOS
pode pedir novamente acesso ao item do Chaveiro do Swell após uma
atualização: escolha **Sempre Permitir**. Os links `tidal://` ainda não
abrem o Swell no macOS, e a imagem de disco Intel (x86_64) é feita na base
do melhor esforço, então uma versão pode não tê-la.

As builds para Windows e macOS são mais novas que a do Linux: o MPRIS e as
notas sobre bit-perfect abaixo são específicos do Linux.

### A partir do código-fonte

Você precisa do Rust ≥ 1.96 ([rustup](https://rustup.rs) se o da sua
distribuição for mais antigo), um compilador C, CMake, GLib ≥ 2.80,
GStreamer ≥ 1.24, SQLite e as bibliotecas abaixo.

<details>
<summary>Dependências de compilação por distribuição</summary>

```bash
# Arch Linux
sudo pacman -S --needed rust cmake pkgconf sqlite fontconfig wayland libxcb \
    libxkbcommon libxkbcommon-x11 gstreamer gst-plugins-base gst-plugins-good

# Ubuntu 24.04 / Debian 13: their rustc is too old, so install Rust with rustup
sudo apt install build-essential cmake pkg-config libsqlite3-dev \
    libfontconfig-dev libfreetype-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libgstreamer1.0-dev \
    libgstreamer-plugins-base1.0-dev gstreamer1.0-plugins-good

# Fedora
sudo dnf install cargo gcc-c++ cmake pkgconf-pkg-config sqlite-devel glib2-devel \
    fontconfig-devel freetype-devel wayland-devel libxcb-devel libxkbcommon-devel \
    libxkbcommon-x11-devel gstreamer1-devel gstreamer1-plugins-base-devel \
    gstreamer1-plugins-good
```

O `gst-plugins-good` fornece o demuxer DASH (`dashdemux2`) usado nos streams
Hi-Res.

</details>

```bash
make                  # cargo build --release --locked
sudo make install     # binary, desktop entry, icon, metainfo under /usr/local
```

`make install PREFIX=/usr DESTDIR=…` prepara uma instalação para
empacotamento, e `sudo make uninstall` a remove. O binário também roda
diretamente de `target/release/swell-player`, pois os ícones e as traduções
são embutidos.

### Atualizações

O Swell procura uma nova versão no GitHub logo depois de iniciar e, em
seguida, uma vez por dia; **Preferências → Geral → Atualizações** desativa
isso ou verifica na hora. O que acontece com uma nova versão depende de como
o Swell foi instalado:

| Instalado com | Nova versão |
|---|---|
| Instalador do Windows, só para você (o padrão) | Baixada, conferida com o `SHA256SUMS` da versão e instalada quando você fecha o Swell, ou na hora com **Reiniciar** |
| `.dmg` do macOS | O mesmo, quando o Swell pode gravar na pasta onde o app está; caso contrário, o Swell baixa a nova imagem de disco e se oferece para abri-la |
| Pacotes Linux, Flatpak, tarball, `.zip` portátil do Windows, instalador do Windows para todos os usuários | Uma notificação com um link para a versão: atualize da mesma forma que você instalou |

Distribuições que entregam as atualizações por conta própria podem compilar
o Swell sem as verificações (veja
[packaging/README.md](packaging/README.md#update-checks)), e as builds
executadas a partir da árvore de código-fonte não verificam nada.

## Login e qualidade de áudio

O TIDAL não permite que apps de terceiros registrem seus próprios clientes
OAuth, então o Swell, como todo cliente TIDAL de código aberto, faz login
como um dos apps do próprio TIDAL. O tipo de login que você escolhe define
qual deles, e isso limita a qualidade:

| Login | Como funciona | Melhor qualidade |
|---|---|---|
| **Navegador** (recomendado) | O Swell abre a página de login do TIDAL no seu navegador. Depois que você entra, o TIDAL cai em uma página que diz “Oops”; copie o endereço dessa página de volta para o Swell. | **Hi-Res Lossless**: FLAC de até 24 bits/192 kHz |
| **Código de dispositivo** | O Swell mostra um código curto; aprove-o em `link.tidal.com` a partir de qualquer dispositivo. | **Lossless**: FLAC 16 bits/44,1 kHz |

Escolha a qualidade do streaming em **Preferências → Reprodução**. O selo de
formato na barra do player mostra o que está de fato sendo entregue.

## Reprodução bit-perfect

Com a normalização desativada e o volume em 100 %, o Swell mantém o formato
do stream até o PipeWire: uma faixa de 24 bits/96 kHz chega a ele como
24 bits a 96 kHz. O selo de formato na barra do player abre um popover que
diz se a saída é bit-perfect e, se não for, por quê.

O PipeWire então decide o que a placa de som recebe. Por padrão, ele roda em
uma única taxa (geralmente 48 kHz) e reamostra todo o resto. Para que ele
acompanhe a taxa de cada faixa, permita as taxas comuns, por exemplo em
`~/.config/pipewire/pipewire.conf.d/10-rates.conf`:

```
context.properties = {
    default.clock.allowed-rates = [ 44100 48000 88200 96000 176400 192000 ]
}
```

depois reinicie o PipeWire (`systemctl --user restart pipewire`). O `pw-top`
mostra o que chega ao dispositivo.

## Idiomas

O Swell fala **inglês**, **espanhol**, **francês**, **alemão**,
**italiano**, **português (Brasil)**, **russo**, **japonês**, **coreano** e
**chinês** (simplificado e tradicional). Ele segue o idioma do sistema
automaticamente (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`, como o
gettext), e você pode alterá-lo nas **Preferências**. O conteúdo do próprio
TIDAL (textos editoriais, títulos de páginas) é solicitado no mesmo idioma,
então uma tela nunca mistura dois.

Quer o Swell no seu idioma? Veja [docs/translating.md](docs/translating.md).

## Privacidade

- Os **tokens** ficam no chaveiro do seu sistema (no Linux, o Secret
  Service: GNOME Keyring, KWallet, KeePassXC…, ou o portal de segredos no
  Flatpak), nunca em texto simples no disco. Eles são renovados pouco antes
  de expirar, e problemas de rede nunca encerram sua sessão.
- **Em cache no seu computador:** as respostas do TIDAL e sua biblioteca
  (`~/.cache/swell-player/library.sqlite3`), capas, os primeiros segundos
  das faixas que você ouviu ou ia ouvir (`~/.cache/swell-player/audio/`, só
  áudio, no máximo 512 MB), suas configurações, a fila salva e as pesquisas
  recentes. As Preferências podem limpar o cache; desconectar apaga os
  tokens, o cache, a fila salva e o histórico de pesquisas.
- **Sem telemetria.** O Swell se conecta apenas aos servidores do TIDAL, para
  o que você pede que ele mostre ou reproduza, e uma vez por dia ao GitHub
  para procurar uma nova versão, sem enviar nada além da versão do Swell (veja
  [Atualizações](#atualizações)). Não há análises, relatórios de falhas nem
  outros serviços de terceiros.

## Desenvolvimento

```bash
cargo run --release
cargo test --release
cargo clippy --release --all-targets
```

O [CONTRIBUTING.md](CONTRIBUTING.md) explica como compilar, testar, as
variáveis de ambiente de depuração (abrir uma página, reproduzir uma faixa
ou renderizar a janela em um PNG sem monitor) e como enviar alterações.
O [docs/architecture.md](docs/architecture.md) explica como o código está
organizado; o [docs/features.md](docs/features.md) é o escopo de recursos e
o [docs/design.md](docs/design.md) a especificação da interface (em
espanhol). As notas de versão estão no [CHANGELOG.md](CHANGELOG.md).

Encontrou um problema de segurança? Reporte-o em particular: veja o
[SECURITY.md](SECURITY.md).

## Licença

O Swell é software livre: você pode redistribuí-lo e/ou modificá-lo sob os
termos da Licença Pública Geral GNU, conforme publicada pela Free Software
Foundation, na versão 3 da Licença ou (a seu critério) em qualquer versão
posterior. Veja [COPYING](COPYING).

TIDAL é uma marca registrada de seu proprietário, usada aqui apenas para
dizer com o que o Swell funciona.
