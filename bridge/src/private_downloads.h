// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include <random>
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

    // Removes the files of this generation and then the directory, whose lock is released last.
    // Anything but plain files owned by this user leaves the directory in place and fails.
    bool remove(std::filesystem::path const& root) {
        if (m_fd < 0)
            return true;
        Root locked;
        if (!locked.open(root) || !empty(m_fd) || ::unlinkat(locked.fd, m_name.c_str(), AT_REMOVEDIR))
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
            // The journal goes with the directory, so it must be honoured first.
            ok = reclaim_staged(fd, name) && empty(fd) && !::unlinkat(locked.fd, name.c_str(), AT_REMOVEDIR) && ok;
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

    // A copy staged beside a user's destination is named after its generation, and the generation lists
    // where copies may be. Only a regular, unlinked file of ours that carries that exact name is removed.
    // A user file that merely looks similar is left alone, and so is a directory the user has since removed.
    static bool reclaim_staged(int generation, std::string const& token) {
        int journal = ::openat(generation, "destinations", O_RDONLY | O_NOFOLLOW | O_CLOEXEC);
        if (journal < 0)
            return errno == ENOENT;
        std::string text(64 * 1024, '\0');
        auto length = ::read(journal, text.data(), text.size());
        ::close(journal);
        if (length < 0 || static_cast<size_t>(length) == text.size())
            return false;
        text.resize(static_cast<size_t>(length));
        auto prefix = "." + token + ".";
        bool ok = true;
        size_t start = 0;
        while (start < text.size()) {
            auto end = text.find('\n', start);
            if (end == std::string::npos)
                return false;
            auto directory = text.substr(start, end - start);
            start = end + 1;
            if (directory.empty() || directory[0] != '/')
                continue;
            int fd = ::open(directory.c_str(), O_RDONLY | O_DIRECTORY | O_CLOEXEC);
            if (fd < 0) {
                ok = ok && errno == ENOENT;
                continue;
            }
            DIR* dir = ::fdopendir(fd);
            if (!dir) {
                ::close(fd);
                ok = false;
                continue;
            }
            std::vector<std::string> names;
            while (auto* entry = ::readdir(dir)) {
                std::string_view name = entry->d_name;
                if (name.starts_with(prefix) && name.ends_with(".download"))
                    names.emplace_back(name);
            }
            for (auto const& name : names) {
                struct stat st{};
                ok = ok && !::fstatat(::dirfd(dir), name.c_str(), &st, AT_SYMLINK_NOFOLLOW) && S_ISREG(st.st_mode) &&
                     st.st_nlink == 1 && st.st_uid == ::geteuid() && !::unlinkat(::dirfd(dir), name.c_str(), 0);
            }
            ::closedir(dir);
        }
        return ok;
    }

    static bool empty(int directory) {
        int fd = ::openat(directory, ".", SessionDirectory::directory_flags);
        DIR* dir = fd >= 0 ? ::fdopendir(fd) : nullptr;
        if (!dir) {
            if (fd >= 0)
                ::close(fd);
            return false;
        }
        struct stat self{};
        bool ok = !::fstat(directory, &self);
        std::vector<std::string> names;
        while (auto* entry = ::readdir(dir)) {
            if (strcmp(entry->d_name, ".") && strcmp(entry->d_name, ".."))
                names.emplace_back(entry->d_name);
        }
        ::closedir(dir);
        for (auto const& name : names) {
            struct stat st{};
            ok = ok && !::fstatat(directory, name.c_str(), &st, AT_SYMLINK_NOFOLLOW) && S_ISREG(st.st_mode) &&
                 st.st_nlink == 1 && st.st_uid == self.st_uid && st.st_dev == self.st_dev &&
                 !::unlinkat(directory, name.c_str(), 0);
        }
        return ok;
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
