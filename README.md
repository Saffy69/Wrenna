<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/appearance/wrenna-dark.png">
    <img src="assets/appearance/wrenna.png" alt="" width="86">
  </picture>
</p>

<h1 align="center">Wrenna</h1>

<p align="center">
  <strong>Write the code. See the diff. Keep the conversation.</strong><br>
  A native code editor for Linux, macOS and Windows, powered by Forge. Open a folder and start working without signing in.
</p>

<p align="center">
  <a href="https://github.com/Saffy69/Wrenna/releases/tag/v1.0.0"><img alt="Stable release 1.0.0" src="https://img.shields.io/badge/stable-v1.0.0-f97316?style=flat-square"></a>
  <a href="https://github.com/Saffy69/Wrenna/actions/workflows/desktop.yml"><img alt="Desktop validation" src="https://github.com/Saffy69/Wrenna/actions/workflows/desktop.yml/badge.svg?branch=main"></a>
  <a href="docs/INSTALL.md"><img alt="Linux, macOS and Windows" src="https://img.shields.io/badge/Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-x64%20%2B%20ARM64-1769aa?style=flat-square"></a>
  <a href="rust-toolchain.toml"><img alt="Rust 1.100.1" src="https://img.shields.io/badge/Rust-1.100.1-444444?style=flat-square&amp;logo=rust"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache--2.0-227650?style=flat-square"></a>
</p>

<p align="center">
  <a href="#download"><strong>Download</strong></a> &nbsp;·&nbsp;
  <a href="#try-sierra">Try Sierra</a> &nbsp;·&nbsp;
  <a href="docs/WORKBENCH.md">Workbench guide</a> &nbsp;·&nbsp;
  <a href="#community-extensions">Extensions</a> &nbsp;·&nbsp;
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/editor-charcoal.png">
  <img width="100%" alt="Wrenna editing Rust in Sierra, with the Alpine Loop elevation profile and all 12 tests passing in the terminal" src="docs/screenshots/editor-ivory.png">
</picture>

<p align="center">
  Sierra, the built-in trail guide &nbsp;·&nbsp;
  <a href="docs/screenshots/editor-ivory.png">Ivory at sunrise</a> &nbsp;·&nbsp;
  <a href="docs/screenshots/editor-charcoal.png">Charcoal after dark</a>
</p>

## Download

Choose your operating system and processor. The app, example projects and offline guides are in the archive.

| Wrenna 1.0.0 | Intel or AMD x86-64 | ARM64 |
| --- | --- | --- |
| **macOS** | [Intel · ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/wrenna-1.0.0-macos-x86_64.zip) | [Apple silicon · ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/wrenna-1.0.0-macos-arm64.zip) |
| **Windows** | [x64 · ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/wrenna-1.0.0-windows-x86_64.zip) | [ARM64 · ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/wrenna-1.0.0-windows-arm64.zip) |
| **Linux** | [x86-64 · tar.gz](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/wrenna-1.0.0-linux-x86_64.tar.gz) | [ARM64 · tar.gz](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/wrenna-1.0.0-linux-arm64.tar.gz) |

