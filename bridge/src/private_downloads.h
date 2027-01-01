// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include <charconv>
#include <cstdint>
#include <cstdio>
#include <map>
#include <random>
#include <set>
#include <string>
#include <string_view>
#include <vector>

#include "session_directory.h"

namespace Elaris {

// The partial files of one private browsing generation. Each generation owns a directory below a
// private root and holds an exclusive lock on it. The kernel drops the lock when the process dies,
// so a directory nobody locks is abandoned. Recovery never looks at names or ages.
class PrivateDownloads {
  public:
    PrivateDownloads() = default;
    PrivateDownloads(PrivateDownloads const&) = delete;
    PrivateDownloads& operator=(PrivateDownloads const&) = delete;
    ~PrivateDownloads() {
        if (m_fd >= 0)
            ::close(m_fd);
    }

    // Creates and locks a new generation directory.
    bool create(std::filesystem::path const& root) {
        Root locked;
        if (m_fd >= 0 || !locked.open(root))
            return false;
        for (int attempt = 0; attempt < 8 && m_fd < 0; ++attempt) {
            auto name = random_name();
            if (::mkdirat(locked.fd, name.c_str(), 0700))
                continue;
            m_fd = ::openat(locked.fd, name.c_str(), SessionDirectory::directory_flags);
            if (m_fd >= 0 && (::flock(m_fd, LOCK_EX | LOCK_NB) || !SessionDirectory::owned_private(m_fd))) {
                ::close(m_fd);
                m_fd = -1;
            }
            if (m_fd >= 0) {
                m_name = name;
                m_path = root / name;
            }
        }
        return m_fd >= 0;
    }

    std::filesystem::path const& path() const {
        return m_path;
    }

    // A failed staged unlink leaves its journal for recovery. Never wait for an external drive on reset.
    // Anything but plain files owned by this user leaves the directory in place and fails.
    bool remove(std::filesystem::path const& root) {
        if (m_fd < 0)
            return true;
        Root locked;
        if (!locked.open(root))
            return false;
        struct stat marker{};
        bool pending = !::fstatat(m_fd, "cleanup.pending", &marker, AT_SYMLINK_NOFOLLOW);
        if ((!pending && errno != ENOENT) || !empty(m_fd, pending))
            return false;
        if (!pending && ::unlinkat(locked.fd, m_name.c_str(), AT_REMOVEDIR))
            return false;
        ::close(m_fd);
        m_fd = -1;
        return true;
    }

    // Removes every directory below `root` that no live process holds. Returns false if a
    // directory that nobody holds could not be removed.
    static bool recover(std::filesystem::path const& root) {
        Root locked;
        if (!locked.open(root))
            return false;
        int dup_fd = ::openat(locked.fd, ".", SessionDirectory::directory_flags);
        DIR* dir = dup_fd >= 0 ? ::fdopendir(dup_fd) : nullptr;
        if (!dir) {
            if (dup_fd >= 0)
                ::close(dup_fd);
            return false;
        }
        std::vector<std::string> names;
        while (auto* entry = ::readdir(dir)) {
            if (!strncmp(entry->d_name, "Private-", 8))
                names.emplace_back(entry->d_name);
        }
        ::closedir(dir);
        bool ok = true;
        for (auto const& name : names) {
            int fd = ::openat(locked.fd, name.c_str(), SessionDirectory::directory_flags);
            // A held lock means a live owner. Something that is not our directory is not ours to touch.
            if (fd < 0 || !SessionDirectory::owned_private(fd) || ::flock(fd, LOCK_EX | LOCK_NB)) {
                if (fd >= 0)
                    ::close(fd);
                continue;
            }
            // An offline drive delays the journal, never cleanup of local private files.
            bool recovered = reclaim_staged(fd, name);
            if (!empty(fd, !recovered) || !recovered || ::unlinkat(locked.fd, name.c_str(), AT_REMOVEDIR))
                ok = false;
            ::close(fd);
        }
        return ok;
    }

  private:
    // Creation and recovery serialise on the root, so recovery never sees a directory before its
    // creator has locked it.
    struct Root {
        int fd{-1};
        ~Root() {
            if (fd >= 0)
                ::close(fd);
        }
        bool open(std::filesystem::path const& path) {
            fd = SessionDirectory::open_private_directory(path, true);
            return fd >= 0 && !::flock(fd, LOCK_EX);
        }
    };

    static bool parse_number(std::string_view text, uint64_t& value) {
        auto* end = text.data() + text.size();
        auto result = std::from_chars(text.data(), end, value);
        return result.ec == std::errc{} && result.ptr == end;
    }

