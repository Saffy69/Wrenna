"""Build GUI installers from the exact staging tree verified by package_archive."""

import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import subprocess
import sys
import time

from package_archive import checksums, sha256


def suffix(platform):
    return {"windows": ".exe", "macos": ".dmg", "linux": ""}[platform.split("-")[0]]


def verify_installer(path, platform):
    """Check the container type again at release promotion, including the NSIS signature."""
    with path.open("rb") as stream:
        if platform.startswith("windows-"):
            header = stream.read(4 * 1024 * 1024)
            valid = header[:2] == b"MZ" and b"\xef\xbe\xad\xdeNullsoftInst" in header
        elif platform.startswith("macos-"):
            valid = path.stat().st_size >= 512
            if valid:
                stream.seek(-512, os.SEEK_END)
                valid = stream.read(4) == b"koly"
        else:
            valid = False
    if path.suffix != suffix(platform) or not valid:
        raise ValueError(f"Incorrect installer format for {platform}")


def verify_files(root, copy, files):
    for name in files:
        path = copy / name
        if path.is_symlink() or not path.is_file() or sha256(path) != sha256(root / name):
            raise ValueError(f"Installer payload mismatch for {name}")


def mac_image(root, output, files, *, applications=None):
    # hdiutil receives a directory with the complete signed app and notices.
    # The destination shortcut is included only in the disk image.
    shortcut = root / "Applications"
    mount = root.parent / "mounted"
    shortcut.symlink_to("/Applications", target_is_directory=True)
    try:
        subprocess.run(["hdiutil", "create", "-quiet", "-fs", "HFS+", "-format", "UDZO",
                        "-volname", "Wrenna", "-srcfolder", root, output], check=True)
    finally:
        shortcut.unlink()
    identity = os.getenv("WRENNA_MAC_SIGN_IDENTITY")
    if identity:
        subprocess.run(["codesign", "--sign", identity, "--timestamp", output], check=True)
        if profile := os.getenv("WRENNA_NOTARY_PROFILE"):
            subprocess.run(["xcrun", "notarytool", "submit", output, "--keychain-profile",
                            profile, "--wait"], check=True)
            subprocess.run(["xcrun", "stapler", "staple", output], check=True)
            subprocess.run(["xcrun", "stapler", "validate", output], check=True)
    subprocess.run(["hdiutil", "verify", "-quiet", output], check=True)
    subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount,
                    "-quiet", output], check=True)
    try:
        if os.readlink(mount / "Applications") != "/Applications":
            raise ValueError("Missing Applications shortcut")
        verify_files(root, mount, files)
        subprocess.run(["codesign", "--verify", "--strict", mount / "Wrenna.app"], check=True)
        if applications is not None:
            # Copy only the app as a Finder install would. The caller supplies
            # a fresh directory in the disposable extraction tree.
            applications.mkdir()
            subprocess.run(["ditto", mount / "Wrenna.app", applications / "Wrenna.app"], check=True)
    finally:
        subprocess.run(["hdiutil", "detach", "-quiet", mount], check=True)
    if applications is not None:
        verify_files(root, applications, {name for name in files if name.startswith("Wrenna.app/")})
        subprocess.run(["codesign", "--verify", "--strict", applications / "Wrenna.app"], check=True)


def nsis_manifest(root, files):
    """Use literal paths from the allowlist, with no folder-wide recursive deletion."""
    install, uninstall, dirs = [], [], set()
    for name in sorted(files):
        if not re.fullmatch(r"[a-zA-Z0-9._/-]+", name) or any(
            part in {"", ".", ".."} for part in name.split("/")
        ):
            raise ValueError("Unexpected NSIS file path")
        item = PureWindowsPath(name)
        subdir = "" if item.parent == PureWindowsPath(".") else "\\" + str(item.parent)
        install.append(f'SetOutPath "$INSTDIR{subdir}"')
        install.append(f'File "{root.name}\\{item}"')
        uninstall.append(f'Delete "$INSTDIR\\{item}"')
        dirs.update(item.parents)
    for folder in sorted(dirs, key=lambda p: (-len(p.parts), str(p))):
        if folder != PureWindowsPath("."):
            uninstall.append(f'RMDir "$INSTDIR\\{folder}"')
    return install, uninstall