[Installation and verification](docs/INSTALL.md) · [SHA-256 checksums](https://github.com/Saffy69/Wrenna/releases/download/v1.0.0/SHA256SUMS) · [Release notes](https://github.com/Saffy69/Wrenna/releases/tag/v1.0.0)

Extract the archive and open **Wrenna.app**, **wrenna.exe** or **wrenna**. Linux needs a glibc desktop, X11 or Wayland and Vulkan. The macOS app has an ad hoc signature without Developer ID signing or notarization. The Windows executable is unsigned. Your OS may warn or block launch.

## Try Sierra

Start with your own folder or launch the example from the extracted directory. Sierra keeps its projects and settings in a separate profile. Your saved edits will be there when you come back.

| Linux | macOS | Windows PowerShell |
| --- | --- | --- |
| `./wrenna --sierra` | `./Wrenna.app/Contents/MacOS/wrenna --sierra` | `.\wrenna.exe --sierra` |

1. Open `sierra.json` and rename **Alpine Loop**. Watch the route card update as you type.
2. Open `src/trails.rs` and jump to `walking_time` with the symbol picker. With Rust 1.85 or newer installed, run `cargo test --quiet` in **Terminal**.
3. Open **Assistant → Trail time display** to review a sample patch. It turns a duration like `0h 45m` into `45m` while keeping the calculation in minutes. The example works offline.

## At the keyboard

| Action | Linux and Windows | macOS |
| --- | --- | --- |
| Search commands and files | `Ctrl K` | `⌘ K` |
| Open a folder or find a file | `Ctrl O` / `Ctrl P` | `⌘ O` / `⌘ P` |
| Jump to a symbol | `Ctrl Shift O` | `⌘ ⇧ O` |
| Search project files | `Ctrl Shift F` | `⌘ ⇧ F` |
| Select the next occurrence | `Ctrl D` | `⌘ D` |
| Split the editor | `Ctrl Backslash` | `⌘ Backslash` |
| Toggle the terminal | `Ctrl J` | `⌘ J` |
| Switch workspaces | `Ctrl 1` through `Ctrl 6` | `⌘ 1` through `⌘ 6` |
| Show or customize shortcuts | `F1` | `F1` |

Open the palette and choose **Use VS Code** or **Use Vim**. The Vim preset includes motions, operators, visual selections and commands such as `:wq`. Press **F1** then **Tab** to add your own shortcuts. [Explore the keymaps](docs/WORKBENCH.md#keyboard-shortcuts).

**From edit to commit** — Compare files side by side, place multiple cursors and preview Markdown or images. Run a noninteractive command in the project directory and follow its output. Open **Changes** to inspect the diff, stage paths, review a local commit or switch branches. Git actions use the Git CLI.

## An assistant you can inspect

Start with `/files`, `/outline` or `/changes` offline. For model responses, connect Ollama or an OpenAI-compatible endpoint. Choose which open buffers to attach, check the destination and prompt, then confirm the request. You can stop a streamed response.

A suggested edit arrives as a diff. Apply it to the open buffer, inspect the result and save when ready. Wrenna leaves shell commands to you. [Set up a model and review your first edit](docs/WORKBENCH.md#assistant-and-models).

| Review a proposed edit | Discuss the design |
| --- | --- |
| [![Sierra's offline Assistant example with a Rust patch and Apply edit control](docs/screenshots/assistant.png)](docs/screenshots/assistant.png) | [![Sierra's sample Design conversation showing two trail covers and a reply thread](docs/screenshots/collaboration.png)](docs/screenshots/collaboration.png) |

## Conversations that stay with a project

Keep notes offline or host a **Live Session** over a LAN or the internet. Share a file, quote a message, follow a thread and reopen the discussion later. You can also move a session between machines with a `.forge-session` export.

**Share invites privately.** Anyone with an active invite can join and keep the full history and files. Names are unverified. Local history and exports are plaintext. [Read the sharing guide](docs/LIVE_SESSIONS.md).

## Community extensions

The Forge extension catalog lives [right here on GitHub](extensions). Eight packs bring **21 snippets, 9 file templates and 12 Assistant prompts** to the first release. Browse offline, refresh from GitHub when you choose and install only the packs you want.

[![Wrenna Extensions showing the eight available packs, CSS Layout Studio and its GitHub links](docs/screenshots/extensions.png)](docs/screenshots/extensions.png)

**Try a snippet.** Open **Extensions** with `Ctrl 6` or `⌘ 6`, select [Rust Field Kit](extensions/packages/forge.rust-tools/1.0.0.json) and confirm **Install**. In a Rust file, type `rsfreq`, press `Ctrl Space` and accept the completion. [See everything in the pack](docs/screenshots/rust-field-kit.png).

Wrenna downloads a versioned JSON file from this repository and checks its size, SHA-256, format and compatibility. Installed packs work offline. Updates require confirmation. Packs contribute text only, so they cannot run background services or launch scripts. VS Code extensions use a different runtime.

[Suggest a pack or a change](https://github.com/Saffy69/Wrenna/issues/new?template=extension.yml) · [Publish through a pull request](extensions/README.md#contribute-a-pack) · [Browse the catalog](extensions/index.json)

## Build and contribute

Wrenna is the desktop editor. Forge is the Rust system behind it, including project storage, extensions and Live Sessions. The interface uses GPUI. Install [rustup](https://rustup.rs/) and the [native dependencies for your platform](CONTRIBUTING.md#build-the-editor), then run the desktop app.

```sh
git clone https://github.com/Saffy69/Wrenna.git
cd Wrenna
cargo run --locked -p forge-desktop -- --sierra
```

Replace `--sierra` with `.` to open the checkout itself. The repository pins the Rust toolchain and Cargo dependencies.

[Contribution guide](CONTRIBUTING.md) · [Report a bug](https://github.com/Saffy69/Wrenna/issues/new?template=bug.yml) · [GitHub profile setup](docs/WORKBENCH.md#profile-and-github) · [Desktop builds](https://github.com/Saffy69/Wrenna/actions/workflows/desktop.yml)

Licensed under [Apache 2.0](LICENSE). Desktop archives include third-party licenses and notices.
