#!/usr/bin/env python3
"""Build the Windows distribution artifacts for Motioner (T-PUB-0001).

Outputs, under ``out/package/`` by default:

- a portable ZIP with ``motioner.exe``, ``motioner-cli.exe``, the runtime
  assets, the examples and the licence files;
- an NSIS installer (``motioner-<version>-setup.exe``) when ``makensis`` is on
  PATH, with per-user install, Start menu entry and ``.motioner``/``.motion``
  associations.

The script never downloads tools and never signs by itself.  Code signing is a
documented hook: set ``MOTIONER_SIGNTOOL`` to ``signtool.exe`` (or any signer)
and ``MOTIONER_SIGN_ARGS`` to the arguments (for example
``sign /fd SHA256 /f cert.pfx /p <password>``); the staged executables are
signed before the ZIP and the installer are built.

Usage::

    python scripts/package.py                       # release build in target/release
    python scripts/package.py --release-dir target/release --out out/package
    python scripts/package.py --skip-installer      # portable ZIP only
    python scripts/package.py --require-installer   # fail when NSIS is missing
    python scripts/package.py --smoke-test          # install/run/uninstall
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SKIP_NAMES = {"cache", "backups", "traces", ".git"}
EXECUTABLES = ("motioner.exe", "motioner-cli.exe")
DOCUMENTS = ("README.md", "LICENSE", "NOTICE")


def version_from_cargo(path: Path) -> str:
    """Reads ``version = "x.y.z"`` from the ``[workspace.package]`` table."""
    section = None
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1]
            continue
        if section == "workspace.package" and line.startswith("version"):
            _, _, value = line.partition("=")
            return value.strip().strip('"')
    raise SystemExit(f"package.py: no [workspace.package] version in {path}")


def copy_tree(source: Path, destination: Path) -> None:
    """Copies ``source`` into ``destination``, skipping caches and VCS data."""
    shutil.copytree(
        source,
        destination,
        ignore=shutil.ignore_patterns(*SKIP_NAMES),
        dirs_exist_ok=True,
    )


def require(path: Path, what: str) -> None:
    if not path.exists():
        raise SystemExit(f"package.py: {what} not found: {path}")


def stage(release_dir: Path, root: Path, version: str) -> Path:
    """Builds the portable payload directory and returns it."""
    stage_dir = root / f"Motioner-{version}"
    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    stage_dir.mkdir(parents=True)
    for name in EXECUTABLES:
        source = release_dir / name
        require(source, "release executable")
        shutil.copy2(source, stage_dir / name)
    for name in DOCUMENTS:
        source = ROOT / name
        if source.exists():
            shutil.copy2(source, stage_dir / name)
    copy_tree(ROOT / "assets", stage_dir / "assets")
    copy_tree(ROOT / "examples", stage_dir / "examples")
    return stage_dir


def sign(stage_dir: Path) -> None:
    """Runs the documented signing hook over the staged executables."""
    tool = os.environ.get("MOTIONER_SIGNTOOL")
    if not tool:
        return
    extra = os.environ.get("MOTIONER_SIGN_ARGS", "").split()
    for name in EXECUTABLES:
        command = [tool, *extra, str(stage_dir / name)]
        print("sign:", " ".join(command))
        subprocess.run(command, check=True)


def build_zip(stage_dir: Path, output: Path) -> Path:
    """Zips ``stage_dir`` with its own name as the top-level folder."""
    output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(stage_dir.rglob("*")):
            if path.is_file():
                archive.write(path, path.relative_to(stage_dir.parent))
    return output


def find_makensis() -> str | None:
    return shutil.which("makensis")


def build_installer(stage_dir: Path, output: Path, version: str) -> Path | None:
    """Builds the NSIS installer, or returns ``None`` when NSIS is missing."""
    makensis = find_makensis()
    if makensis is None:
        print("[skip] makensis (NSIS) is not on PATH; only the portable ZIP is built")
        return None
    command = [
        makensis,
        f"/DVERSION={version}",
        f"/DSTAGE_DIR={stage_dir}",
        f"/DOUT_FILE={output}",
        str(ROOT / "installer" / "motioner.nsi"),
    ]
    print("nsis:", " ".join(command))
    subprocess.run(command, check=True)
    return output


def smoke_test(installer: Path) -> None:
    """Installs silently into a temporary directory, runs --version and uninstalls."""
    if not installer.exists():
        print("[skip] smoke test: no installer")
        return
    with tempfile.TemporaryDirectory(prefix="motioner-smoke-") as temporary:
        install_dir = Path(temporary) / "Motioner"
        subprocess.run(
            [str(installer), "/S", f"/D={install_dir}"],
            check=True,
            timeout=180,
        )
        exe = install_dir / "motioner.exe"
        require(exe, "installed executable")
        result = subprocess.run(
            [str(exe), "--version"],
            check=True,
            capture_output=True,
            text=True,
            timeout=60,
        )
        version = result.stdout.strip()
        if not version.startswith("motioner "):
            raise SystemExit(f"smoke test: unexpected --version output {version!r}")
        uninstaller = install_dir / "uninstall.exe"
        require(uninstaller, "uninstaller")
        subprocess.run([str(uninstaller), "/S"], check=True, timeout=180)
        print("smoke test: installed, ran", version, "and uninstalled")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--release-dir", type=Path, default=ROOT / "target" / "release")
    parser.add_argument("--out", type=Path, default=ROOT / "out" / "package")
    parser.add_argument("--version", default=None, help="override the Cargo version")
    parser.add_argument("--skip-installer", action="store_true")
    parser.add_argument("--require-installer", action="store_true")
    parser.add_argument("--smoke-test", action="store_true")
    args = parser.parse_args(argv)

    version = args.version or version_from_cargo(ROOT / "Cargo.toml")
    args.out.mkdir(parents=True, exist_ok=True)
    stage_dir = stage(args.release_dir, args.out, version)
    sign(stage_dir)

    archive = build_zip(
        stage_dir, args.out / f"motioner-{version}-windows-x64-portable.zip"
    )
    print("zip:", archive)

    installer = None
    if not args.skip_installer:
        installer = build_installer(
            stage_dir, args.out / f"motioner-{version}-setup.exe", version
        )
        if installer is None and args.require_installer:
            raise SystemExit("package.py: NSIS is required but makensis is not on PATH")
    if args.smoke_test:
        smoke_test(installer) if installer else print(
            "[skip] smoke test: installer was not built"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
