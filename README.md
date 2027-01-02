<div align="center">

**English** · [Português](README.pt-BR.md)

<img src="assets/icons/icon-256.png" width="128" height="128" alt="Any Browser icon">

# Any Browser

**A fast desktop client for Amazon S3 and compatible services.**
A native interface inspired by Finder, written 100% in Rust, for Linux, Windows and macOS.

![Rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange?logo=rust)
![egui](https://img.shields.io/badge/UI-egui%20%2B%20OpenGL-blue)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-lightgrey)
![MIT license](https://img.shields.io/badge/license-MIT-green)
![Status](https://img.shields.io/badge/status-in%20development-yellow)

[Features](#features) ·
[Screenshots](#screenshots) ·
[Installation](#installation) ·
[Shortcuts](#shortcuts) ·
[Development](#development)

<img src="docs/screenshots/lista.png" alt="Any Browser showing a folder as a list, with the info panel" width="860">

</div>

## About

Any Browser is a file manager for S3 buckets: Amazon S3, MinIO, Cloudflare R2,
Wasabi, Backblaze B2, DigitalOcean Spaces and any compatible service. There is
no embedded browser: the interface is drawn directly on the GPU with
[egui](https://github.com/emilk/egui), opens in less than a second and lists
tens of thousands of files without stuttering.

## Features

**Browsing**
- Tabs, history (back and forward) and a path bar
- Three views: list, icons and gallery
- Image thumbnails, off by default ("More actions" menu): to make each one, the
  app downloads the whole image. Without them, the icon of the file type is shown
- Quick Look (Space) for images and text, without saving the file
- Natural sorting, selection with Ctrl/Shift, and jumping to an item by typing its name
- Light and dark mode, following the system
- Interface in English and Portuguese, in the system's language or the one chosen
  in the account menu
- Large folders load little by little as you scroll, to spend fewer requests

**Search**
- Instant filter in the open folder (over the items already loaded)
- Search by name in the folder and its subfolders or in the whole bucket (files
  and folders), pausing every 50 thousand objects to limit the cost

**Transfers**
- Upload and download files and folders, also by dragging them into the window
- A queue with 4 transfers in parallel, progress, speed and time left
- A panel at the bottom of the window to follow the whole queue while browsing:
  overall progress, filters (active, paused, failed, finished) and actions for
  everything in the filter. Open it from the transfers button
- Pause, resume or cancel one by one or all at once; automatic retries after
  network failures
- The queue survives restarts: uploads go on from the last part the server
  confirmed, and downloads from the bytes already received
- Files over 16 MB are sent in parts (multipart)

**Organizing**
- New folder, rename in place, copy, cut and paste (also between buckets)
- Drag items to folders, tabs, buckets or the path bar
- A Trash for each bucket, with "Put back" and "Empty"
- Undo (`Ctrl+Z`) for deleting, moving, renaming, copying and creating folders

**S3 features**
- Temporary links (presigned URLs)
- Metadata and headers (Content-Type, Cache-Control…)
- Permissions (private or public ACL)
- Versions: list, download, restore and delete; turn versioning on or suspend it
- Folder sync in both directions, with a preview of what will change

**Accounts**
- Several accounts, on AWS or a compatible endpoint, with optional path-style
- Disconnect, reconnect and remove accounts from the account menu, in the
  sidebar. Removing only takes the account out of Any Browser: nothing changes in S3
- Read-only by default: you can view, download and create links. Uploading,
  creating, renaming, moving and deleting only work after you turn on editing,
  account by account, in the account menu or with the padlock in the toolbar.
  Accounts saved by earlier versions also start as read-only
- The secret key is kept in the system's password vault (Secret Service on
  Linux, Credential Manager on Windows, Keychain on macOS)

## Screenshots

The screenshots show the interface in Portuguese.

<table>
  <tr>
    <td><img src="docs/screenshots/icones.png" alt="Icon view with thumbnails"></td>
    <td><img src="docs/screenshots/galeria.png" alt="Gallery view in dark mode"></td>
  </tr>
  <tr>
    <td align="center">Icons with thumbnails</td>
    <td align="center">Gallery (dark mode)</td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/busca.png" alt="Searching the whole bucket"></td>
  </tr>
  <tr>
    <td colspan="2" align="center">Searching the whole bucket</td>
  </tr>
</table>

## Installation

Download the package for your system from the
[latest release](https://github.com/mauriciofsnts/any-browser/releases/latest):

| System | Package |
| --- | --- |
| Fedora, RHEL/AlmaLinux 9+ | `any-browser-linux-x86_64.rpm` |
| Ubuntu 22.04+, Debian 12+ | `any-browser-linux-x86_64.deb` |
| Other distributions (glibc 2.34+) | `any-browser-linux-x86_64.tar.gz` |
| Windows 10 and 11 | `any-browser-windows-x86_64-setup.exe` |
| macOS 11+ (Apple Silicon and Intel) | `any-browser-macos-universal.dmg` |

On Linux on ARM, replace `x86_64` with `aarch64`.

**Fedora, RHEL and AlmaLinux**

```sh
sudo dnf install https://github.com/mauriciofsnts/any-browser/releases/latest/download/any-browser-linux-x86_64.rpm
```

**Ubuntu and Debian**

```sh
curl -fLo /tmp/any-browser.deb https://github.com/mauriciofsnts/any-browser/releases/latest/download/any-browser-linux-x86_64.deb
sudo apt install /tmp/any-browser.deb
```

**Windows and macOS**

The packages do not have a paid digital signature yet, so the system warns you
the first time you open the app:

- Windows: in the SmartScreen warning, click "More info" and then "Run anyway".
- macOS: drag the app to Applications, try to open it once, then allow it in
  System Settings → Privacy & Security → "Open Anyway".

To update, install the new version over the old one.

## Building from source

### Requirements

- [Rust](https://rustup.rs) 1.85 or newer
- A C compiler and CMake (used by the cryptography library of the AWS SDK)

<details>
<summary><b>Linux: system dependencies</b></summary>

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

Keeping the secret key in the vault needs a running Secret Service (GNOME
Keyring or KWallet). Without one the app still works, but it keeps the key in
the settings file and tells you so.

The open and save dialogs use the XDG Desktop Portal (`xdg-desktop-portal` with
`xdg-desktop-portal-gtk` or `-kde`).

</details>

### Build and run

```sh
git clone https://github.com/mauriciofsnts/any-browser.git
cd any-browser
cargo build --release
./target/release/any-browser
```

<details>
<summary><b>Linux: entry in the applications menu</b></summary>

```sh
install -Dm755 target/release/any-browser ~/.local/bin/any-browser
install -Dm644 assets/icons/icon-256.png ~/.local/share/icons/hicolor/256x256/apps/any-browser.png
install -Dm644 assets/any-browser.desktop ~/.local/share/applications/any-browser.desktop
```

</details>

## Shortcuts

`Ctrl` on Windows and Linux, `⌘` on macOS.

| Action | Shortcut |
| --- | --- |
| Open | Double-click, `Ctrl+O`, `Ctrl+↓` |
| Quick Look | `Space` (the arrows move between files) |
| Rename | `Enter`, `F2` or a click on the name of the selected item |
| Parent folder | `Ctrl+↑`, `Backspace` |
| Back / Forward | `Ctrl+[` / `Ctrl+]` |
| List / Icons / Gallery | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| New tab / Close tab | `Ctrl+T` / `Ctrl+W` |
| Next / previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Open folder in a new tab | `Ctrl` + double-click |
| New folder | `Ctrl+Shift+N` |
| Upload files | `Ctrl+Shift+U` |
| Copy / Cut / Paste | `Ctrl+C` / `Ctrl+X` / `Ctrl+V` |
| Copy path | `Ctrl+Shift+C` |
| Move to Trash | `Delete`, `Ctrl+Backspace` |
| Delete forever | `Shift+Delete`, `Ctrl+Alt+Backspace` |
| Undo | `Ctrl+Z` |
| Search | `Ctrl+F` |
| Info | `Ctrl+I` |
| Accounts | `Ctrl+,` |
| Refresh | `Ctrl+R`, `F5` |
| Select all | `Ctrl+A` |

When dragging items, hold `Alt` to copy instead of moving.

## Where the data is

| System | Folder |
| --- | --- |
| Linux | `~/.config/any-browser/` |
| Windows | `%APPDATA%\anybrowser\any-browser\config\` |
| macOS | `~/Library/Application Support/dev.anybrowser.any-browser/` |

- `accounts.json`: accounts (the secret key is in the system's vault)
- `state.json`: window preferences
- `transfers.json`: unfinished transfers

The Trash lives inside each bucket, under the hidden prefix
`.anybrowser-trash/`, which the app leaves out of the list, the search and the
sync. Moving to the Trash copies the objects on the server: very large folders
take a while, and objects over 5 GB cannot be moved this way (use "Delete
forever").

## Development

### Structure

```
src/
├── main.rs            window and async runtime
├── i18n.rs            languages of the interface
├── core/              everything that is not interface
│   ├── accounts.rs    accounts and password vault
│   ├── s3/            S3 operations (buckets, listing and search, objects, versions, ACL)
│   ├── transfer/      transfer queue with pause, resume and persistence
│   ├── sync.rs        folder sync plan
│   ├── trash.rs       a Trash for each bucket
│   └── local_files.rs folders on the computer
├── ui/                look and reusable controls
│   ├── theme.rs       Apple-style theme (colors, fonts)
│   ├── widgets/       buttons, fields, sheets, menus…
│   ├── format.rs      sizes, dates and durations as text
│   └── file_kind.rs   icon and kind of a file from its name
├── app/               the screens, which bring core and ui together
│   ├── mod.rs         App, messages from background tasks, window layout
│   ├── state.rs       state types
│   ├── session.rs     connecting, accounts, read-only mode
│   ├── browse.rs      navigation, listing, search, selection
│   ├── visited.rs     visited folders, kept so going back is instant
│   ├── file_ops.rs    upload, download, copy, rename, Trash, undo
│   ├── tabs.rs        tabs
│   ├── input.rs       keyboard, drag and drop
│   ├── preview.rs     Quick Look and thumbnails
│   ├── inspector.rs   info panel
│   ├── demo.rs        demo mode
│   ├── views/         list, icons, gallery
│   ├── chrome/        toolbar, sidebar, path bar, transfers, notifications
│   └── sheets/        dialogs: accounts, confirmation, name, link, sync
└── tests.rs           end-to-end tests
```

`app` uses `core` and `ui`; `core` and `ui` use neither `app` nor each other.
All three use `i18n`.

### Languages

Every text of the interface is written in all languages where it is used:

```rust
tr!("Empty folder", "Pasta vazia")
trf!("{n} items", "{n} itens")
```

To add a language, include it in `Lang` and in both macros of `src/i18n.rs`: the
compiler points out every text still to be translated.

### Tests

The end-to-end tests run against a real S3 server. A quick way is
[`s3s-fs`](https://github.com/Nugine/s3s):

```sh
cargo install s3s-fs --features binary
s3s-fs --host 127.0.0.1 --port 8014 --access-key testkey --secret-key testsecret123 /tmp/s3data
S3_TEST_ENDPOINT=http://127.0.0.1:8014 S3_TEST_ACCESS_KEY=testkey S3_TEST_SECRET_KEY=testsecret123 cargo test
```

Without these variables the end-to-end tests are skipped and only the unit
tests run.

### Demo mode

To take screenshots there is a mode that connects to an in-memory account (it
saves no settings), opens a folder, takes a screenshot and quits:

```sh
ANYBROWSER_DEMO=http://127.0.0.1:8014,testkey,testsecret123 \
ANYBROWSER_DEMO_BUCKET=photos ANYBROWSER_DEMO_SELECT=photo.png \
ANYBROWSER_DEMO_SHOW=info ANYBROWSER_LANG=en ANYBROWSER_THEME=dark \
ANYBROWSER_SCREENSHOT=screen.png ./target/debug/any-browser
```

| Variable | Values |
| --- | --- |
| `ANYBROWSER_DEMO_SHOW` | `info`, `quicklook`, `accounts`, `confirm`, `share`, `sync`, `transfers`, `queue`, `toast`, `undo`, `tabs`, `readonly`, `thumbs`, `disconnected`, `trash` (this one moves the selection to the Trash on the test server) |
| `ANYBROWSER_DEMO_VIEW` | `icons`, `gallery` |
| `ANYBROWSER_DEMO_SEARCH` | text to search for in the whole bucket |
| `ANYBROWSER_DEMO_PREFIX` | folder to open inside the bucket |
| `ANYBROWSER_LANG` | `en`, `pt` |
| `ANYBROWSER_THEME` | `light`, `dark` |

### Publishing a version

Update `version` in `Cargo.toml` (and `Cargo.lock`, with `cargo check`), commit,
and push a tag with the same number:

```sh
git tag v0.1.0
git push origin v0.1.0
```

The `Release` workflow builds the Linux, Windows and macOS packages and
publishes the release. To only test the packages, run the workflow by hand from
the Actions tab. The scripts are in `packaging/`; the Linux packages can also be
built locally:

```sh
podman run --rm -v "$PWD:/src:Z" -w /src almalinux:9 packaging/linux.sh
```

## Credits

- [Inter](https://rsms.me/inter/) font, SIL Open Font License 1.1 (`assets/fonts/Inter-OFL.txt`)
- [Phosphor](https://phosphoricons.com) icons, MIT license
- Interface with [egui/eframe](https://github.com/emilk/egui) and S3 access with the
  [AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust)

## License

Distributed under the MIT license. See [LICENSE](LICENSE).
