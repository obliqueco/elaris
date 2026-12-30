// SPDX-License-Identifier: GPL-3.0-only
#include <fstream>
#include <random>

#include "ladybird_sessions.h"

namespace fs = std::filesystem;

static bool exercise(fs::path const& root) {
    auto path = root / "Identity-one";
    Elaris::SessionDirectory first;
    Elaris::SessionDirectory second;
    if (!first.acquire(path) || second.acquire(path) || !first.valid())
        return false;
    auto marker = path / "ClearHttpCache.pending";
    if (!first.create_marker(marker) || first.create_marker(marker) || !first.remove_marker(marker))
        return false;
    auto external = root / "outside";
    if (!(std::ofstream(external) << "keep"))
        return false;
    fs::create_hard_link(external, path / "linked");
    if (first.clear_cache() || !fs::exists(external) || !fs::remove(path / "linked") || !fs::remove(external))
        return false;
    if (!(std::ofstream(path / "cache") << "cache"))
        return false;
    if (!first.clear_cache() || fs::exists(path / "cache"))
        return false;

    Elaris::PrivateDownloads generation;
    if (!generation.create(root) || !(std::ofstream(generation.path() / "part") << "partial"))
        return false;
    if (!Elaris::PrivateDownloads::recover(root) || !fs::exists(generation.path() / "part"))
        return false;
    fs::path abandoned;
    {
        Elaris::PrivateDownloads old;
        if (!old.create(root))
            return false;
        abandoned = old.path();
        if (!(std::ofstream(abandoned / "part") << "partial"))
            return false;
    }
    return Elaris::PrivateDownloads::recover(root) && !fs::exists(abandoned) &&
           fs::exists(generation.path() / "part") && generation.remove(root);
}

int main() {
    auto root = fs::temp_directory_path() / ("elaris-sessions-" + std::to_string(std::random_device{}()));
    if (!fs::create_directory(root) || !exercise(root))
        return 1;
    return fs::remove(root / "Identity-one") && fs::remove(root) ? 0 : 1;
}
