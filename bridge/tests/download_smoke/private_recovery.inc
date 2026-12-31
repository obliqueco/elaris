static bool remounted_private_cleanup(std::filesystem::path const& root) {
    namespace fs = std::filesystem;
    using Elaris::PrivateDownloads;
    auto generations = root / "private-remount";
    auto mounted = root / "removable";
    auto offline = root / "disconnected";
    auto stage = [&](fs::path const& generation, int id, bool change_device = false) {
        auto name = "." + generation.filename().string() + "." + std::to_string(id) +
                    ".16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download";
        struct stat info{};
        if (::stat(mounted.c_str(), &info) ||
            !(std::ofstream(generation / "destinations", std::ios::app)
              << static_cast<uint64_t>(info.st_dev) + change_device << ':' << info.st_ino << '\t' << name << '\t'
              << mounted.string() << '\n') ||
            !(std::ofstream(mounted / name) << "private"))
            return fs::path{};
        return mounted / name;
    };

    // A remount can change both device and inode. An empty directory or a different copy
    // from this generation is not proof that the journalled copy was removed.
    PrivateDownloads remount;
    if (!remount.create(generations) || !fs::create_directory(mounted))
        return false;
    auto copy = stage(remount.path(), 42, true);
    auto decoy =
        mounted / ("." + remount.path().filename().string() + ".42.16eeedab-e9ec-4850-9b99-55ce7ba6b8f8.download");
    if (copy.empty() || !std::ofstream(remount.path() / "cleanup.pending") || !remount.remove(generations))
        return false;
    fs::rename(mounted, offline);
    if (!fs::create_directory(mounted) || PrivateDownloads::recover(generations) || !(std::ofstream(decoy) << "keep") ||
        PrivateDownloads::recover(generations) || !fs::exists(decoy))
        return false;
    fs::create_hard_link(offline / copy.filename(), copy);
    if (PrivateDownloads::recover(generations) || !fs::exists(copy) || !fs::remove(offline / copy.filename()) ||
        !PrivateDownloads::recover(generations) || fs::exists(remount.path()) || fs::exists(copy) ||
        !fs::remove(decoy) || !fs::remove(offline))
        return false;

    // Only one of the two directories can be available at a time.
    PrivateDownloads alternating;
    if (!alternating.create(generations))
        return false;
    auto journal = alternating.path() / "destinations";
    auto first = stage(alternating.path(), 44, true);
    if (first.empty())
        return false;
    auto first_size = fs::file_size(journal);
    fs::rename(mounted, offline);
    if (!fs::create_directory(mounted))
        return false;
#ifdef __linux__
    // Staging and removing an exact basename need no permission to list the directory.
    if (::chmod(mounted.c_str(), 0300))
        return false;
#endif
    auto second = stage(alternating.path(), 45);
    if (second.empty() || !std::ofstream(alternating.path() / "cleanup.pending") || !alternating.remove(generations) ||
        PrivateDownloads::recover(generations) || fs::exists(second) || fs::file_size(journal) != first_size ||
        !fs::exists(offline / first.filename()) || !fs::remove(mounted))
        return false;
    fs::rename(offline, mounted);
    // Persist the last removal even if the marker blocks teardown, then simulate a crash after marker deletion.
    auto marker = alternating.path() / "cleanup.pending";
    auto link = root / "held-marker";
    fs::create_hard_link(marker, link);
    if (PrivateDownloads::recover(generations) || fs::exists(first) || !fs::exists(journal) ||
        fs::file_size(journal) != 0 || !fs::remove(link) || !fs::remove(marker))
        return false;
    return PrivateDownloads::recover(generations) && !fs::exists(alternating.path()) && !fs::exists(first) &&
           fs::remove(generations) && fs::remove(mounted);
}

