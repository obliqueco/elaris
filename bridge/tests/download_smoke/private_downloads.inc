// The generation held by this process for the recovery check. Counts below leave it out.
static std::filesystem::path g_live_generation;

static std::vector<std::filesystem::path> private_generations(std::filesystem::path const& downloads_dir) {
    std::vector<std::filesystem::path> found;
    auto root = downloads_dir.parent_path() / "profile" / "cache" / "PrivateDownloads";
    std::error_code error;
    for (std::filesystem::directory_iterator it(root, error), end; !error && it != end; it.increment(error)) {
        if (it->path() != g_live_generation && it->path().filename().string().starts_with("Private-"))
            found.push_back(it->path());
    }
    return found;
}

static bool private_partial(std::filesystem::path const& downloads_dir, uintmax_t minimum_bytes) {
    for (auto const& generation : private_generations(downloads_dir)) {
        if (has_temporary_download(generation, minimum_bytes))
            return true;
    }
    return false;
}

// Search suggestions are fetched while the ordinary session holds this site's cookie. The request must not carry it, a
// cookie the answer sets must not replace it, and a redirect, a refused address or a cancelled request gives no answer.
static bool test_search_suggestions(ElarisLadybird* bridge, HttpFixture const& fixture, Events& events) {
    auto fetch = [&](uint64_t request, char const* route) {
        return check(elaris_ladybird_fetch_search_suggestions(bridge, 0, fixture.url(route).c_str(), request),
                     "fetch search suggestions");
    };
    if (elaris_ladybird_fetch_search_suggestions(bridge, 0, "file:///etc/hosts", 9) == 0 ||
        elaris_ladybird_fetch_search_suggestions(bridge, 12345, fixture.url("/privacy/token").c_str(), 9) == 0) {
        std::cerr << "search suggestions accepted a file address or an unknown session\n";
        return false;
    }
    if (!fetch(1, "/privacy/token") || !fetch(2, "/privacy/private") || !fetch(3, "/privacy/redirect") ||
        !fetch(4, "/privacy/token"))
        return false;
    elaris_ladybird_cancel_search_suggestions(bridge, 4);
    if (!pump_until(bridge, [&] { return events.suggestions.size() >= 3; }))
        return false;
    auto deadline = std::chrono::steady_clock::now() + 250ms;
    if (!pump_until(bridge, [&] { return std::chrono::steady_clock::now() >= deadline; }))
        return false;
    if (events.suggestions.size() != 3 || events.suggestions[1] != "empty" || events.suggestions[2].empty() ||
        !events.suggestions[3].empty() || events.suggestions.contains(4)) {
        std::cerr << "search suggestions sent a cookie, followed a redirect or answered a cancelled request\n";
        return false;
    }
    return true;
}

