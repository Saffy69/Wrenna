# FORGE

FORGE is a desktop code editor built in Rust with GPUI. Open a project, make a change, run a command and review the diff in the same window.

Live Sessions keeps the conversation with the project. You can write offline, invite a teammate to a live session, or take the history to another computer in a `.forge-session` file. Local history and exported files are stored in plain text. Share them only with people who should see the whole session.

## Release status

The first desktop build is in testing for Linux, macOS and Windows. There is no stable download yet.

## License

[Apache 2.0](LICENSE)

## Try the editor

Install Rust through [rustup](https://rustup.rs/). The repository pins its compiler and Cargo dependencies. You’ll also need the native build tools for your platform. See the [desktop workflow](.github/workflows/desktop.yml) for the Linux packages and macOS toolchain.

```sh
cargo run --locked -p forge-desktop -- --sierra
```

Sierra is a small trail guide with Rust code, a map and a test suite. The first launch copies it to your local app data. Edit that copy freely. Later launches keep your changes.

For your own project, omit `--sierra` and choose **Open Project**. Press **F1** to see the shortcuts.

[Workbench guide](docs/WORKBENCH.md) · [Live Sessions](docs/LIVE_SESSIONS.md) · [Build results](https://github.com/Saffy69/forge/actions/workflows/desktop.yml)