// A failed staged deletion must survive reset, an unavailable mount and a different directory at the same path.
static bool deferred_private_cleanup(std::filesystem::path const& root) {
    namespace fs = std::filesystem;
    auto generations = root / "private-retry";
    auto destination = root / "private\tdestination";
    auto offline = root / "unmounted";
    Elaris::PrivateDownloads live, next;
    if (!live.create(generations) || !fs::create_directory(destination))
        return false;
    auto directory = live.path();
    auto journal = directory / "destinations";
    auto partial = directory / "partial";
    auto staged =
        destination / ("." + directory.filename().string() + ".42.16eeedab-e9ec-4850-9b99-55ce7ba6b8f7.download");
    struct stat info{};
    if (::stat(destination.c_str(), &info) ||
        !(std::ofstream(journal) << static_cast<uint64_t>(info.st_dev) << ':' << info.st_ino << '\t'
                                 << destination.string() << '\n') ||
        !std::ofstream(directory / "cleanup.pending") || !(std::ofstream(partial) << "private") ||
        !(std::ofstream(staged) << "private"))
        return false;
    fs::rename(destination, offline);
    if (!live.remove(generations) || fs::exists(partial) || !fs::exists(journal) || !next.create(generations) ||
        Elaris::PrivateDownloads::recover(generations) || !fs::exists(journal))
        return false;
    // After a crash there may also be local partials to clear while the drive is unavailable.
    if (!(std::ofstream(partial) << "private") || !fs::create_directory(destination) ||
        !(std::ofstream(staged) << "keep") || Elaris::PrivateDownloads::recover(generations) || fs::exists(partial) ||
        !fs::exists(journal) || !fs::remove(staged) || !fs::remove(destination))
        return false;
    fs::rename(offline, destination);
    // Two legacy records share a mountpoint and inode. The offline device is listed first.
    auto device = static_cast<uint64_t>(info.st_dev);
    auto record = [&](uint64_t dev) {
        return std::to_string(dev) + ':' + std::to_string(info.st_ino) + '\t' + destination.string() + '\n';
    };
    auto missing = record(device ^ 1);
    fs::rename(staged, offline);
    if (!(std::ofstream(journal) << missing << record(device)) || !(std::ofstream(staged) << "second"))
        return false;
    if (Elaris::PrivateDownloads::recover(generations) || fs::exists(staged))
        return false;
    std::ifstream remaining(journal);
    if (std::string(std::istreambuf_iterator<char>(remaining), {}) != missing)
        return false;
    // A renumbered device still needs its own staged copy before the remaining record can retire.
    if (Elaris::PrivateDownloads::recover(generations) || !fs::exists(journal))
        return false;
    fs::rename(offline, staged);
    return Elaris::PrivateDownloads::recover(generations) && !fs::exists(staged) && !fs::exists(directory) &&
           next.remove(generations) && fs::remove(generations) && fs::remove(destination) &&
           remounted_private_cleanup(root);
}

// Runs in a child that the test ends with SIGKILL, so nothing it owns is released in an orderly way.
static bool kill_child(ElarisLadybird* bridge, std::string const& origin, std::string_view phase,
                       std::filesystem::path const& profile, std::filesystem::path const& destination) {
    namespace fs = std::filesystem;
    if (phase == "kill-recover")
        return true;
    auto generations = profile / "cache" / "PrivateDownloads";
    auto partial = [&](uintmax_t minimum) {
        std::error_code error;
        for (fs::directory_iterator it(generations, error), end; !error && it != end; it.increment(error)) {
            if (has_temporary_download(it->path(), minimum))
                return true;
        }
        return false;
    };
    ElarisLadybirdView* raw = nullptr;
    if (!check(elaris_ladybird_test_create_private_view(bridge, 240, &raw), "private view") ||
        !check(elaris_ladybird_set_private_download_directory(bridge, destination.c_str()), "destination") ||
        !check(elaris_ladybird_test_start_private_download(raw, (origin + "/slow").c_str(), "kill.bin"), "download"))
        return false;
    constexpr auto complete = 24U * 1024U * 1024U;
    if (phase == "kill-active") {
        if (!pump_until(bridge, [&] { return partial(1); }))
            return false;
    } else if (phase == "kill-generation") {
        // The download is finished and moved, and the private generation is still live.
        if (!pump_until(bridge, [&] {
                std::error_code error;
                return fs::exists(destination / "kill.bin") &&
                       fs::file_size(destination / "kill.bin", error) == complete;
            }))
            return false;
    } else {
        // The parent ends this process while the finished partial is being moved.
        pump_until(bridge, [] { return false; }, 60s);
        return false;
    }
    ::raise(SIGKILL);
    return false;
}