static bool test_private_session(ElarisLadybird* bridge, HttpFixture const& fixture, Events& events,
                                 std::filesystem::path const& downloads_dir) {
    using View = std::unique_ptr<ElarisLadybirdView, decltype(&elaris_ladybird_destroy_view)>;
    auto create = [&](uint64_t id, bool private_view) {
        ElarisLadybirdView* raw = nullptr;
        auto factory = private_view ? elaris_ladybird_test_create_private_view : elaris_ladybird_create_view;
        check(factory(bridge, id, &raw), "create privacy test view");
        if (private_view)
            check(elaris_ladybird_set_private_download_directory(bridge, downloads_dir.c_str()), "private downloads");
        return View(raw, elaris_ladybird_destroy_view);
    };
    auto load = [&](View const& view, uint64_t id, char const* route, char const* expected) {
        if (!view)
            return false;
        events.titles.erase(id);
        if (!check(elaris_ladybird_load(view.get(), fixture.url(route).c_str()), "load privacy probe"))
            return false;
        if (pump_until(bridge, [&] { return events.titles[id] == expected; }))
            return true;
        std::cerr << "Privacy probe " << route << " for view " << id << " expected " << expected << ", observed "
                  << events.titles[id] << '\n';
        return false;
    };

    auto normal = create(201, false);
    if (!load(normal, 201, "/privacy/normal", "empty:normal:normal") ||
        !load(normal, 201, "/privacy/read", "normal:normal:normal"))
        return false;
    if (!test_search_suggestions(bridge, fixture, events) ||
        !load(normal, 201, "/privacy/read", "normal:normal:normal"))
        return false;
    auto first = create(202, true);
    auto second = create(203, true);
    if (!load(first, 202, "/privacy/read", "empty:empty:empty") ||
        !load(first, 202, "/privacy/private", "empty:private:private") ||
        !load(second, 203, "/privacy/read", "private:private:empty") ||
        !load(normal, 201, "/privacy/read", "normal:normal:normal"))
        return false;
    if (!load(normal, 201, "/privacy/idb/regular", "owner:empty") ||
        !load(first, 202, "/privacy/idb/private", "owner:empty") ||
        !load(second, 203, "/privacy/idb/read", "owner:private") ||
        !load(normal, 201, "/privacy/idb/read", "owner:regular"))
        return false;
    auto peer = create(208, false);
    if (!load(normal, 201, "/privacy/channel/listen", "listening") ||
        !load(first, 202, "/privacy/channel/listen", "listening") ||
        !load(peer, 208, "/privacy/channel/ordinary", "sent") ||
        !load(second, 203, "/privacy/channel/private", "sent") || !pump_until(bridge, [&] {
            return !events.titles[201].empty() && events.titles[201] != "listening" && !events.titles[202].empty() &&
                   events.titles[202] != "listening";
        }))
        return false;
    auto deadline = std::chrono::steady_clock::now() + 250ms;
    if (!pump_until(bridge, [&] { return std::chrono::steady_clock::now() >= deadline; }) ||
        events.titles[201] != "ordinary" || events.titles[202] != "private") {
        std::cerr << "Unexpected BroadcastChannel delivery: " << events.titles[201] << ", " << events.titles[202]
                  << '\n';
        return false;
    }
    peer.reset();
    auto const site = fixture.url("/");
    auto permission = [&](View const& view, char const* key, int32_t choice, int32_t expected) {
        int32_t result = -1;
        if (!check(elaris_ladybird_private_site_permission(view.get(), site.c_str(), key, choice, &result),
                   "private site permission"))
            return false;
        if (result == expected)
            return true;
        std::cerr << "Private microphone permission: expected " << expected << ", observed " << result << '\n';
        return false;
    };
    if (!permission(first, "microphone", -1, 0) || !permission(first, "microphone", 1, 1) ||
        !permission(second, "microphone", -1, 1) || !permission(second, "microphone", 2, 2) ||
        !permission(first, "microphone", -1, 2) || !permission(first, "microphone", 0, 0) ||
        !permission(second, "microphone", -1, 0) || !permission(first, "camera", -1, 0) ||
        !permission(first, "camera", 1, 1) || !permission(second, "camera", -1, 1) ||
        !permission(second, "camera", 0, 0) || !permission(first, "camera", -1, 0)) {
        std::cerr << "Private site permissions did not follow the shared session's settings\n";
        return false;
    }
    auto ordinary_permission = [&](int32_t choice) {
        return check(elaris_ladybird_set_permission(bridge, site.c_str(), "microphone", choice),
                     "ordinary site permission");
    };
    if (!ordinary_permission(2) || !permission(first, "microphone", 1, 2) || !ordinary_permission(0)) {
        std::cerr << "Private site permission did not respect the ordinary block\n";
        return false;
    }
    if (!permission(second, "microphone", -1, 0) || !permission(first, "microphone", 1, 1)) {
        std::cerr << "Private site permission stored a grant while the ordinary block was active\n";
        return false;
    }
    // A private session given a profile's list honors only its blocks, not its grants or the ordinary session's blocks.
    auto profile_list = [&](std::string const& json) {
        return check(elaris_ladybird_set_session_site_permissions(bridge, 0, json.c_str()), "private site blocks");
    };
    auto const profile_choices = "[[\"" + site + "\",\"microphone\",2],[\"" + site + "\",\"camera\",1]]";
    if (!permission(first, "microphone", 0, 0) || !ordinary_permission(2) || !profile_list(profile_choices) ||
        !permission(first, "microphone", 1, 2) || !permission(second, "camera", -1, 0) || !profile_list("[]") ||
        !permission(second, "microphone", -1, 0) || !ordinary_permission(0) || !permission(first, "microphone", 1, 1)) {
        std::cerr << "Private site permissions did not follow the given profile's blocks\n";
        return false;
    }
    if (elaris_ladybird_test_reset_private_session(bridge) == 0) {
        std::cerr << "Private session reset succeeded while views remained open\n";
        return false;
    }
    first.reset();
    if (!load(second, 203, "/privacy/opfs/private", "owner:7:private") ||
        !load(second, 203, "/privacy/read-again", "private:private:empty"))
        return false;
    auto private_download = downloads_dir / "private-probe.bin";
    auto download_url = fixture.url("/small");
    if (!check(elaris_ladybird_test_start_private_download(second.get(), download_url.c_str(), "private-probe.bin"),
               "start private download"))
        return false;
    // The file and its private-download event arrive on separate pumps, so wait for both.
    if (!pump_until(bridge,
                    [&] { return std::filesystem::exists(private_download) && !events.private_downloads.empty(); })) {
        std::cerr << "Private download did not finish or was not reported as private\n";
        return false;
    }
    if (!events.downloads.empty()) {
        std::cerr << "Private download reached the ordinary download list\n";
        return false;
    }
    if (!elaris_ladybird_test_private_request_servers(bridge)) {
        std::cerr << "Privacy probe did not create a private RequestServer\n";
        return false;
    }
    auto active_path = downloads_dir / "private-active.bin";
    if (!check(elaris_ladybird_test_start_private_download(second.get(), fixture.url("/slow").c_str(),
                                                           "private-active.bin"),
               "start active private download") ||
        !pump_until(bridge, [&] { return private_partial(downloads_dir, 1); }) ||
        has_temporary_download(downloads_dir) || std::filesystem::exists(active_path)) {
        std::cerr << "Expected a private partial in the generation directory and none beside user files\n";
        return false;
    }
    second.reset();
    auto closed_callbacks = events.callbacks[203];
    ElarisLadybirdView* overlapping{};
    if (elaris_ladybird_reset_private_session(bridge) != 1 ||
        elaris_ladybird_create_private_view(bridge, 204, &overlapping) >= 0 || overlapping)
        return false;
    if (!check(elaris_ladybird_test_reset_private_session(bridge), "reset private browsing session"))
        return false;

    if (elaris_ladybird_test_private_request_servers(bridge)) {
        std::cerr << "A private RequestServer survived reset\n";
        return false;
    }
    if (!std::filesystem::exists(private_download)) {
        std::cerr << "Private reset removed a completed download\n";
        return false;
    }
    for (uint64_t id = 204; id < 207; ++id) {
        auto fresh = create(id, true);
        if (!load(fresh, id, "/privacy/opfs/read", "NotFoundError") ||
            !load(fresh, id, "/privacy/idb/read", "owner:empty") ||
            !load(fresh, id, "/privacy/read", "empty:empty:empty") || !permission(fresh, "microphone", -1, 0) ||
            !permission(fresh, "camera", -1, 0))
            return false;
        if (!load(fresh, id, "/privacy/private", "empty:private:private"))
            return false;
        fresh.reset();
        if (!check(elaris_ladybird_test_reset_private_session(bridge), "reset after reopening private session"))
            return false;
        if (elaris_ladybird_test_private_request_servers(bridge)) {
            std::cerr << "A private RequestServer survived a subsequent reset\n";
            return false;
        }
    }
    if (!load(normal, 201, "/privacy/read", "normal:normal:normal"))
        return false;
    if (std::filesystem::exists(active_path) || has_temporary_download(downloads_dir) ||
        !private_generations(downloads_dir).empty() || events.callbacks[203] != closed_callbacks ||
        !events.downloads.empty()) {
        std::cerr << "Private reset left download data or delivered callbacks from the closed session\n";
        return false;
    }
    return true;
}

