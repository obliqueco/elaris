# SPDX-License-Identifier: GPL-3.0-only
"""Linux process-tree memory and GPU descriptor snapshots for many-tabs.py."""

from __future__ import annotations

from pathlib import Path
from typing import TypedDict


class DrmClient(TypedDict):
    driver: str | None
    bytes: dict[str, int] | None
    pids: list[int]


class DmaBuf(TypedDict):
    size_bytes: int
    pids: list[int]


def memory_kib(process: Path) -> dict[str, int]:
    try:
        lines = (process / "smaps_rollup").read_text().splitlines()
    except OSError:
        return {}
    values = {}
    for line in lines:
        key, _, rest = line.partition(":")
        if key in ("Rss", "Pss"):
            parts = rest.split()
            if parts and parts[0].isdigit():
                values[key] = int(parts[0])
    return values


def drm_bytes(fields: dict[str, str]) -> dict[str, int]:
    """Keep regions and shared, allocated and resident sizes separate."""
    sizes = {}
    for key, value in fields.items():
        if key.startswith("drm-total-cycles-"):
            continue
        if not key.startswith(
            ("drm-total-", "drm-resident-", "drm-shared-", "drm-memory-")
        ):
            continue
        amount, *unit = value.split()
        scale = {"": 1, "B": 1, "KiB": 1024, "MiB": 1024**2}[" ".join(unit)]
        # amdgpu may print the same resident bytes under the deprecated alias.
        if key.startswith("drm-memory-"):
            canonical = key.replace("drm-memory-", "drm-resident-", 1)
            sizes.setdefault(canonical, int(amount) * scale)
        else:
            sizes[key] = int(amount) * scale
    return sizes


def snapshot(pids: list[int], proc: Path = Path("/proc")) -> dict:
    pss: dict[int, int] = {}
    buffers: dict[int, DmaBuf] = {}
    clients: dict[str, DrmClient] = {}
    unavailable = []
    dma_complete = True
    for pid in pids:
        process = proc / str(pid)
        value = memory_kib(process).get("Pss")
        if value is None:
            unavailable.append(f"{pid}: Pss")
        else:
            pss[pid] = value
        try:
            descriptors = list((process / "fd").iterdir())
        except OSError:
            unavailable.append(f"{pid}: fd")
            dma_complete = False
            continue
        for fd in descriptors:
            try:
                target = str(fd.readlink())
                if not target.startswith(("/dmabuf:", "/dev/dri/")):
                    continue
                info = (process / "fdinfo" / fd.name).read_text(errors="replace")
            except OSError:
                unavailable.append(f"{pid}: fd {fd.name}")
                dma_complete = False
                continue
            fields = {}
            for line in info.splitlines():
                key, _, field = line.partition(":")
                fields[key] = field.strip()
            dma = target.startswith("/dmabuf:")
            try:
                if dma:
                    inode, size = int(fields["ino"]), int(fields["size"])
                    if inode not in buffers:
                        buffers[inode] = {"size_bytes": size, "pids": []}
                    owners = buffers[inode]["pids"]
                else:
                    # Without a PCI address the DRM ABI requires globally unique IDs.
                    device = fields.get("drm-pdev", "global")
                    client = f"{device}/{int(fields['drm-client-id'])}"
                    if client not in clients:
                        sizes = drm_bytes(fields)
                        clients[client] = {
                            "driver": fields.get("drm-driver"),
                            "bytes": sizes or None,
                            "pids": [],
                        }
                        if not sizes:
                            unavailable.append(f"{client}: DRM memory")
                    owners = clients[client]["pids"]
            except (KeyError, ValueError):
                label = "DMA-BUF inode or size" if dma else "DRM client or memory"
                unavailable.append(f"{pid}: {label} on fd {fd.name}")
                if dma:
                    dma_complete = False
                continue
            if pid not in owners:
                owners.append(pid)

    if not buffers:
        unavailable.append("no DMA-BUF sizes observed")
    if not clients:
        unavailable.append("no DRM clients observed")
    return {
        "pss_kib": pss,
        "tree_pss_kib": sum(pss.values()) if len(pss) == len(pids) else None,
        "dmabuf_by_inode": buffers,
        "dmabuf_bytes": sum(b["size_bytes"] for b in buffers.values())
        if buffers and dma_complete
        else None,
        "drm_clients": clients,
        "unavailable": unavailable,
    }