def sign_windows(path):
    if thumbprint := os.getenv("WRENNA_WINDOWS_SIGN_SHA1"):
        if not re.fullmatch("[a-fA-F0-9]{40}", thumbprint):
            raise ValueError("Invalid Windows signing certificate thumbprint")
        subprocess.run(["signtool", "sign", "/sha1", thumbprint, "/fd", "SHA256", "/tr",
                        "http://timestamp.digicert.com", "/td", "SHA256", path], check=True)
        subprocess.run(["signtool", "verify", "/pa", path], check=True)


def windows_setup(root, output, files, version, cpu, icon):
    work = root.parent
    if not icon or not icon.is_file():
        raise ValueError("Provide the .ico generated by the desktop build")
    panel = icon.with_name("wrenna-setup.bmp")
    if not panel.is_file():
        raise ValueError("Rebuild the desktop to generate wrenna-setup.bmp beside the .ico")
    shutil.copyfile(icon, work / "wrenna.ico")
    shutil.copyfile(panel, work / panel.name)
    shutil.copyfile(Path(__file__).with_name("windows.nsi"), work / "windows.nsi")
    install, uninstall = nsis_manifest(root, files)
    size = sum((root / name).stat().st_size for name in files)
    for name, lines in (
        ("version", [f'!define VERSION "{version}"', f'!define ARCH "{cpu}"',
                     f'!define SIZE_KIB {(size + 1023) // 1024}']),
        ("payload", install), ("uninstall", uninstall),
    ):
        (work / f"{name}.nsh").write_text("\n".join(lines) + "\n", encoding="utf-8")
    tool = shutil.which("makensis") or Path(os.getenv("ProgramFiles(x86)", "")) / "NSIS/makensis.exe"
    subprocess.run([tool, "windows.nsi"], cwd=work, check=True)
    (work / "Wrenna.exe").rename(output)
    sign_windows(output)
    # Extract without running setup or changing the developer's registry.
    extracted = work / "nsis-check"
    sevenzip = shutil.which("7z") or shutil.which("7zz") or Path(os.getenv("ProgramFiles", "")) / "7-Zip/7z.exe"
    subprocess.run([sevenzip, "x", "-y", "-bd", f"-o{extracted}", output], check=True,
                   stdout=subprocess.DEVNULL)
    verify_files(root, extracted, files)
    if not (extracted / "Uninstall.exe").is_file():
        raise ValueError("Missing uninstaller")


def make_installer(root, platform, version, files, icon=None, *, applications=None):
    if not suffix(platform):
        raise ValueError("There is no separate installer on Linux")
    output = root.with_name(root.name + suffix(platform))
    payload = files | {"SHA256SUMS"}
    if platform.startswith("macos-"):
        mac_image(root, output, payload, applications=applications)
    else:
        windows_setup(root, output, payload, version, platform.split("-")[1], icon)
    verify_installer(output, platform)
    sidecar = output.with_name(output.name + ".sha256")
    sidecar.write_bytes(checksums(output.parent, [output.name]))
    return output, sidecar


def silent_command(executable, target, *, uninstall=False):
    """NSIS consumes the rest of the command line after /D= or _?= verbatim.

    Passing a list to CreateProcess via subprocess would quote the entire
    option when the target contains spaces. Only quote the executable.
    """
    prefix = subprocess.list2cmdline([str(executable), "/S"])
    return f"{prefix} {'_?=' if uninstall else '/D='}{target}"


