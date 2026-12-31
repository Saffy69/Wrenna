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
  <a href="https://github.com/Saffy69/Wrenna/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/Saffy69/Wrenna?label=stable&amp;color=f97316&amp;style=flat-square"></a>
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

[Latest published release](https://github.com/Saffy69/Wrenna/releases/latest) · [Installation and upgrades](docs/INSTALL.md) · [Changes in 1.1.0](docs/releases/1.1.0.md)

Choose a **Wrenna 1.1.0** download for your operating system and processor. The ZIP files are portable builds.

| Platform | Intel or AMD x86-64 | ARM64 |
| --- | --- | --- |
| **macOS** | [Intel DMG](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-macos-x86_64.dmg) · [ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-macos-x86_64.zip) | [Apple silicon DMG](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-macos-arm64.dmg) · [ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-macos-arm64.zip) |
| **Windows** | [x64 Setup](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-windows-x86_64.exe) · [ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-windows-x86_64.zip) | [ARM64 Setup](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-windows-arm64.exe) · [ZIP](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-windows-arm64.zip) |
| **Linux** | [x86-64 tar.gz](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-linux-x86_64.tar.gz) | [ARM64 tar.gz](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/wrenna-1.1.0-linux-arm64.tar.gz) |

[SHA-256 checksums](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/SHA256SUMS)

On Windows, open Setup and follow the prompts. On macOS, open the DMG and drag **Wrenna** to **Applications**. On Linux, extract the archive and open `wrenna` on a glibc desktop with X11 or Wayland and Vulkan. Windows builds are unsigned. macOS builds use an ad hoc signature without notarization. Device policies may block launch.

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
| Select next or all occurrences | `Ctrl D` / `Ctrl Shift L` | `⌘ D` / `⌘ ⇧ L` |
| Split the editor | `Ctrl Backslash` | `⌘ Backslash` |
| Toggle the terminal | `Ctrl J` | `⌘ J` |
| Switch workspaces | `Ctrl 1` through `Ctrl 6` | `⌘ 1` through `⌘ 6` |
| Show or customize shortcuts | `F1` | `F1` |

Open the palette and choose **Use VS Code** or **Use Vim**. The Vim preset includes motions, operators, visual selections and commands such as `:wq`. Press **F1** then **Tab** to add your own shortcuts. [Explore the keymaps](docs/WORKBENCH.md#keyboard-shortcuts).

**From edit to commit** — Type `!` in an HTML file and press Tab for an HTML5 page. Try `</` to complete a closing tag. Import symbols into a [project map](docs/WORKBENCH.md#project-map), connect nodes with **Ctrl L** and double-click a source node to return to code. In **Terminal**, press **Ctrl Shift D** for a second shell or **Shift-click** an existing tab to pair it. Drag the divider to resize both panes.

**Changes** stages files, reviews commits and switches branches. Open **GitHub and local history** from the command palette to inspect local commits offline. With GitHub connected, compare a fork, sync repositories or review a pull request. [Explore repository shortcuts and permissions](docs/WORKBENCH.md#repositories-and-reviews).

## An assistant you can inspect

Start offline with `/files`, `/outline` or `/changes`. In **Models**, configure OpenAI, Anthropic Claude, Ollama or a compatible gateway. Choose a role in **Agents** and grant only the tools you need.

[![The Agents view in Sierra with Developer, Reviewer and Researcher roles and a local session history](docs/screenshots/agents.png)](docs/screenshots/agents.png)

Ask a Reviewer to check the selected code. Inspect the proposed action first, then decide whether to share the selected text with the model. You can withhold a result even after allowing the read. [Review editor context and Git changes](docs/WORKBENCH.md#review-editor-context-and-git-changes).

**Suggest edit** changes an open buffer for you to inspect and save. An approved **Edit files** agent action writes the reviewed changes to disk. An approved command runs with your operating system permissions. [Review an agent task](docs/WORKBENCH.md#run-an-agent).

| Review a proposed edit | Discuss the design |
| --- | --- |
| [![Sierra's offline Assistant example with a Rust patch and Apply edit control](docs/screenshots/assistant.png)](docs/screenshots/assistant.png) | [![Sierra's sample Design conversation showing two trail covers and a reply thread](docs/screenshots/collaboration.png)](docs/screenshots/collaboration.png) |

## Conversations that stay with a project

Keep notes offline or host a **Live Session** over a LAN or the internet. Share a file, quote a message, follow a thread and reopen the discussion later. You can also move a session between machines with a `.forge-session` export.

**Share invites privately.** Anyone with an active invite can join and keep the full history and files. Names are unverified. Local history and exports are plaintext. [Read the sharing guide](docs/LIVE_SESSIONS.md).

## Community extensions

The Forge extension catalog lives [right here on GitHub](extensions). Eight packs bring **21 snippets, 9 file templates and 12 Assistant prompts** to the editor. Browse offline, refresh from GitHub when you choose and install only the packs you want.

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