    // move_private stages .Private-<token>.<id>.<v4 uuid>.download, never the user's filename.
    static bool staged_copy(std::string_view name, std::string_view prefix) {
        constexpr std::string_view suffix = ".download";
        if (!name.starts_with(prefix) || !name.ends_with(suffix))
            return false;
        name.remove_prefix(prefix.size());
        auto dot = name.find('.');
        uint64_t id{};
        if (dot == name.npos || name.size() != dot + 1 + 36 + suffix.size() || (dot > 1 && name.front() == '0') ||
            !parse_number(name.substr(0, dot), id))
            return false;
        auto uuid = name.substr(dot + 1, 36);
        for (size_t i = 0; i < uuid.size(); ++i) {
            if (i == 8 || i == 13 || i == 18 || i == 23) {
                if (uuid[i] != '-')
                    return false;
            } else if (std::string_view("0123456789abcdef").find(uuid[i]) == uuid.npos)
                return false;
        }
        return uuid[14] == '4' && std::string_view("89ab").find(uuid[19]) != uuid.npos;
    }

    struct Destination {
        std::string_view record;
        std::string_view path;
        std::string_view name;
        uint64_t device{}, inode{};
        bool recorded{};
    };

    // Records are device:inode<TAB>staged basename<TAB>absolute path. Older records omit
    // the basename or both fields. Tabs in the path are part of the path.
    static Destination parse_destination(std::string_view record) {
        Destination destination{};
        destination.record = record;
        auto slash = record.find('/');
        if (slash == record.npos || record.find('\0') != record.npos || (slash && record[slash - 1] != '\t'))
            return destination;
        if (slash) {
            auto header = record.substr(0, slash - 1);
            auto tab = header.find('\t');
            auto identity = header.substr(0, tab);
            auto colon = identity.find(':');
            if (colon == identity.npos || !parse_number(identity.substr(0, colon), destination.device) ||
                !parse_number(identity.substr(colon + 1), destination.inode))
                return destination;
            if (tab != header.npos) {
                destination.name = header.substr(tab + 1);
                if (destination.name.empty())
                    return destination;
            }
            destination.recorded = true;
        }
        destination.path = record.substr(slash);
        return destination;
    }

    static bool reclaim_directory(Destination const& destination, std::string const& prefix, bool ambiguous) {
        int flags = O_RDONLY | O_DIRECTORY | O_CLOEXEC;
#ifdef __linux__
        // Removing a known name needs search and write permission, not a directory listing.
        if (!destination.name.empty())
            flags = O_PATH | O_DIRECTORY | O_CLOEXEC;
#endif
        int fd = ::open(std::string(destination.path).c_str(), flags);
        struct stat info{};
        if (fd < 0 || ::fstat(fd, &info)) {
            if (fd >= 0)
                ::close(fd);
            return false;
        }
        bool same_inode = destination.recorded && destination.inode == info.st_ino;
        bool same = same_inode && destination.device == static_cast<uint64_t>(info.st_dev);
        auto remove = [&](std::string const& name, bool allow_missing) {
            struct stat st{};
            if (::fstatat(fd, name.c_str(), &st, AT_SYMLINK_NOFOLLOW))
                return allow_missing && errno == ENOENT;
            return S_ISREG(st.st_mode) && st.st_dev == info.st_dev && st.st_nlink == 1 && st.st_uid == ::geteuid() &&
                   !::unlinkat(fd, name.c_str(), 0);
        };
        if (!destination.name.empty()) {
            // Remounts can change device numbers and synthetic inodes. Only the exact random
            // basename is evidence of this copy if the directory identity changed.
            bool ok = staged_copy(destination.name, prefix) && remove(std::string(destination.name), same);
            ::close(fd);
            return ok;
        }

        // Older records lack a basename. A changed device needs both the original inode
        // and a staged file carrying this generation's random token.
        DIR* dir = !destination.recorded || same || (same_inode && !ambiguous) ? ::fdopendir(fd) : nullptr;
        if (!dir) {
            ::close(fd);
            return false;
        }
        std::vector<std::string> names;
        errno = 0;
        while (auto* entry = ::readdir(dir)) {
            if (staged_copy(entry->d_name, prefix))
                names.emplace_back(entry->d_name);
        }
        // Neither a path alone nor an inode identifies an empty mountpoint.
        bool ok = !errno && (same || !names.empty());
        for (auto const& name : names) {
            if (!remove(name, false))
                ok = false;
        }
        return !::closedir(dir) && ok;
    }