def _wait_for_uninstaller(path, *, remove=False):
    """NSIS _?= runs in place. Windows can briefly retain the image after exit."""
    retries = 13  # At most 9.55 seconds of waiting.
    for attempt in range(retries + 1):
        try:
            if remove:
                path.unlink(missing_ok=True)
            else:
                # Check that repair can replace it without altering the installation.
                with path.open("r+b"):
                    pass
            return
        except PermissionError:
            if attempt == retries:
                raise
            time.sleep(min(0.05 * 2**attempt, 1))


def test_windows_install(installer, root, files):
    """Only called on the disposable, native Windows CI runner."""
    if sys.platform != "win32" or os.getenv("GITHUB_ACTIONS") != "true":
        raise ValueError("Install tests require an isolated Windows CI runner")
    import ctypes
    import winreg
    key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Wrenna"

    def registered():
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as handle:
                return Path(winreg.QueryValueEx(handle, "InstallLocation")[0])
        except FileNotFoundError:
            return None

    if registered() is not None:
        raise ValueError("Runner already has Wrenna installed")
    programs = ctypes.create_unicode_buffer(260)
    # Resolve the current user's Programs folder, including redirected Start menus.
    if ctypes.windll.shell32.SHGetFolderPathW(None, 2, None, 0, programs):
        raise ValueError("Could not resolve the Start menu")
    shortcut = Path(programs.value) / "Wrenna.lnk"
    if shortcut.exists():
        raise ValueError("Runner already has a Wrenna shortcut")
    target = root.parent / "Installed Wrenna"
    subprocess.run(silent_command(installer, target), check=True, timeout=180)
    uninstaller = target / "Uninstall.exe"
    try:
        if registered() != target or not shortcut.is_file():
            raise ValueError("Installer did not register the app and Start menu shortcut")
        verify_files(root, target, files | {"SHA256SUMS"})
        # Hold the executable open without write sharing, as when the app is running.
        # Neither repair nor removal should leave a partial installation.
        create_file = ctypes.windll.kernel32.CreateFileW
        create_file.restype = ctypes.c_void_p
        handle = create_file(str(target / "wrenna.exe"), 0x80000000, 1, None, 3, 0, None)
        if handle == ctypes.c_void_p(-1).value:
            raise ctypes.WinError()
        try:
            for command in (silent_command(installer, target),
                            silent_command(uninstaller, target, uninstall=True)):
                if subprocess.run(command, timeout=180).returncode != 2:
                    raise ValueError("Setup did not stop for the locked executable")
                if registered() != target or not shortcut.is_file():
                    raise ValueError("Setup removed the locked app's registration or shortcut")
                verify_files(root, target, files | {"SHA256SUMS"})
        finally:
            ctypes.windll.kernel32.CloseHandle(ctypes.c_void_p(handle))
        _wait_for_uninstaller(uninstaller)
        (target / "keep.txt").write_text("local data", encoding="utf-8")
        # A second install should restore a missing packaged file and keep local data.
        (target / "docs/INSTALL.md").unlink()
        subprocess.run(silent_command(installer, target), check=True, timeout=180)
        verify_files(root, target, files | {"SHA256SUMS"})
        if (target / "keep.txt").read_text(encoding="utf-8") != "local data":
            raise ValueError("Reinstall removed a user file")
        subprocess.run([sys.executable, Path(__file__).with_name("smoke.py"),
                        target / "wrenna.exe"], check=True)
    finally:
        subprocess.run(silent_command(uninstaller, target, uninstall=True), check=True, timeout=120)
        _wait_for_uninstaller(uninstaller, remove=True)
    if registered() is not None or shortcut.exists() or any(
        (target / name).exists() for name in files | {"SHA256SUMS"}
    ):
        raise ValueError("Uninstall left installed files, a shortcut or a registration")
    if (target / "keep.txt").read_text(encoding="utf-8") != "local data":
        raise ValueError("Uninstall removed a user file")
