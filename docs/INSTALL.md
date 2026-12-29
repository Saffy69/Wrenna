# Install Wrenna 1.1

Get a published build from [Wrenna releases](https://github.com/Saffy69/Wrenna/releases). During validation, use the artifacts from the requested commit on [Desktop validation](https://github.com/Saffy69/Wrenna/actions/workflows/desktop.yml). Extract the GitHub Actions artifact wrapper first. Source archives contain code for building the project.

| Platform | Find your architecture | Choose |
| --- | --- | --- |
| Linux | Run `uname -m` | `linux-x86_64` for x86_64 or `linux-arm64` for aarch64 |
| macOS | Open **Apple menu → About This Mac** | `macos-arm64` for an Apple chip or `macos-x86_64` for Intel |
| Windows | Open **Settings → System → About → System type** | `windows-x86_64` for x64 or `windows-arm64` for ARM64 |

## Install with the desktop interface

Save your work and quit any running copy of Wrenna.

- **Windows** — Open the matching `.exe` installer and follow Setup. It installs into your account under `%LOCALAPPDATA%\Programs\Wrenna` and adds a Start menu shortcut. To uninstall, select **Settings → Apps → Installed apps → Wrenna → Uninstall**. Your projects, profile and files you added remain in place.
- **macOS** — Open the matching `.dmg`, drag **Wrenna.app** onto **Applications**, then eject the disk image. Launch Wrenna from Applications. To uninstall, quit and move Wrenna.app to the Trash. Your projects and profile remain in place.
- **Linux** — Use your file manager to extract the matching `.tar.gz`. Open `wrenna` from that folder. To uninstall a portable build on any platform, remove the extracted app folder after moving out any personal files.

The default Windows builds are unsigned and the default macOS builds use ad hoc signatures without notarization. Follow your device policy if the OS warns or blocks installation. No command line is needed for Setup or the DMG.

## Verify the download

Download the matching `.sha256` file alongside the installer or archive. The examples below use one CPU per platform. Replace the architecture in the filename if yours differs. Run the commands from the download folder before extracting anything.

### Linux

```sh
sha256sum -c wrenna-1.1.0-linux-x86_64.tar.gz.sha256
```

### macOS

```sh
shasum -a 256 -c wrenna-1.1.0-macos-arm64.dmg.sha256
```

### Windows PowerShell

```powershell
$file = 'wrenna-1.1.0-windows-x86_64.exe'
$expected = ((Get-Content -Raw "$file.sha256").Trim() -split '\s+')[0]
if ((Get-FileHash $file -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum mismatch' }
'OK'
```

Expect **OK**. If the check fails, stop and download both files again from the official release. The [release manifest](https://github.com/Saffy69/Wrenna/releases/download/v1.1.0/SHA256SUMS) also lists all six archive hashes and four installer hashes after publication. A matching hash checks the download against the published bytes. It does not certify the publisher.

## Portable archives

**Linux** — Extract the archive and run `./wrenna` from inside the extracted directory. Use a 64-bit glibc desktop, X11 or Wayland, and a working Vulkan driver. The x86-64 package builds on Ubuntu 22.04 and ARM64 on Ubuntu 24.04. See `BUILD.txt` for the glibc symbol version and direct library dependencies. If the loader reports an incompatible glibc, [build from source](https://github.com/Saffy69/Wrenna/blob/v1.1.0/CONTRIBUTING.md#build-the-editor) on your distribution.

**macOS** — Expand the ZIP and open `Wrenna.app`. You can move it to Applications. This release uses ad hoc signing and has no Apple Developer ID signature or notarization. Gatekeeper may block it. Follow [Apple’s guidance on downloaded apps](https://support.apple.com/en-us/102445) and your organization’s device policy. Building from source is another option.

**Windows** — Use **Extract All**, then open `wrenna.exe`. This release is unsigned. Windows may display an unknown publisher warning or prevent launch. Leave device protections enabled. If your policy requires signed software, consult your administrator.

The **README.md** and **docs** folder in the package work offline. The **SHA256SUMS** inside the extracted directory covers the unpacked files. **BUILD.txt** identifies the compiler, target, Cargo lockfile and, for CI packages, the source commit.

## Try the sample

Run one of these commands from the extracted directory. Sierra opens in a separate profile and keeps saved changes.

| Linux | macOS | Windows PowerShell |
| --- | --- | --- |
| `./wrenna --sierra` | `./Wrenna.app/Contents/MacOS/wrenna --sierra` | `.\wrenna.exe --sierra` |

For your own project, launch without `--sierra` and choose **Open folder**. To open a specific project or file directly, replace `--sierra` with its path. Quote paths that contain spaces.

Git actions need Git on PATH. Rust and Go formatting use `rustfmt` and `gofmt`. If your shell finds a tool and the desktop launcher cannot, try launching Wrenna from that shell. See [Workbench](WORKBENCH.md) for model setup, extension installation, commands and keymaps.

## Keep your data when upgrading

Save open buffers and quit Wrenna before replacing the app. Unpack a new version into a fresh directory. Wrenna uses the existing Forge profile for settings, projects and extensions. If you used a FORGE preview, you can keep your profile in place. The executable is now called `wrenna`. Update any launch shortcuts or scripts that called `forge`. Back up these locations along with your projects before upgrading.

| OS | Default configuration | Default local data |
| --- | --- | --- |
| Linux | `~/.config/forge` | `~/.local/share/forge` |
| macOS | `~/Library/Application Support/dev.forge.forge` | Same directory |
| Windows | `%APPDATA%\forge\forge\config` | `%LOCALAPPDATA%\forge\forge\data` |

Linux respects `XDG_CONFIG_HOME` and `XDG_DATA_HOME`. Sierra uses the `example` subdirectory. Maps are under `maps` in local data. Saved GitHub sign-ins and model connections use distinct system keychain entries when you opt in. Choose **Models → Forget saved connection** to delete the model entry. Choose **Forget saved sign-in** before removing the app if you want to delete that entry.

Protect backups and exported sessions. Local history and attachments can include private content. Read [Live Sessions](LIVE_SESSIONS.md) before sharing them.
