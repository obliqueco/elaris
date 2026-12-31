// SPDX-License-Identifier: GPL-3.0-only
#include "ladybird_sessions.h"

#include <cstring>
#include <random>
#include <string>
#include <string_view>
#include <vector>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

namespace Elaris {
namespace fs = std::filesystem;

struct CloseHandleOnExit {
    void operator()(HANDLE handle) const {
        CloseHandle(handle);
    }
};
using Handle = std::unique_ptr<void, CloseHandleOnExit>;

static Handle open_entry(fs::path const& path, DWORD access, bool directory, bool* missing = nullptr) {
    // Pin the name while inspecting or removing it. Never follow a reparse point.
    Handle handle(CreateFileW(path.c_str(), access | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                              OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS, nullptr));
    if (handle.get() == INVALID_HANDLE_VALUE) {
        auto error = GetLastError();
        if (missing)
            *missing = error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND;
        handle.release();
        return {};
    }
    BY_HANDLE_FILE_INFORMATION info{};
    if (!GetFileInformationByHandle(handle.get(), &info) || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) ||
        !!(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != directory || (!directory && info.nNumberOfLinks != 1))
        return {};
    return handle;
}

static bool mark_for_deletion(HANDLE entry) {
    FILE_DISPOSITION_INFO disposition{TRUE};
    return SetFileInformationByHandle(entry, FileDispositionInfo, &disposition, sizeof(disposition));
}

static bool inspect(fs::path const& root, bool clear, bool allow_directories, bool keep_journal = false) {
    std::error_code error;
    fs::directory_iterator it(root, error);
    for (; !error && it != fs::directory_iterator{}; it.increment(error)) {
        auto const& path = it->path();
        if (path.filename() == L".elaris-lock")
            continue;
        if (keep_journal && (path.filename() == L"destinations" || path.filename() == L"cleanup.pending"))
            continue;
        bool directory = it->is_directory(error);
        if (error || (directory && !allow_directories))
            return false;
        auto handle = open_entry(path, clear ? DELETE : 0, directory);
        if (!handle || (directory && !inspect(path, clear, true)) || (clear && !mark_for_deletion(handle.get())))
            return false;
    }
    return !error;
}

struct SessionDirectory::Lock {
    fs::path root;
    std::vector<Handle> ancestors;
    Handle file;
};

SessionDirectory::SessionDirectory() = default;
SessionDirectory::~SessionDirectory() = default;

static bool generation(fs::path const& path) {
    auto name = path.filename().native();
    return name.starts_with(L"Private-") && name.size() == 40 &&
           name.find_first_not_of(L"0123456789abcdef", 8) == std::wstring::npos;
}

bool SessionDirectory::acquire(fs::path const& path) {
    return path.filename().native().starts_with(L"Identity-") && lock_directory(path, true);
}

static bool pin_directory(fs::path const& path, bool create, std::vector<Handle>& ancestors, bool* missing = nullptr) {
    if (!path.is_absolute() || path.lexically_normal() != path)
        return false;
    auto current = path.root_path();
    for (auto const& component : path.relative_path()) {
        current /= component;
        if (create && (current == path || current == path.parent_path()) &&
            !CreateDirectoryW(current.c_str(), nullptr) && GetLastError() != ERROR_ALREADY_EXISTS)
            return false;
        auto handle = open_entry(current, 0, true, missing);
        if (!handle)
            return false;
        ancestors.push_back(std::move(handle));
    }
    return true;
}

bool SessionDirectory::lock_directory(fs::path const& path, bool create, bool* busy) {
    auto lock = std::make_unique<Lock>();
    if (m_lock || !pin_directory(path, create, lock->ancestors))
        return false;
    auto lock_path = path / L".elaris-lock";
    auto file = CreateFileW(lock_path.c_str(), GENERIC_READ | DELETE, 0, nullptr, OPEN_ALWAYS,
                            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_DELETE_ON_CLOSE, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        if (busy)
            *busy = GetLastError() == ERROR_SHARING_VIOLATION;
        return false;
    }
    lock->file.reset(file);
    lock->root = path;
    m_lock = std::move(lock);
    return valid();
}

bool SessionDirectory::valid() const {
    return m_lock && inspect(m_lock->root, false, !generation(m_lock->root));
}

bool SessionDirectory::clear_cache() const {
    return valid() && inspect(m_lock->root, true, !generation(m_lock->root));
}

bool SessionDirectory::create_marker(fs::path const& marker) const {
    return marker.parent_path() == path() && CreateDirectoryW(marker.c_str(), nullptr);
}

bool SessionDirectory::remove_marker(fs::path const& marker) const {
    return marker.parent_path() == path() && RemoveDirectoryW(marker.c_str());
}

fs::path const& SessionDirectory::path() const {
    return m_lock->root;
}

bool PrivateDownloads::create(fs::path const& root) {
    std::error_code error;
    fs::create_directories(root, error);
    if (error || !open_entry(root, 0, true))
        return false;
    std::random_device random;
    std::wstring name = L"Private-";
    for (int i = 0; i < 32; ++i)
        name += L"0123456789abcdef"[random() & 15];
    auto path = root / name;
    return CreateDirectoryW(path.c_str(), nullptr) && m_directory.lock_directory(path, false);
}

// move_private stages .Private-<token>.<id>.<uuid>.download next to the destination.
static bool staged_copy(std::wstring_view name, std::wstring_view prefix) {
    constexpr std::wstring_view suffix = L".download";
    if (!name.starts_with(prefix) || !name.ends_with(suffix))
        return false;
    name.remove_prefix(prefix.size());
    auto dot = name.find_first_not_of(L"0123456789");
    if (!dot || dot == name.npos || name[dot] != L'.' || name.size() != dot + 1 + 36 + suffix.size())
        return false;
    constexpr std::wstring_view max_id = L"18446744073709551615";
    auto id = name.substr(0, dot);
    if ((id.size() > 1 && id.front() == L'0') || id.size() > max_id.size() ||
        (id.size() == max_id.size() && id > max_id))
        return false;
    auto uuid = name.substr(dot + 1, 36);
    if (uuid[14] != L'4' || std::wstring_view(L"89ab").find(uuid[19]) == uuid.npos)
        return false;
    for (size_t i = 0; i < uuid.size(); ++i) {
        if (i == 8 || i == 13 || i == 18 || i == 23) {
            if (uuid[i] != L'-')
                return false;
        } else if (!((uuid[i] >= L'0' && uuid[i] <= L'9') || (uuid[i] >= L'a' && uuid[i] <= L'f')))
            return false;
    }
    return true;
}

static bool reclaim_directory(std::string_view encoded, std::wstring_view prefix) {
    // Older journals contain just a drive path. New records bind it to the original volume.
    std::string_view serial;
    if (auto tab = encoded.find('\t'); tab != encoded.npos) {
        if (!tab)
            return false;
        serial = encoded.substr(0, tab);
        encoded.remove_prefix(tab + 1);
    }
    if (encoded.empty() || encoded.find('\0') != encoded.npos)
        return false;
    auto length = static_cast<int>(encoded.size());
    std::wstring directory(length, L'\0');
    auto count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, encoded.data(), length, directory.data(), length);
    if (!count)
        return false;
    directory.resize(count);
    // Match the writer's physical drive paths before touching a journalled destination.
    if (directory.size() < 3 || directory[1] != L':' || directory[2] != L'\\' ||
        directory.find_first_of(L":/", 2) != directory.npos ||
        !((directory[0] >= L'A' && directory[0] <= L'Z') || (directory[0] >= L'a' && directory[0] <= L'z')))
        return false;
    auto root = fs::path(directory).root_path();
    auto kind = GetDriveTypeW(root.c_str());
    if (kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE && kind != DRIVE_RAMDISK)
        return false;
    auto same_volume = [&](HANDLE handle) {
        BY_HANDLE_FILE_INFORMATION info{};
        return GetFileInformationByHandle(handle, &info) &&
               (serial.empty() || serial == std::to_string(info.dwVolumeSerialNumber));
    };
    auto volume = open_entry(root, 0, true);
    if (!volume || !same_volume(volume.get()))
        return false;
    bool missing = false;
    std::vector<Handle> ancestors;
    if (!pin_directory(directory, false, ancestors, &missing)) {
        // ERROR_PATH_NOT_FOUND can also mean the drive went offline.
        return missing && same_volume(volume.get());
    }
    if (!ancestors.empty() && !same_volume(ancestors.back().get()))
        return false;

