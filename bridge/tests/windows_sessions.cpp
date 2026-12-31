// SPDX-License-Identifier: GPL-3.0-only
#include <fstream>
#include <initializer_list>
#include <iterator>
#include <random>
#include <string>
#include <windows.h>

#include "ladybird_sessions.h"

namespace fs = std::filesystem;

static bool record(fs::path const& generation, fs::path const& directory) {
    auto encoded = directory.u8string();
    std::ofstream journal(generation / "destinations", std::ios::binary | std::ios::app);
    journal.write(reinterpret_cast<char const*>(encoded.data()), static_cast<std::streamsize>(encoded.size()));
    return static_cast<bool>(journal << '\n');
}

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
    auto downloads = root / L"Downloads-\u00e9";
    if (!fs::create_directory(downloads))
        return false;
    constexpr auto suffix = L".0.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download";
    fs::path abandoned;
    {
        Elaris::PrivateDownloads old;
        if (!old.create(root))
            return false;
        abandoned = old.path();
        if (!record(abandoned, downloads) || !(std::ofstream(abandoned / "part") << "partial"))
            return false;
    }
    // A live lock is skipped, but an unlocked generation that fails inspection must report failure.
    auto invalid = abandoned / "unexpected";
    if (!fs::create_directory(invalid) || Elaris::PrivateDownloads::recover(root) ||
        !fs::exists(abandoned / "destinations") || !fs::remove(invalid))
        return false;
    auto prefix = L"." + abandoned.filename().native();
    auto staged = downloads / (prefix + suffix);
    auto sibling = downloads / (prefix + L".18446744073709551615.16eeedab-e9ec-4850-ab99-55ce7ba6b8f7.download");
    auto decoys = {downloads / (prefix + L".keep.download"),
                   downloads / (prefix + L".042.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download"),
                   downloads / (prefix + L".18446744073709551616.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download"),
                   downloads / (prefix + L".42.16eeedab-e9ec-5850-9b99-55ce7ba6b8f7.download"),
                   downloads / (prefix + L".42.16eeedab-e9ec-4850-cb99-55ce7ba6b8f7.download")};
    for (auto const& decoy : decoys)
        if (!(std::ofstream(decoy) << "keep"))
            return false;
    auto other = downloads / (L"." + generation.path().filename().native() + suffix);
    if (!(std::ofstream(other) << "live") || !(std::ofstream(sibling) << "private"))
        return false;
    fs::create_hard_link(other, staged);
    if (Elaris::PrivateDownloads::recover(root) || !fs::exists(abandoned / "destinations") || !fs::exists(other) ||
        fs::exists(sibling) || !fs::remove(staged) || !(std::ofstream(staged) << "private"))
        return false;
    if (!Elaris::PrivateDownloads::recover(root) || fs::exists(abandoned) || fs::exists(staged))
        return false;
    for (auto const& decoy : decoys)
        if (!fs::remove(decoy))
            return false;
    return fs::remove(other) && fs::remove(downloads) && fs::exists(generation.path() / "part") &&
           generation.remove(root);
}

static bool unavailable_destination(fs::path const& root) {
    // Replacing the directory with a file makes it inaccessible even when running as administrator.
    auto offline = root / "offline";
    Elaris::PrivateDownloads live;
    if (!(std::ofstream(offline) << "keep") || !live.create(root) || !record(live.path(), offline) ||
        !(std::ofstream(live.path() / "partial") << "private"))
        return false;
    auto directory = live.path();
    Elaris::PrivateDownloads next;
    return live.remove(root) && !fs::exists(directory) && next.create(root) && next.remove(root) && fs::remove(offline);
}

static bool pending_cleanup(fs::path const& root) {
    auto downloads = root / "Downloads";
    Elaris::PrivateDownloads live;
    if (!fs::create_directory(downloads) || !live.create(root))
        return false;
    auto directory = live.path();
    auto journal = directory / "destinations";
    auto partial = directory / "partial";
    auto staged =
        downloads / (L"." + directory.filename().native() + L".42.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download");
    if (!record(directory, downloads) || !std::ofstream(directory / "cleanup.pending") ||
        !(std::ofstream(partial) << "private") || !(std::ofstream(staged) << "private"))
        return false;

    auto linked = directory / "linked";
    fs::create_hard_link(staged, linked);
    if (live.remove(root) || !fs::exists(journal) || !fs::exists(partial) || !fs::remove(linked))
        return false;
    auto lock = CreateFileW(staged.c_str(), GENERIC_READ, 0, nullptr, OPEN_EXISTING, 0, nullptr);
    if (lock == INVALID_HANDLE_VALUE)
        return false;
    Elaris::PrivateDownloads next;
    bool retired = live.remove(root) && !fs::exists(partial) && next.create(root) && next.remove(root) &&
                   !Elaris::PrivateDownloads::recover(root) && fs::exists(journal);
    CloseHandle(lock);
    return retired && Elaris::PrivateDownloads::recover(root) && !fs::exists(directory) && !fs::exists(staged) &&
           fs::remove(downloads);
}