    // The locked generation's next sweep removes an interrupted replacement like any other partial.
    static void save_pending(int generation, std::string const& pending) {
        auto temporary = random_name();
        int fd = ::openat(generation, temporary.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd < 0)
            return;
        bool ready =
            ::write(fd, pending.data(), pending.size()) == static_cast<ssize_t>(pending.size()) && !::fsync(fd);
        if (::close(fd) || !ready || ::renameat(generation, temporary.c_str(), generation, "destinations"))
            ::unlinkat(generation, temporary.c_str(), 0);
        else
            ::fsync(generation);
    }

    static bool reclaim_staged(int generation, std::string const& token) {
        int journal = ::openat(generation, "destinations", O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
        if (journal < 0) {
            struct stat marker{};
            return errno == ENOENT && ::fstatat(generation, "cleanup.pending", &marker, AT_SYMLINK_NOFOLLOW) &&
                   errno == ENOENT;
        }
        std::string text(64 * 1024, '\0');
        struct stat file{};
        auto length = ::read(journal, text.data(), text.size());
        struct stat self{};
        bool complete = !::fstat(generation, &self) && !::fstat(journal, &file) && file.st_size == length &&
                        S_ISREG(file.st_mode) && file.st_nlink == 1 && file.st_uid == self.st_uid &&
                        file.st_dev == self.st_dev;
        ::close(journal);
        if (!complete || length < 0 || static_cast<size_t>(length) == text.size())
            return false;
        text.resize(static_cast<size_t>(length));
        auto prefix = "." + token + ".";
        std::vector<Destination> destinations;
        std::map<std::pair<std::string_view, uint64_t>, std::set<uint64_t>> devices;
        size_t start = 0;
        while (start < text.size()) {
            auto end = text.find('\n', start);
            if (end == std::string::npos)
                break;
            auto destination = parse_destination(std::string_view(text).substr(start, end - start));
            if (destination.recorded)
                devices[{destination.path, destination.inode}].insert(destination.device);
            destinations.push_back(destination);
            start = end + 1;
        }
        // A generation token cannot distinguish two devices sharing a mountpoint and inode.
        std::string pending;
        for (auto const& destination : destinations) {
            bool ambiguous = destination.recorded && devices.at({destination.path, destination.inode}).size() > 1;
            if (destination.path.empty() || !reclaim_directory(destination, prefix, ambiguous))
                pending.append(destination.record).push_back('\n');
        }
        pending.append(text, start);
        // Two volumes at the same mountpoint may never be available together.
        if (pending.size() != text.size())
            save_pending(generation, pending);
        return pending.empty();
    }

    static bool empty(int directory, bool keep_journal = false) {
        int fd = ::openat(directory, ".", SessionDirectory::directory_flags);
        DIR* dir = fd >= 0 ? ::fdopendir(fd) : nullptr;
        if (!dir) {
            if (fd >= 0)
                ::close(fd);
            return false;
        }
        struct stat self{};
        bool ok = !::fstat(directory, &self);
        bool journal = false;
        std::vector<std::string> names;
        errno = 0;
        while (auto* entry = ::readdir(dir)) {
            if (strcmp(entry->d_name, ".") && strcmp(entry->d_name, ".."))
                names.emplace_back(entry->d_name);
        }
        ok = ok && !errno;
        ::closedir(dir);
        for (auto const& name : names) {
            struct stat st{};
            if (!ok || ::fstatat(directory, name.c_str(), &st, AT_SYMLINK_NOFOLLOW) || !S_ISREG(st.st_mode) ||
                st.st_nlink != 1 || st.st_uid != self.st_uid || st.st_dev != self.st_dev)
                return false;
            if (name == "destinations") {
                journal = true;
                continue;
            }
            if (keep_journal && name == "cleanup.pending")
                continue;
            if (::unlinkat(directory, name.c_str(), 0))
                return false;
        }
        // Remove cleanup.pending first. A crash may leave a journal alone, never a marker alone.
        if (keep_journal)
            return ok && journal;
        return ok && (!journal || !::unlinkat(directory, "destinations", 0));
    }

    static std::string random_name() {
        static constexpr char digits[] = "0123456789abcdef";
        std::random_device device;
        std::string name = "Private-";
        for (int i = 0; i < 32; ++i)
            name += digits[device() % 16];
        return name;
    }

    int m_fd{-1};
    std::string m_name;
    std::filesystem::path m_path;
};

} // namespace Elaris
