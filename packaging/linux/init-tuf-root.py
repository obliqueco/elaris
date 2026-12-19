#!/usr/bin/env python3
"""Run offline to initialise one isolated TUF trust root and its role keys."""

import argparse
from datetime import datetime, timedelta, timezone
import os
from pathlib import Path

from securesystemslib.signer import CryptoSigner
from tuf.api.metadata import Metadata, Root


def initialise(directory):
    directory.mkdir(mode=0o700)
    root = Root(expires=datetime.now(timezone.utc) + timedelta(days=365), consistent_snapshot=True)
    keys = {}
    for role in ("root", "targets", "snapshot", "timestamp"):
        signer = CryptoSigner.generate_ed25519()
        keys[role] = signer
        root.add_key(signer.public_key, role)
    metadata = Metadata(root)
    metadata.sign(keys["root"])
    metadata.verify_delegate("root", metadata)
    for role, signer in keys.items():
        with os.fdopen(os.open(directory / f"{role}.pem", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as file:
            file.write(signer.private_bytes)
    metadata.to_file(str(directory / "root.json"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new private directory for one repository's keys")
    initialise(parser.parse_args().directory)