static bool independent_recovery(fs::path const& root) {
    auto blocked = root / "blocked";
    auto downloads = root / "Downloads";
    if (!(std::ofstream(blocked) << "keep") || !fs::create_directory(downloads))
        return false;
    for (int i = 0; i < 2; ++i) {
        Elaris::PrivateDownloads old;
        if (!old.create(root) || !(std::ofstream(old.path() / "part") << "partial"))
            return false;
    }
    fs::path first, second;
    for (auto const& entry : fs::directory_iterator(root)) {
        if (entry.path().filename().native().starts_with(L"Private-"))
            (first.empty() ? first : second) = entry.path();
    }
    auto staged = downloads / (L"." + first.filename().native() + L".42.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download");
    if (first.empty() || second.empty() || !record(first, blocked) || !record(first, downloads) ||
        !(std::ofstream(staged) << "private"))
        return false;
    if (Elaris::PrivateDownloads::recover(root) || fs::exists(staged) || fs::exists(second) ||
        !fs::exists(first / "destinations") || !fs::remove(blocked))
        return false;
    return Elaris::PrivateDownloads::recover(root) && !fs::exists(first) && fs::remove(downloads);
}

static bool reassigned_drive(fs::path const& root) {
    auto volume = CreateFileW(root.root_path().c_str(), FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE,
                              nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr);
    if (volume == INVALID_HANDLE_VALUE)
        return false;
    BY_HANDLE_FILE_INFORMATION info{};
    bool identified = GetFileInformationByHandle(volume, &info);
    CloseHandle(volume);
    if (!identified)
        return false;
    auto downloads = root / "replacement";
    fs::path abandoned;
    {
        Elaris::PrivateDownloads old;
        if (!old.create(root))
            return false;
        abandoned = old.path();
    }
    auto journal = abandoned / "destinations";
    auto append = [&](DWORD serial) {
        if (!(std::ofstream(journal, std::ios::binary | std::ios::app) << serial << '\t'))
            return false;
        return record(abandoned, downloads);
    };
    auto staged =
        downloads / (L"." + abandoned.filename().native() + L".42.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download");
    // A replacement volume must not consume the record, even when the destination is missing.
    auto partial = abandoned / "partial";
    if (!(std::ofstream(partial) << "private") || !append(info.dwVolumeSerialNumber ^ 1))
        return false;
    if (Elaris::PrivateDownloads::recover(root) || fs::exists(partial) || !fs::exists(journal) ||
        !fs::create_directory(downloads) || !(std::ofstream(staged) << "private"))
        return false;
    if (Elaris::PrivateDownloads::recover(root) || !fs::exists(journal) || !fs::exists(staged))
        return false;

    // Both volumes used the same path in this generation. Only the second is present.
    auto records = [&] {
        std::ifstream input(journal, std::ios::binary);
        return std::string(std::istreambuf_iterator<char>(input), {});
    };
    auto first = records();
    if (!append(info.dwVolumeSerialNumber))
        return false;
    auto both = records();
    // Deny journal replacement without preventing recovery from reading it.
    auto lock = CreateFileW(journal.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    if (lock == INVALID_HANDLE_VALUE)
        return false;
    bool preserved = !Elaris::PrivateDownloads::recover(root) && !fs::exists(staged) && records() == both;
    CloseHandle(lock);
    if (!preserved || !(std::ofstream(abandoned / "pending.tmp") << "interrupted"))
        return false;
    if (Elaris::PrivateDownloads::recover(root) || records() != first || !(std::ofstream(staged) << "private"))
        return false;
    if (Elaris::PrivateDownloads::recover(root) || !fs::exists(staged))
        return false;
    // Simulate the first volume returning by changing only its same-width serial in the retained row.
    if (!(std::fstream(journal, std::ios::binary | std::ios::in | std::ios::out) << info.dwVolumeSerialNumber))
        return false;
    return Elaris::PrivateDownloads::recover(root) && !fs::exists(staged) && !fs::exists(abandoned) &&
           fs::remove(downloads);
}

static bool offline_drive(fs::path const& root) {
    auto drives = GetLogicalDrives();
    if (!drives)
        return false;
    for (wchar_t letter = L'Z'; letter >= L'A'; --letter) {
        if (drives & (1u << (letter - L'A')))
            continue;
        auto offline = fs::path(std::wstring(1, letter) + L":\\") / root.filename();
        fs::path abandoned;
        {
            Elaris::PrivateDownloads old;
            if (!old.create(root) || !record(old.path(), offline))
                return false;
            abandoned = old.path();
        }
        auto journal = abandoned / "destinations";
        if (Elaris::PrivateDownloads::recover(root) || !fs::remove(journal))
            return false;
        // Stand in for the drive returning with a destination the user has removed.
        return record(abandoned, root / "gone") && Elaris::PrivateDownloads::recover(root) && !fs::exists(abandoned);
    }
    return true; // All drive letters are in use.
}

int main() {
    auto root = fs::temp_directory_path() / ("elaris-sessions-" + std::to_string(std::random_device{}()));
    if (!fs::create_directory(root) || !exercise(root))
        return 1;
    if (!unavailable_destination(root))
        return 2;
    if (!independent_recovery(root))
        return 3;
    if (!offline_drive(root))
        return 4;
    if (!pending_cleanup(root))
        return 5;
    if (!reassigned_drive(root))
        return 6;
    return fs::remove(root / "Identity-one") && fs::remove(root) ? 0 : 1;
}
