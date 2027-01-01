# Contributing to Wrenna

You can contribute a small example, improve a keyboard workflow, fix a bug or publish a pack through this repository.

| What you want to do | Where to start |
| --- | --- |
| Suggest a snippet, template or prompt | [Extension request](https://github.com/Saffy69/Wrenna/issues/new?template=extension.yml) |
| Publish a new pack or an update | [Author guide and JSON example](extensions/README.md) |
| Report a desktop bug | [Bug report](https://github.com/Saffy69/Wrenna/issues/new?template=bug.yml) |
| Improve a guide | [Workbench](docs/WORKBENCH.md) · [Live Sessions](docs/LIVE_SESSIONS.md) · [Installation](docs/INSTALL.md) |

Keep examples public and small. A Sierra reproduction is especially useful. Remove private paths, names, prompts, access tokens, invite links and session data from screenshots and logs.

## Build the editor

Install [rustup](https://rustup.rs/), Git and your OS build tools. The repository pins the Rust version, rustfmt and Clippy in [rust-toolchain.toml](rust-toolchain.toml). Python 3.11 or newer runs the catalog and package checks.

- **Linux** — Install the packages below on Ubuntu. Other distributions may use different names. The x86-64 build uses `lld`.
- **macOS** — Install Xcode, its command line tools and the Metal toolchain. Check with `xcrun -sdk macosx metal -v`. Current Xcode versions can download it with `xcodebuild -downloadComponent MetalToolchain`.
- **Windows** — Use the MSVC Rust toolchain for your CPU, Visual Studio C++ build tools, the Windows SDK including the resource compiler, and CMake. Run Cargo in a developer shell if it cannot find your linker.

<details>
<summary>Ubuntu dependencies used by desktop validation</summary>

```sh
sudo apt-get update
sudo apt-get install -y \
  binutils build-essential clang cmake libclang-dev lld pkg-config libssl-dev \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libfontconfig1-dev libfreetype6-dev libx11-xcb-dev libxi-dev libx11-dev \
  libvulkan1 mesa-vulkan-drivers xvfb xauth fonts-dejavu-core
```

</details>

Clone your fork or the project and run the sample.

```sh
git clone https://github.com/Saffy69/Wrenna.git
cd Wrenna
cargo run --locked -p forge-desktop -- --sierra
```

Sierra stores a copy in a separate [example profile](docs/INSTALL.md#keep-your-data-when-upgrading). Rebuilding preserves that copy. Run `cargo run --locked -p forge-desktop -- .` to open the checkout instead. For an optimized local executable, run `cargo build --locked --release -p forge-desktop` and look for `wrenna` or `wrenna.exe` under `target/release`.

## Find the right code

| Area | Source |
| --- | --- |
| Process startup, CLI and window lifetime | [apps/desktop](apps/desktop) |
| Project state, commands and GitHub profile | [app-core](crates/app-core) |
| Editor, views, shortcuts and project tools | [ui](crates/ui/src/shell) |
| Models and proposed edits | [assistant](crates/assistant) |
| Language server client | [lsp](crates/lsp) |
| Local history and live transport | [sessions](crates/sessions) · [live](crates/live) |
| Preferences, databases and keychain integration | [storage](crates/storage) |
| Pack validation and downloads | [extensions crate](crates/extensions) · [catalog](extensions) |

## Check a change

Run focused tests as you work. For example, `cargo test --locked -p forge-ui --lib shell::navigation` checks file and symbol navigation. Use these checks before opening a desktop pull request.

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
python3 -B scripts/extension_index.py
python3 -B -m unittest discover -s scripts -p 'test_package*.py'
```

Use `py -3` in place of `python3` on Windows if needed. Some tests open temporary loopback listeners. The default suite skips live GitHub downloads and the large attachment test. Desktop validation runs the capacity test separately.

For a desktop change, try it with the keyboard and pointer in Sierra or a disposable folder. Check the full window and a compact layout, both themes and a restart. The [native build workflow](.github/workflows/desktop.yml) also launches the extracted app in a fresh profile on each target.

### Exercise the agent locally

With a desktop display available, run the debug app against the local test server. On Windows, append `.exe` to the binary path.

```sh
cargo build --locked -p forge-desktop
python3 -B scripts/smoke_agent.py target/debug/wrenna
```

The test uses a disposable project and profile under `target` and listens on loopback. It checks the plan, open tabs, cursor position, a withheld result, an approved two-file edit, outline, path-filtered search and a declined request. It needs no account or API key.

### Check a local Linux package

The packager checks the executable for private home paths. Rust and the C or C++ compilers used by native dependencies can each embed source filenames. For an x86-64 Linux checkout under your home directory, build with both mappings. Keep the project's `lld` flag because `RUSTFLAGS` overrides the Cargo target settings.

```sh
(
  export CFLAGS_x86_64_unknown_linux_gnu="-ffile-prefix-map=$HOME=/build/home"
  export CXXFLAGS_x86_64_unknown_linux_gnu="$CFLAGS_x86_64_unknown_linux_gnu"
  export RUSTFLAGS="-C link-arg=-fuse-ld=lld --remap-path-prefix=$HOME=/build/home"
  cargo build --locked --release -p forge-desktop &&
    python3 -B scripts/package.py --smoke --output-dir target/packages
)
```

The smoke test needs a desktop display and Vulkan. It launches the extracted app in a temporary profile. For a repeat build, use a fresh output directory to preserve earlier archives and checksums.

## Open a pull request

Create a branch from current `main`, keep unrelated changes out and explain what a user can do after your change. Include a small regression test where possible, your OS and CPU, what you ran and any gaps. For UI changes, a before-and-after screenshot helps reviewers try the same path.

For an extension, include the versioned JSON and regenerated index. Keep published versions intact. Once a change is merged into `main`, users can refresh the catalog from **Extensions**. Installing or updating still requires their confirmation.

## Desktop identity

Wrenna is the editor and Forge is the underlying system. The Cargo package
`forge-desktop` builds the `wrenna` executable. Keep the Forge profile paths,
keychain service, environment variables, extension IDs and session formats
stable so users can open existing work.

The sidebar uses `assets/icons/wrenna.svg` as a monochrome mask. To update the
light and dark app icons from the vector source, run these commands with librsvg.

```sh
rsvg-convert assets/brand/wrenna.svg -o assets/appearance/wrenna.png
rsvg-convert --stylesheet assets/brand/dark.css assets/brand/wrenna.svg -o assets/appearance/wrenna-dark.png
```
