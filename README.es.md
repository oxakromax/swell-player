<div align="center">

[English](README.md) · **Español** · [Français](README.fr.md) · [Deutsch](README.de.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt_BR.md) · [Русский](README.ru.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [简体中文](README.zh_CN.md) · [繁體中文](README.zh_TW.md)

<img src="data/icons/scalable/apps/io.github.oxakromax.SwellPlayer.svg" width="112" alt="">

# Swell

**Un cliente de TIDAL rápido y nativo, con reproducción Hi-Res bit-perfect.**

[![CI](https://github.com/oxakromax/swell-player/actions/workflows/ci.yml/badge.svg)](https://github.com/oxakromax/swell-player/actions/workflows/ci.yml)
[![Última versión](https://img.shields.io/github/v/release/oxakromax/swell-player)](https://github.com/oxakromax/swell-player/releases/latest)
[![Licencia: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](COPYING)

![Swell reproduciendo una canción: su portada es un sol que se pone en el mar y su volumen es la ola con la que se avanza](docs/screenshots/now-playing.png)

</div>

Swell está escrito en Rust con [GPUI](https://gpui.rs) y
[GStreamer](https://gstreamer.freedesktop.org/). La portada de lo que suena
tiñe toda la ventana y se pone como un sol a medida que avanza la canción.
Tu biblioteca se abre al instante desde una caché local, el FLAC Hi-Res
llega intacto al servidor de sonido, y la interfaz se adapta desde ventanas
del tamaño de un teléfono hasta escritorios anchos.

> [!NOTE]
> Swell no está afiliado a TIDAL ni cuenta con su respaldo o soporte. Usa
> las API no oficiales de TIDAL, que pueden cambiar sin aviso, y necesita una
> suscripción de pago a TIDAL.

## Contenido

- [Funciones](#funciones)
- [Capturas de pantalla](#capturas-de-pantalla)
- [Instalación](#instalación)
- [Inicio de sesión y calidad de audio](#inicio-de-sesión-y-calidad-de-audio)
- [Reproducción bit-perfect](#reproducción-bit-perfect)
- [Idiomas](#idiomas)
- [Privacidad](#privacidad)
- [Desarrollo](#desarrollo)
- [Licencia](#licencia)

## Funciones

**Explorar**
- Inicio: tu portada personalizada de TIDAL (accesos directos, mixes,
  recomendaciones, escuchado recientemente), que carga más a medida que te
  desplazas. Explorar: páginas editoriales, géneros, estados de ánimo y
  décadas.
- Búsqueda mientras escribes, con filtros (canciones, álbumes, artistas,
  playlists), un resultado destacado, búsquedas recientes y paginación;
  pegar un enlace de TIDAL lo abre.
- Páginas de álbumes, artistas, playlists, mixes y radios, con créditos,
  reseñas, biografías, artistas similares y páginas «Ver todo».
- Los enlaces `tidal://` y `https://tidal.com/…` se abren en Swell.

**Tu colección**
- Miles de canciones favoritas, virtualizadas, con filtro y orden
  instantáneos; álbumes, artistas, playlists y mixes favoritos; escuchado
  recientemente.
- Corazones en todo (canciones, álbumes, artistas, playlists, mixes), con
  una sola petición para toda la biblioteca.
- Crea, renombra, describe, publica y elimina playlists; añade canciones
  desde un menú o arrastrándolas a una playlist de la barra lateral;
  quítalas y reordénalas, con deshacer.

**Reproducción**
- Hi-Res Lossless (FLAC hasta 24 bits/192 kHz), [bit-perfect](#reproducción-bit-perfect).
- Reproducción sin pausas, ReplayGain opcional (por canción o por álbum),
  elección del dispositivo de salida.
- Una cola de verdad: reproducir a continuación, añadir a la cola, saltar,
  quitar, reordenar, vaciar con deshacer; aleatorio, repetir todo/una,
  historial.
- Resiste cortes de red y URL de streaming caducadas, y retoma en la misma
  posición.
- Letras sincronizadas que siguen la canción y saltan a ese punto al hacer
  clic.
- Restaura la cola y la posición al iniciar; temporizador; notificaciones
  del escritorio; mantiene el sistema despierto mientras reproduce.
- MPRIS en Linux: las teclas multimedia, los widgets del escritorio y
  `playerctl` funcionan.

**Interfaz**
- La ventana toma sus colores de la portada, siempre con textos legibles.
  La portada, animada si el álbum tiene una así, se pone a medida que avanza
  la canción, y el volumen de la propia canción es la ola con la que te
  mueves por ella, al ritmo de la música.
- Tres vistas a mano: tu colección, lo que suena y la letra, con una barra
  lateral y un panel de la cola que se abren en cualquiera de ellas.
- En reposo cuando no se ve: en pausa o con la ventana oculta no dibuja nada.
- Control total por teclado (Espacio, ←/→, 1/2/3, /, Q…; Ctrl+? lista todos
  los atajos), menús con el clic derecho y arrastrar y soltar.
- En inglés, español, francés, alemán, italiano, portugués de Brasil, ruso,
  japonés, coreano y chino (simplificado y tradicional).

## Capturas de pantalla

| Un álbum | Letras sincronizadas |
|---|---|
| ![La página de un álbum con sus canciones, la barra lateral y el reproductor](docs/screenshots/album.png) | ![Letras sincronizadas que salen del agua](docs/screenshots/lyrics.png) |
| **Búsqueda** | **La cola** |
| ![Resultados de búsqueda con un resultado destacado y canciones](docs/screenshots/search.png) | ![El panel de la cola abierto junto a un álbum](docs/screenshots/queue.png) |

<p align="center">
  <img src="docs/screenshots/narrow.png" width="300" alt="El reproductor en una ventana estrecha">
</p>

Las canciones, los artistas y las portadas de estas imágenes son inventados.

## Instalación

Los paquetes de cada versión están en la
[página de Releases](https://github.com/oxakromax/swell-player/releases).
Swell necesita un controlador gráfico con Vulkan u OpenGL ES, y GStreamer
con los plugins base y good; los paquetes los instalan como dependencias.

### Arch Linux (AUR)

El paquete de AUR está en camino. Mientras tanto, compila el mismo PKGBUILD
desde este repositorio:

```bash
git clone https://github.com/oxakromax/swell-player.git
cd swell-player/packaging/aur/swell-player   # or swell-player-git
makepkg -si
```

Cuando esté en AUR: `yay -S swell-player` (o `swell-player-git`).

### Flatpak

Descarga el paquete `.flatpak` de la página de Releases e instálalo (usa el
runtime de GNOME de Flathub). Está previsto publicarlo en Flathub.

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user ./swell-player-*.flatpak
flatpak run io.github.oxakromax.SwellPlayer
```

### Debian y Ubuntu

Requiere Ubuntu 24.04, Debian 13 (trixie) o posterior. Descarga el `.deb` de
la página de Releases:

```bash
sudo apt install ./swell-player_*.deb
```

### Fedora

Descarga el `.rpm` de la página de Releases:

```bash
sudo dnf install ./swell-player-*.rpm
```

### Windows

Descarga el instalador (o el `.zip` portable) de la página de Releases.
Las compilaciones aún no están firmadas, así que SmartScreen puede advertir
de una aplicación no reconocida: elige **Más información → Ejecutar de
todas formas**.

### macOS

Descarga el `.dmg` de la página de Releases y arrastra Swell a
Aplicaciones. La aplicación aún no está notarizada, así que la primera vez
haz clic derecho (o Control-clic) sobre ella y elige **Abrir**; en macOS 15
y posteriores, ábrela una vez y luego permítela en **Ajustes del Sistema →
Privacidad y seguridad → Abrir igualmente**. Como cada versión se firma ad
hoc, macOS puede volver a pedir acceso al elemento de Swell en el Llavero
tras una actualización: elige **Permitir siempre**. Los enlaces `tidal://`
aún no abren Swell en macOS, y la imagen de disco para Intel (x86_64) se
ofrece sin garantías, así que puede faltar en alguna versión.

Las compilaciones para Windows y macOS son más recientes que la de Linux:
MPRIS y las notas sobre bit-perfect de más abajo son específicas de Linux.

### Desde el código fuente

Necesitas Rust ≥ 1.96 ([rustup](https://rustup.rs) si el de tu
distribución es más antiguo), un compilador de C, CMake, GLib ≥ 2.80,
GStreamer ≥ 1.24, SQLite y las bibliotecas de abajo.

<details>
<summary>Dependencias de compilación por distribución</summary>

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

`gst-plugins-good` aporta el demultiplexor DASH (`dashdemux2`) que se usa
para los streams Hi-Res.

</details>

```bash
make                  # cargo build --release --locked
sudo make install     # binary, desktop entry, icon, metainfo under /usr/local
```

`make install PREFIX=/usr DESTDIR=…` prepara una instalación para
empaquetar, y `sudo make uninstall` la elimina. El binario también funciona
directamente desde `target/release/swell-player`, ya que los iconos y las
traducciones van incluidos.

### Actualizaciones

Swell busca una versión nueva en GitHub poco después de arrancar y luego una
vez al día; **Preferencias → General → Actualizaciones** lo desactiva o
comprueba al instante. Lo que ocurre con una versión nueva depende de cómo
instalaste Swell:

| Instalado con | Versión nueva |
|---|---|
| Instalador de Windows, solo para ti (el predeterminado) | Se descarga, se verifica con el `SHA256SUMS` de la versión y se instala al cerrar Swell, o al instante con **Reiniciar** |
| `.dmg` de macOS | Lo mismo, si Swell puede escribir en la carpeta donde está la aplicación; si no, Swell descarga la nueva imagen de disco y se ofrece a abrirla |
| Paquetes de Linux, Flatpak, tarball, `.zip` portable de Windows, instalador de Windows para todos los usuarios | Una notificación con un enlace a la versión: actualiza de la misma forma en que instalaste |

Las distribuciones que entregan las actualizaciones por su cuenta pueden
compilar Swell sin las comprobaciones (consulta
[packaging/README.md](packaging/README.md#update-checks)), y las
compilaciones que se ejecutan desde el árbol de código fuente no comprueban
nada.

## Inicio de sesión y calidad de audio

TIDAL no permite que las aplicaciones de terceros registren sus propios
clientes OAuth, así que Swell, como todo cliente de TIDAL de código
abierto, inicia sesión como una de las aplicaciones de TIDAL. El método de
inicio de sesión que elijas decide cuál, y eso limita la calidad:

| Inicio de sesión | Cómo funciona | Mejor calidad |
|---|---|---|
| **Navegador** (recomendado) | Swell abre la página de inicio de sesión de TIDAL en tu navegador. Tras iniciar sesión, TIDAL te lleva a una página que dice "Oops"; copia la dirección de esa página de vuelta en Swell. | **Hi-Res Lossless**: FLAC hasta 24 bits/192 kHz |
| **Código de dispositivo** | Swell muestra un código corto; apruébalo en `link.tidal.com` desde cualquier dispositivo. | **Lossless**: FLAC 16 bits/44,1 kHz |

Elige la calidad de streaming en **Preferencias → Reproducción**. La
etiqueta de formato de la barra del reproductor muestra lo que realmente
se está recibiendo.

## Reproducción bit-perfect

Con la normalización desactivada y el volumen al 100 %, Swell mantiene el
formato del stream hasta PipeWire: una canción de 24 bits/96 kHz le llega
como 24 bits a 96 kHz. La etiqueta de formato de la barra del reproductor
abre un popover que indica si la salida es bit-perfect y, si no, por qué.

Luego PipeWire decide qué recibe la tarjeta de sonido. Por defecto funciona
a una sola frecuencia (a menudo 48 kHz) y remuestrea todo lo demás. Para
que siga la frecuencia de cada canción, permite las frecuencias habituales,
por ejemplo en `~/.config/pipewire/pipewire.conf.d/10-rates.conf`:

```
context.properties = {
    default.clock.allowed-rates = [ 44100 48000 88200 96000 176400 192000 ]
}
```

y reinicia PipeWire (`systemctl --user restart pipewire`). `pw-top` muestra
lo que llega al dispositivo.

## Idiomas

Swell habla **inglés**, **español**, **francés**, **alemán**,
**italiano**, **portugués de Brasil**, **ruso**, **japonés**, **coreano** y
**chino** (simplificado y tradicional). Sigue automáticamente el idioma del
sistema (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`, como gettext), y
puedes cambiarlo en **Preferencias**. El contenido propio de TIDAL (textos
editoriales, títulos de páginas) se pide en el mismo idioma, para que una
pantalla nunca mezcle dos.

¿Quieres Swell en tu idioma? Consulta [docs/translating.md](docs/translating.md).

## Privacidad

- **Los tokens** se guardan en el llavero del sistema (en Linux, el Secret
  Service: GNOME Keyring, KWallet, KeePassXC…, o el portal de secretos en
  Flatpak), nunca en el disco como texto plano. Se renuevan poco antes de
  caducar, y los problemas de red nunca cierran tu sesión.
- **Guardado en tu equipo:** las respuestas de TIDAL y tu biblioteca
  (`~/.cache/swell-player/library.sqlite3`), las portadas, los primeros
  segundos de las canciones que escuchaste o ibas a escuchar
  (`~/.cache/swell-player/audio/`, solo audio, 512 MB como máximo), tus
  ajustes, la cola guardada y las búsquedas recientes. Preferencias permite
  vaciar la caché; cerrar sesión borra los tokens, la caché, la cola
  guardada y el historial de búsqueda.
- **Sin telemetría.** Swell solo se conecta a los servidores de TIDAL, para lo
  que le pides mostrar o reproducir, y una vez al día a GitHub para buscar una
  versión nueva, algo que no envía más que la versión de Swell (consulta
  [Actualizaciones](#actualizaciones)). No tiene analíticas, informes de
  fallos ni otros servicios de terceros.

## Desarrollo

```bash
cargo run --release
cargo test --release
cargo clippy --release --all-targets
```

[CONTRIBUTING.md](CONTRIBUTING.md) explica cómo compilar y probar, las
variables de entorno de depuración (abrir una página, reproducir una
canción o guardar la ventana como PNG sin pantalla) y cómo enviar cambios.
[docs/architecture.md](docs/architecture.md) explica cómo está organizado
el código; [docs/features.md](docs/features.md) es el alcance de las
funciones y [docs/design.md](docs/design.md) la especificación de la
interfaz (en español). Las notas de versión están en
[CHANGELOG.md](CHANGELOG.md).

¿Encontraste un problema de seguridad? Infórmalo de forma privada: consulta
[SECURITY.md](SECURITY.md).

## Licencia

Swell es software libre: puedes redistribuirlo y/o modificarlo según los
términos de la Licencia Pública General de GNU publicada por la Free
Software Foundation, ya sea la versión 3 de la Licencia o (a tu elección)
cualquier versión posterior. Consulta [COPYING](COPYING).

TIDAL es una marca registrada de su propietario, usada aquí solo para decir
con qué funciona Swell.
