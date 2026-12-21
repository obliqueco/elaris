#!/usr/bin/env python3
"""Require a normal Elaris window on a fresh Xvfb display."""

import os
import signal
import subprocess
import sys
import time

with subprocess.Popen(sys.argv[1:], start_new_session=True) as browser:
    try:
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            if browser.poll() is not None:
                sys.exit(f"Browser exited before opening a window: {browser.returncode}")
            windows = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
            for line in windows.splitlines():
                if "org.elarisbrowser.Elaris" not in line:
                    continue
                info = subprocess.check_output(["xwininfo", "-id", line.split()[0]], text=True)
                if "Map State: IsViewable" in info:
                    time.sleep(2)
                    if browser.poll() is not None:
                        sys.exit(f"Browser exited during startup: {browser.returncode}")
                    print(line.strip())
                    sys.exit(0)
            time.sleep(0.25)
        sys.exit(f"No visible Elaris window:\n{windows}")
    finally:
        if browser.poll() is None:
            os.killpg(browser.pid, signal.SIGTERM)
        try:
            browser.wait(timeout=5)
        except subprocess.TimeoutExpired:
            browser.kill()