static bool kill_probe(char** argv, std::string const& origin, std::filesystem::path const& root) {
    namespace fs = std::filesystem;
    constexpr auto complete = 24U * 1024U * 1024U;
    for (std::string stage : {"active", "transfer", "generation"}) {
        auto profile = root / ("kill-" + stage);
        fs::create_directories(profile / "cache");
        auto destination = profile / "Downloads";
        std::optional<fs::path> other;
        if (stage == "transfer") {
            auto mount_root = profile / "mount-root";
            fs::create_directories(mount_root);
            other = other_filesystem(mount_root);
            if (!other)
                return false;
            destination = *other / "dest";
        }
        fs::create_directories(destination);
        // Files a user could own that look like ours. None carries a generation's name, so none may go.
        auto decoys = {destination / ".Private-0123456789abcdef0123456789abcdef.1.0.download",
                       destination / ".p9.cafe.download", destination / "notes.download"};
        for (auto const& decoy : decoys)
            std::ofstream(decoy) << "user";
        setenv("ELARIS_TEST_DESTINATION", destination.c_str(), 1);

        auto spawn = [&](std::string phase) {
            std::string profile_text = profile.string(), origin_text = origin;
            char* args[]{argv[0], argv[1], profile_text.data(), origin_text.data(), phase.data(), nullptr};
            pid_t pid{};
            return posix_spawn(&pid, argv[0], nullptr, nullptr, args, environ) ? pid_t{-1} : pid;
        };
        auto hidden_copy = [&] {
            std::error_code error;
            for (fs::directory_iterator it(destination, error), end; !error && it != end; it.increment(error)) {
                auto name = it->path().filename().string();
                if (name.starts_with(".Private-") && name != ".Private-0123456789abcdef0123456789abcdef.1.0.download")
                    return true;
            }
            return false;
        };
        bool saw_copy = false;
        auto pid = spawn("kill-" + stage);
        int status{};
        if (pid < 0)
            return false;
        if (stage == "transfer") {
            // Poll tightly so the kill lands while the partial is moving. Either side of the move is valid.
            auto until = std::chrono::steady_clock::now() + 60s;
            while (std::chrono::steady_clock::now() < until && !saw_copy && !fs::exists(destination / "kill.bin") &&
                   waitpid(pid, &status, WNOHANG) == 0)
                saw_copy = hidden_copy();
            ::kill(pid, SIGKILL);
        }
        if (waitpid(pid, &status, 0) != pid || !WIFSIGNALED(status) || WTERMSIG(status) != SIGKILL) {
            std::cerr << "kill-" << stage << " was not ended by SIGKILL, status " << status << '\n';
            return false;
        }
        auto generations = profile / "cache" / "PrivateDownloads";
        auto count = [&] {
            size_t found = 0;
            std::error_code error;
            for (fs::directory_iterator it(generations, error), end; !error && it != end; it.increment(error))
                found += it->path().filename().string().starts_with("Private-");
            return found;
        };
        if (count() != 1) {
            std::cerr << "kill-" << stage << " left " << count() << " generation directories\n";
            return false;
        }
        // A new process finds the dead generation by its released lock and removes what it can prove is its own.
        auto recover = spawn("kill-recover");
        if (recover < 0 || waitpid(recover, &status, 0) != recover || !WIFEXITED(status) || WEXITSTATUS(status) != 0)
            return false;
        bool ok = count() == 0;
        std::error_code error;
        for (auto const& decoy : decoys)
            ok = ok && fs::exists(decoy);
        for (fs::directory_iterator it(destination, error), end; !error && it != end; it.increment(error)) {
            auto name = it->path().filename().string();
            bool decoy = std::any_of(decoys.begin(), decoys.end(), [&](auto const& d) { return d.filename() == name; });
            bool finished = name == "kill.bin" && fs::file_size(it->path()) == complete;
            if (!decoy && !finished) {
                std::cerr << "kill-" << stage << " kept " << name << '\n';
                ok = false;
            }
        }
        bool has_final = fs::exists(destination / "kill.bin");
        ok = ok && (stage != "active" || !has_final) && (stage != "generation" || has_final);
        std::cerr << "kill-" << stage << ": copy " << (saw_copy ? "in progress" : "not observed") << ", final file "
                  << (has_final ? "present" : "absent") << '\n';
        if (other)
            release_other_filesystem(*other);
        if (!ok) {
            std::cerr << "kill-" << stage << " recovery was wrong\n";
            return false;
        }
    }
    return true;
}
