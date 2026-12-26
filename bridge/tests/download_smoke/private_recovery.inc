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
