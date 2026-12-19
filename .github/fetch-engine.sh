#!/usr/bin/env bash
set -euo pipefail

# Hosted runners can lose the connection partway through either large clone.
retry() {
    local delay
    for delay in 5 15 30; do
        "$@" && return 0
        echo "::warning::Git transfer failed, retrying in ${delay}s"
        sleep "$delay"
    done
    "$@"
}

case "${1:-}" in
    ladybird)
        retry git submodule update --init --recursive --depth=1 -- vendor/ladybird
        # Reuse compiler archives across unrelated commits. ccache and vcpkg
        # validate individual entries, while release binaries use a separate key.
        if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
            pin=$(git rev-parse HEAD:vendor/ladybird)
            bridge=$(git rev-parse HEAD:bridge)
            echo "trees=$pin-$bridge" >> "$GITHUB_OUTPUT"
        fi
        ;;
    vcpkg)
        # Match tools/elaris_cli/common.py for a submodule checkout. Leave
        # baseline selection and bootstrap to Ladybird's build_vcpkg.py.
        root=.git/modules/Build/vcpkg-release
        if [[ ! -d "$root" ]]; then
            retry git clone https://github.com/microsoft/vcpkg.git "$root"
        fi
        ;;
    *) exit 2 ;;
esac