    bool ok = true;
    std::error_code error;
    fs::directory_iterator it(directory, error);
    for (; !error && it != fs::directory_iterator{}; it.increment(error)) {
        if (!staged_copy(it->path().filename().native(), prefix))
            continue;
        auto file = open_entry(it->path(), DELETE, false);
        if (!file || !mark_for_deletion(file.get()))
            ok = false;
    }
    return ok && !error;
}

// Only the original journal is authoritative until the flushed replacement is renamed over it.
static void save_pending(fs::path const& path, Handle& journal, std::string_view pending) {
    auto temporary = path.parent_path() / L"pending.tmp";
    // A previous recovery may have stopped mid-write.
    bool missing = false;
    if (auto stale = open_entry(temporary, DELETE, false, &missing)) {
        if (!mark_for_deletion(stale.get()))
            return;
    } else if (!missing)
        return;

    auto file = CreateFileW(temporary.c_str(), GENERIC_WRITE | DELETE, 0, nullptr, CREATE_NEW,
                            FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
    if (file == INVALID_HANDLE_VALUE)
        return;
    Handle replacement(file);
    DWORD written{};
    if (!WriteFile(file, pending.data(), static_cast<DWORD>(pending.size()), &written, nullptr) ||
        written != pending.size() || !FlushFileBuffers(file)) {
        mark_for_deletion(file);
        return;
    }

    // Rename by handle so the replacement stays pinned until publication.
    auto bytes = path.native().size() * sizeof(wchar_t);
    std::vector<char> buffer(sizeof(FILE_RENAME_INFO) + bytes);
    auto* rename = reinterpret_cast<FILE_RENAME_INFO*>(buffer.data());
    rename->ReplaceIfExists = TRUE;
    rename->FileNameLength = static_cast<DWORD>(bytes);
    std::memcpy(rename->FileName, path.c_str(), bytes);
    journal.reset();
    if (!SetFileInformationByHandle(file, FileRenameInfo, rename, static_cast<DWORD>(buffer.size())))
        mark_for_deletion(file);
}

static bool reclaim_staged(fs::path const& generation_path) {
    bool missing = false;
    auto path = generation_path / L"destinations";
    auto journal = open_entry(path, GENERIC_READ, false, &missing);
    if (!journal)
        return missing;
    std::string text(64 * 1024, '\0');
    DWORD size{};
    LARGE_INTEGER length{};
    if (!ReadFile(journal.get(), text.data(), static_cast<DWORD>(text.size()), &size, nullptr) || size == text.size() ||
        !GetFileSizeEx(journal.get(), &length) || length.QuadPart != size)
        return false;
    text.resize(size);
    // An empty removable drive must not prompt for media during recovery.
    struct RestoreErrorMode {
        DWORD mode;
        ~RestoreErrorMode() {
            SetThreadErrorMode(mode, nullptr);
        }
    } restore{GetThreadErrorMode()};
    if (!SetThreadErrorMode(restore.mode | SEM_FAILCRITICALERRORS, nullptr))
        return false;
    auto prefix = L"." + generation_path.filename().native() + L".";
    std::string pending;
    std::string_view remaining(text);
    while (!remaining.empty()) {
        auto end = remaining.find('\n');
        if (end == remaining.npos)
            return false;
        if (!reclaim_directory(remaining.substr(0, end), prefix))
            pending.append(remaining.substr(0, end + 1));
        remaining.remove_prefix(end + 1);
    }
    // Two removable volumes can share a drive letter but never be available together.
    if (!pending.empty() && pending.size() != text.size())
        save_pending(path, journal, pending);
    return pending.empty();
}

bool PrivateDownloads::remove(fs::path const& root) {
    if (!m_directory.m_lock || path().parent_path() != root || !generation(path()))
        return false;
    bool missing = false;
    auto pending = open_entry(path() / L"cleanup.pending", 0, false, &missing);
    if (!pending)
        return missing && remove_directory();

    // A failed staged unlink needs startup recovery. Clear local partials without probing old drives.
    auto journal = open_entry(path() / L"destinations", GENERIC_READ, false);
    if (!journal || !m_directory.valid() || !inspect(path(), true, false, true))
        return false;
    m_directory.m_lock.reset();
    return true;
}

bool PrivateDownloads::remove_directory() {
    if (!m_directory.clear_cache())
        return false;
    auto directory = path();
    m_directory.m_lock->file.reset();
    m_directory.m_lock->ancestors.pop_back();
    if (RemoveDirectoryW(directory.c_str()))
        return true;
    m_directory.m_lock.reset();
    return false;
}

bool PrivateDownloads::recover(fs::path const& root) {
    std::error_code error;
    if (!fs::exists(root, error))
        return !error;
    auto parent = open_entry(root, 0, true);
    if (!parent)
        return false;
    bool ok = true;
    fs::directory_iterator it(root, error);
    for (; !error && it != fs::directory_iterator{}; it.increment(error)) {
        if (!generation(it->path()))
            continue;
        PrivateDownloads leftover;
        bool busy = false;
        if (!leftover.m_directory.lock_directory(it->path(), false, &busy)) {
            if (!busy)
                ok = false;
            continue;
        }
        // An offline drive delays the journal, never cleanup of local private files.
        if (!reclaim_staged(leftover.path())) {
            inspect(leftover.path(), true, false, true);
            ok = false;
        } else if (!leftover.remove_directory()) {
            ok = false;
        }
    }
    return ok && !error;
}

} // namespace Elaris
