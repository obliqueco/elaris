# SPDX-License-Identifier: GPL-3.0-only
"""Stage and exercise the experimental Windows x64 release from a tagged checkout."""

import hashlib
import os
import shutil
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from tools.elaris_cli.common import CPP_BUILD_DIR, ROOT, VCPKG_INSTALLED
from tools.elaris_cli.release_engine import HELPERS
from tools.elaris_cli.version import application_version


def stage(destination: Path) -> None:
    binaries = destination / "bin"
    binaries.mkdir(parents=True)
    shutil.copy2(ROOT / "target/release/elaris.exe", binaries)
    for helper in sorted(HELPERS | {"ladybird-screen"}):
        shutil.copy2(CPP_BUILD_DIR / "bin" / f"{helper}.exe", binaries)
    for source in (CPP_BUILD_DIR / "bin", VCPKG_INSTALLED / "x64-windows/bin"):
        for dll in source.glob("*.dll"):
            if not (binaries / dll.name).exists():
                shutil.copy2(dll, binaries)
    resources = destination / "share/Lagom"
    shutil.copytree(CPP_BUILD_DIR / "share/Lagom", resources)
    for required in (resources / "themes/Default.ini", binaries / "elaris_ladybird.dll"):
        if not required.stat().st_size:
            raise ValueError(f"Empty runtime file: {required}")
    for name in ("LICENSE", "THIRD_PARTY_NOTICES.md"):
        shutil.copy2(ROOT / name, destination)


class Probe(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/ready":
            self.server.ready = True
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        if self.path == "/":
            self.wfile.write(b'<!doctype html><script>fetch("/ready")</script>')


def smoke(installer: Path) -> None:
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Probe) as server:
        root = Path(tmp)
        app = root / "Elaris Test"
        silent = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]
        subprocess.run([installer, *silent, f"/DIR={app}"], check=True, timeout=180)
        if not (app / "bin/elaris.exe").is_file():
            raise RuntimeError("Installer did not install Elaris")
        server.ready = False
        server.timeout = 1
        env = dict(os.environ, ELARIS_DATA_DIR=str(root / "profile"))
        # Don't let DLLs from the development environment mask missing package files.
        env["PATH"] = str(Path(os.environ["SystemRoot"]) / "System32")
        url = f"http://127.0.0.1:{server.server_port}/"
        browser = subprocess.Popen([app / "bin/elaris.exe", url], cwd=root, env=env)
        try:
            deadline = time.monotonic() + 120
            while not server.ready:
                if browser.poll() is not None:
                    raise RuntimeError(f"Browser exited with {browser.returncode:#x}")
                if time.monotonic() > deadline:
                    raise TimeoutError("No JavaScript callback from the installed browser")
                server.handle_request()
        finally:
            if browser.poll() is None:
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(browser.pid)], check=True)
            browser.wait(timeout=15)
        subprocess.run([app / "unins000.exe", *silent], check=True, timeout=120)
        if (app / "bin/elaris.exe").exists():
            raise RuntimeError("Uninstaller left the browser installed")


def main() -> None:
    base = ROOT / "dist" / f"Elaris-{application_version()}-windows-x64"
    base.parent.mkdir(exist_ok=True)
    compiler = Path(os.environ["ProgramFiles(x86)"]) / "Inno Setup 6/ISCC.exe"
    with tempfile.TemporaryDirectory() as tmp:
        stage(Path(tmp))
        subprocess.run([
            compiler, "/Qp", f"/DVersion={application_version()}", f"/DStage={tmp}",
            f"/DOutput={base.parent}", f"/DIconPath={ROOT / 'packaging/windows/eclipse.ico'}",
            Path(__file__).with_name("elaris.iss"),
        ], check=True)
    installer = Path(f"{base}.exe")
    digest = hashlib.sha256(installer.read_bytes()).hexdigest()
    Path(f"{installer}.sha256").write_text(f"{digest}  {installer.name}\n", encoding="ascii")
    revision = subprocess.check_output(["git", "rev-parse", "HEAD", "HEAD:vendor/ladybird"], text=True)
    app, engine = revision.splitlines()
    Path(f"{base}.BUILD-INFO.txt").write_text(
        f"Elaris: {app}\nLadybird: {engine}\nWindows x64, experimental, unsigned\n", encoding="ascii"
    )


if __name__ == "__main__":
    main()