// Nothing a private download touched may name it in files the profile keeps.
static bool profile_forgets(std::filesystem::path const& profile, std::vector<std::string> const& needles) {
    std::error_code error;
    for (std::filesystem::recursive_directory_iterator it(profile, error), end; !error && it != end;
         it.increment(error)) {
        if (!it->is_regular_file(error))
            continue;
        std::ifstream file(it->path(), std::ios::binary);
        std::string contents((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
        for (auto const& needle : needles) {
            if (contents.find(needle) != std::string::npos) {
                std::cerr << "profile file " << it->path() << " kept " << needle << '\n';
                return false;
            }
        }
    }
    return true;
}

static std::optional<std::filesystem::path> other_filesystem(std::filesystem::path const& root) {
    namespace fs = std::filesystem;
    auto mount = root / "other-filesystem";
    fs::create_directories(mount);
#if defined(__APPLE__)
    auto image = root / "other.dmg";
    auto create = "hdiutil create -quiet -size 64m -fs APFS -volname ElarisOther '" + image.string() + "'";
    auto attach = "hdiutil attach -quiet -nobrowse -mountpoint '" + mount.string() + "' '" + image.string() + "'";
    if (std::system(create.c_str()) || std::system(attach.c_str()))
        return std::nullopt;
#else
    // /dev/shm is a separate tmpfs on Linux.
    mount = fs::path("/dev/shm") / ("elaris-" + std::to_string(::getpid()));
    std::error_code error;
    fs::create_directories(mount, error);
    if (error)
        return std::nullopt;
#endif
    struct stat here{}, there{};
    if (::stat(root.c_str(), &here) || ::stat(mount.c_str(), &there) || here.st_dev == there.st_dev)
        return std::nullopt;
    return mount;
}

static void release_other_filesystem(std::filesystem::path const& mount) {
#if defined(__APPLE__)
    auto detach = "hdiutil detach -quiet -force '" + mount.string() + "'";
    (void)std::system(detach.c_str());
#else
    std::error_code error;
    std::filesystem::remove_all(mount, error);
#endif
}

static bool test_private_transfers(ElarisLadybird* bridge, HttpFixture const& fixture, Events& events,
                                   std::filesystem::path const& downloads_dir) {
    namespace fs = std::filesystem;
    auto root = downloads_dir.parent_path();
    auto other = other_filesystem(root);
    if (!other) {
        std::cerr << "could not create a second filesystem for the private transfer test\n";
        return false;
    }
    bool passed = false;
    ElarisLadybirdView* raw = nullptr;
    if (check(elaris_ladybird_test_create_private_view(bridge, 230, &raw), "create transfer view")) {
        auto find = [&](std::string const& name) -> DownloadState const* {
            for (auto const& [id, state] : events.private_downloads) {
                if (state.filename == name)
                    return &state;
            }
            return nullptr;
        };
        auto settled = [&](std::string const& name, int32_t status) {
            return pump_until(bridge, [&] {
                auto state = find(name);
                return state && state->status == status;
            });
        };
        auto leftovers = [&] { return has_temporary_download(*other) || private_partial(downloads_dir, 0); };
        auto begin = [&](char const* route, char const* name) {
            return check(elaris_ladybird_test_start_private_download(raw, fixture.url(route).c_str(), name),
                         "start private transfer");
        };
        passed =
            check(elaris_ladybird_set_private_download_directory(bridge, other->c_str()), "move downloads off device");

        // Completion across filesystems leaves one finished file and no partial on either side.
        passed = passed && begin("/small", "device.bin") && settled("device.bin", ELARIS_LADYBIRD_DOWNLOAD_COMPLETED) &&
                 fs::file_size(*other / "device.bin") == 64 * 1024 && !leftovers();
        if (!passed)
            std::cerr << "cross-device private completion failed\n";

        // A file that appeared at the destination first is not replaced.
        if (passed) {
            std::ofstream(*other / "taken.bin") << "mine";
            auto numbered = [&] {
                size_t count = 0;
                for (auto const& entry : fs::directory_iterator(*other))
                    count += entry.path().filename().string().starts_with("taken");
                return count == 2;
            };
            passed = begin("/small", "taken.bin") && pump_until(bridge, numbered) &&
                     fs::file_size(*other / "taken.bin") == 4 && !leftovers();
            if (!passed)
                std::cerr << "private download replaced or lost a colliding file\n";
        }

        // Cancelling removes the partial at once, while the generation is still live.
        if (passed) {
            passed =
                begin("/slow", "cancel.bin") && pump_until(bridge, [&] { return private_partial(downloads_dir, 1); });
            auto state = find("cancel.bin");
            passed = passed && state && check(elaris_ladybird_cancel_download(bridge, state->id), "cancel") &&
                     settled("cancel.bin", ELARIS_LADYBIRD_DOWNLOAD_CANCELLED) && !private_partial(downloads_dir, 0) &&
                     !fs::exists(*other / "cancel.bin") && !leftovers();
            if (!passed)
                std::cerr << "cancelling a private download left a partial\n";
        }

        // A destination that refuses the file fails the download and shows nothing finished.
        if (passed) {
            auto locked = *other / "locked";
            fs::create_directory(locked);
            fs::permissions(locked, fs::perms::owner_read | fs::perms::owner_exec);
            passed =
                check(elaris_ladybird_set_private_download_directory(bridge, locked.c_str()), "refuse destination");
            bool started = passed && elaris_ladybird_test_start_private_download(raw, fixture.url("/small").c_str(),
                                                                                 "refused.bin") == 0;
            passed = passed && (!started || settled("refused.bin", ELARIS_LADYBIRD_DOWNLOAD_FAILED)) &&
                     fs::is_empty(locked) && !private_partial(downloads_dir, 0);
            fs::permissions(locked, fs::perms::owner_all);
            if (!passed)
                std::cerr << "a refused private destination exposed a file or kept a partial: started=" << started
                          << " empty=" << fs::is_empty(locked) << " partial=" << private_partial(downloads_dir, 0)
                          << " error=" << elaris_ladybird_last_error() << '\n';
        }
    }
    if (raw)
        elaris_ladybird_destroy_view(raw);
    bool reset = check(elaris_ladybird_test_reset_private_session(bridge), "reset after transfers");
    release_other_filesystem(*other);
    if (!reset || !private_generations(downloads_dir).empty()) {
        std::cerr << "private reset left a generation directory\n";
        return false;
    }
    return passed && profile_forgets(root / "profile", {"device.bin", "taken.bin", "cancel.bin", "refused.bin",
                                                        "private-active.bin", "private-probe.bin"});
}
