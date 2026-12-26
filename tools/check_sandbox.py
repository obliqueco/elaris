"""Check live sandbox indicators for the helpers of an installed Elaris process."""

from __future__ import annotations

import argparse
import ctypes
import os
import stat
import subprocess
import sys
from pathlib import Path

from tools.elaris_cli.release_engine import HELPERS, SERVICE_BY_HELPER

REQUIRED = {"WebContent", "RequestServer", "Compositor", "ImageDecoder"}


def children(pid: int) -> set[int]:
    # Elaris embeds Hub. It launches the helpers directly; their Linux file
    # brokers can have the same executable as the helper that forked them.
    rows = subprocess.check_output(["/bin/ps", "-ax", "-o", "pid=,ppid="], stderr=subprocess.DEVNULL)
    return {int(child) for child, parent in map(bytes.split, rows.splitlines()) if int(parent) == pid}


def executable(pid: int) -> Path:
    if sys.platform == "linux":
        return Path(os.readlink(f"/proc/{pid}/exe"))
    path = ctypes.create_string_buffer(4096)  # PROC_PIDPATHINFO_MAXSIZE
    pidpath = ctypes.CDLL("/usr/lib/libproc.dylib").proc_pidpath
    pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    if pidpath(pid, path, len(path)) <= 0:
        raise OSError
    return Path(os.fsdecode(path.value))


def socket_inodes(pid: int) -> set[bytes]:
    sockets = set()
    with os.scandir(f"/proc/{pid}/fd") as descriptors:
        for fd in descriptors:
            if int(fd.name) <= 2:
                continue
            try:
                info = fd.stat()
            except FileNotFoundError:
                continue  # Hub may close unrelated descriptors during the scan.
            if stat.S_ISSOCK(info.st_mode):
                sockets.add(str(info.st_ino).encode())
    return sockets


def is_zygote(pid: int, parent: int) -> bool:
    # LibCore/Zygote.cpp: the launcher retains one SOCK_SEQPACKET control
    # socket. Each renderer closes it and gets SOCK_STREAM IPC instead.
    sockets = socket_inodes(pid)
    if len(sockets) != 1:
        return False
    inode = sockets.pop()
    # Query all Unix socket types so a stream is distinguishable from missing
    # diagnostics. ss can exit successfully without reporting a peer inode.
    pair = subprocess.check_output(
        ["ss", "-HnQ", "-A", "unix", "state", "established", "sport", "=", inode.decode()],
        stderr=subprocess.DEVNULL,
    ).split()
    if len(pair) != 5 or pair[2] != inode:
        raise OSError
    kind, local, _, remote, peer = pair
    if kind in (b"u_str", b"u_dgr"):
        return False
    if kind != b"u_seq" or not peer.isdigit() or peer == b"0":
        raise OSError
    return local == remote == b"*" and peer in socket_inodes(parent)


def indicators(pid: int) -> dict[str, int]:
    try:
        if sys.platform == "darwin":
            # A null operation asks only whether the process is sandboxed.
            check = ctypes.CDLL("/usr/lib/system/libsystem_sandbox.dylib").sandbox_check
            check.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int]
            result = check(pid, None, 0)
            return {"Seatbelt": result} if result in (0, 1) else {}

        status = Path(f"/proc/{pid}/status").read_bytes()
        fields = {}
        for line in status.splitlines():
            key, _, value = line.partition(b":")
            if key in (b"Threads", b"NoNewPrivs", b"Seccomp", b"Seccomp_filters") and value.strip().isdigit():
                fields[key.decode()] = int(value)
        return fields
    except (OSError, AttributeError):
        return {}


def assess(fields: dict[str, int], parent: dict[str, int]) -> str:
    if sys.platform == "darwin":
        if fields.get("Seatbelt") == 0:
            return "FAIL"
        if fields.get("Seatbelt") == 1 and parent.get("Seatbelt") == 0:
            return "OBSERVED"
    else:
        if fields.get("NoNewPrivs") == 0 or fields.get("Seccomp") in (0, 1):
            return "FAIL"
        # A container or service manager may already have filtered Elaris.
        baseline = parent.get("Seccomp_filters")
        if (
            fields.get("NoNewPrivs") == 1
            and fields.get("Seccomp") == 2
            and baseline is not None
            and fields.get("Seccomp_filters", 0) > baseline
        ):
            return "OBSERVED"
    return "UNKNOWN"


def evidence(fields: dict[str, int]) -> str:
    return " ".join(f"{key}={value}" for key, value in fields.items()) or "unavailable"


def report(pid: int) -> int:
    if sys.platform not in ("linux", "darwin") or not 0 < pid < 2**31:
        print("UNKNOWN: expected a running Elaris PID on Linux or macOS")
        return 2
    try:
        app = executable(pid)
        mac = sys.platform == "darwin"
        if not app.match("Contents/MacOS/elaris" if mac else "bin/elaris"):
            print("UNKNOWN: PID does not match the packaged Elaris layout")
            return 2
        directory = app.parent if mac else app.parent.parent / "libexec"
        helpers = children(pid)
    except (OSError, AttributeError, subprocess.CalledProcessError, ValueError):
        print("UNKNOWN: cannot identify Elaris and its children")
        return 2

    packaged = SERVICE_BY_HELPER.keys() if mac else HELPERS
    exceptions = {"Hub", "SystemProbe"}
    if mac:
        # The pinned CameraServer/SandboxMacOS.cpp has no policy for that backend.
        exceptions.update({"CameraServer", "ProcessReaper"})
    parent = indicators(pid)
    print(f"EXCEPTION Elaris (UI/Hub) baseline: {evidence(parent)}")
    print("Unverified:", "Seatbelt profile rules" if mac else "seccomp rules and Landlock/file broker")
    seen = set()
    results = set()
    for child in sorted(helpers):
        role = None
        try:
            path = executable(child)
            role = SERVICE_BY_HELPER.get(path.name)
            if path.parent != directory or role is None or path.name not in packaged:
                print(f"UNKNOWN {role or 'child'}: unexpected executable for this package")
                results.add("UNKNOWN")
                continue
            if role in exceptions:
                print(f"EXCEPTION {role}: {evidence(indicators(child))}")
                continue
            fields = indicators(child)
            launcher = role == "WebContent" and fields.get("Threads") == 1 and is_zygote(child, pid)
            if executable(child) != path:
                raise OSError
            if launcher:
                if "Zygote" in seen:
                    print("UNKNOWN: multiple renderer launchers")
                    results.add("UNKNOWN")
                else:
                    print(f"EXCEPTION Zygote: {evidence(fields)}")
                    seen.add("Zygote")
                continue
            seen.add(role)
            result = assess(fields, parent)
            print(f"{result} {role}: {evidence(fields)}")
            results.add(result)
        except (OSError, AttributeError, subprocess.CalledProcessError):
            print(f"UNKNOWN {role or 'child'}: exited or identity unavailable")
            results.add("UNKNOWN")

    for role in sorted({SERVICE_BY_HELPER[name] for name in packaged} - exceptions - seen):
        print(f"NOT SEEN {role}", "(required)" if role in REQUIRED else "(on demand)")
    if "FAIL" in results:
        print("FAIL: expected sandbox indicator absent")
        return 1
    if "UNKNOWN" in results or REQUIRED - seen:
        print("PARTIAL" if "OBSERVED" in results else "UNKNOWN")
        return 2
    print("OBSERVED: required sandbox indicators present")
    return 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int, help="installed Elaris UI process ID")
    sys.exit(report(parser.parse_args().pid))
