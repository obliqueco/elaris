// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include <filesystem>
#include <memory>

enum class ClearCategory { SiteData, HttpCache };

namespace Elaris {

class SessionDirectory {
  public:
    SessionDirectory();
    ~SessionDirectory();

    bool acquire(std::filesystem::path const&);
    bool valid() const;
    bool clear_cache() const;
    bool create_marker(std::filesystem::path const&) const;
    bool remove_marker(std::filesystem::path const&) const;
    std::filesystem::path const& path() const;

  private:
    friend class PrivateDownloads;
    bool lock_directory(std::filesystem::path const&, bool create, bool* busy = nullptr);
    struct Lock;
    std::unique_ptr<Lock> m_lock;
};

struct SessionRoots {
    SessionDirectory data;
    SessionDirectory cache;

    bool valid() const {
        return data.valid() && cache.valid();
    }
};

class PrivateDownloads {
  public:
    bool create(std::filesystem::path const&);
    bool remove(std::filesystem::path const&);
    static bool recover(std::filesystem::path const&);
    std::filesystem::path const& path() const {
        return m_directory.path();
    }

  private:
    bool remove_directory();
    SessionDirectory m_directory;
};

} // namespace Elaris
