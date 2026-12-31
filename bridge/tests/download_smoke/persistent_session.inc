static constexpr int interrupted_after_fence = 73;
static constexpr int interrupted_in_write = 74;

static bool persistent_probe(ElarisLadybird* bridge, Events& events, std::string const& origin, std::string_view phase,
                             std::filesystem::path const& profile) {
    auto fail = [&](std::string_view step) {
        std::cerr << phase << " failed at: " << step << '\n';
        return false;
    };
    uint64_t a{}, b{}, duplicate{};
    if (!check(elaris_ladybird_test_open_session(bridge, 1, &a), "open A") ||
        !check(elaris_ladybird_test_open_session(bridge, 2, &b), "open B") || a == b ||
        elaris_ladybird_test_open_session(bridge, 1, &duplicate) == 0)
        return fail("open two distinct sessions");
    auto downloads_a = profile / "Downloads-a";
    auto downloads_b = profile / "Downloads-b";
    std::filesystem::create_directories(downloads_a);
    std::filesystem::create_directories(downloads_b);
    if (elaris_ladybird_set_session_download_directory(bridge, a, "relative") == 0 ||
        elaris_ladybird_set_private_download_directory(bridge, downloads_a.c_str()) == 0 ||
        !check(elaris_ladybird_set_session_download_directory(bridge, a, downloads_a.c_str()), "downloads of A") ||
        !check(elaris_ladybird_set_session_download_directory(bridge, b, downloads_b.c_str()), "downloads of B"))
        return fail("set session download directories");

    using View = std::unique_ptr<ElarisLadybirdView, decltype(&elaris_ladybird_destroy_view)>;
    auto open = [&](uint64_t id, uint64_t tab) {
        ElarisLadybirdView* view{};
        check(elaris_ladybird_session_view(bridge, id, tab, &view), "session view");
        return View(view, elaris_ladybird_destroy_view);
    };
    auto load = [&](View const& view, uint64_t tab, std::string const& route, std::string_view expected) {
        events.titles.erase(tab);
        if (view && check(elaris_ladybird_load(view.get(), (origin + "/privacy/" + route).c_str()), "navigate") &&
            pump_until(bridge, [&] { return events.titles[tab] == expected; }, 8s))
            return true;
        std::cerr << phase << " tab " << tab << " " << route << " expected " << expected << " got "
                  << events.titles[tab] << '\n';
        return false;
    };
    auto close_session = [&](uint64_t id) {
        int result{};
        return pump_until(
                   bridge,
                   [&] {
                       result = elaris_ladybird_close_session(bridge, id);
                       return result != 1;
                   },
                   5s) &&
               check(result, "retire session");
    };
    if (phase == "crashwrite") {
        // Both identities are open. Die inside a write to A's database, with B live and holding its own.
        auto two = open(b, 302);
        if (!two || !elaris_ladybird_test_session_stores(two.get(), 2, false))
            return fail("stores of B");
        elaris_ladybird_test_crash_in_session_write(bridge, a, interrupted_in_write);
        return fail("start a write in A"); // Only reached when the write could not be started.
    }
    if (phase == "recover") {
        // The next start finds A's interrupted transaction: it must open, keep what was committed, show none of the
        // rest, and leave B alone.
        auto one = open(a, 301);
        auto two = open(b, 302);
        if (!one || !two || !check(elaris_ladybird_test_session_database_intact(bridge, a), "A database") ||
            !check(elaris_ladybird_test_session_database_intact(bridge, b), "B database") ||
            !elaris_ladybird_test_session_stores(one.get(), 1, false) ||
            !elaris_ladybird_test_session_stores(two.get(), 2, false))
            return fail("stores after an interrupted write");
        one.reset();
        two.reset();
        return close_session(a) && close_session(b);
    }
    if (phase == "permissions") {
        // Bulk settings belong to the ordinary session. Secondary sessions keep their own decisions.
        auto json = "[[\"" + origin + "\",\"geolocation\",1]]";
        auto url = origin + "/privacy/permission";
        ElarisLadybirdView* plain{};
        if (!check(elaris_ladybird_set_permissions(bridge, json.c_str()), "bulk permissions") ||
            !check(elaris_ladybird_create_view(bridge, 320, &plain), "ordinary view"))
            return false;
        View ordinary(plain, elaris_ladybird_destroy_view);
        auto one = open(a, 301);
        auto two = open(b, 302);
        events.prompts.clear();
        // A session whose profile has set no policy refuses every prompt instead of asking.
        bool closed = check(elaris_ladybird_load(one.get(), url.c_str()), "unconfigured A") &&
                      pump_until(bridge, [&] { return events.titles[301] == "error:1"; }, 8s) && !events.prompts[301];
        // Each session takes its own profile's defaults. A blocks location, B allows the prompt.
        closed = closed &&
                 check(elaris_ladybird_set_session_permission_defaults(bridge, a, "[\"location\"]"), "A defaults") &&
                 check(elaris_ladybird_set_session_permission_defaults(bridge, b, "[]"), "B defaults");
        events.titles.erase(301);
        bool granted = closed && check(elaris_ladybird_load(ordinary.get(), url.c_str()), "ordinary load") &&
                       pump_until(bridge, [&] { return events.titles[320] == "allowed"; }, 8s) && !events.prompts[320];
        bool isolated = granted && check(elaris_ladybird_load(one.get(), url.c_str()), "A") &&
                        check(elaris_ladybird_load(two.get(), url.c_str()), "B") &&
                        pump_until(
                            bridge, [&] { return events.prompts[302]; }, 8s) &&
                        pump_until(
                            bridge, [&] { return events.titles[301] == "error:1"; }, 8s) &&
                        !events.prompts[301] && events.titles[302] != "allowed";
        // Lift A's block: it prompts again, and B's policy never changed.
        isolated = isolated && check(elaris_ladybird_set_session_permission_defaults(bridge, a, "[]"), "A open");
        events.titles.erase(301);
        isolated = isolated && check(elaris_ladybird_load(one.get(), url.c_str()), "A again") &&
                   pump_until(bridge, [&] { return events.prompts[301]; }, 8s) && events.titles[301] != "allowed";
        // A delayed answer to a document that has since been replaced must not decide the new one.
        auto stale = events.prompts[301];
        events.titles.erase(301);
        bool delayed =
            isolated &&
            check(elaris_ladybird_load(one.get(), (origin + "/privacy/permission-again").c_str()), "second document");
        delayed =
            delayed && pump_until(bridge, [&] { return events.prompts[301] && events.prompts[301] != stale; }, 8s);
        auto fresh = events.prompts[301];
        int32_t accepted = -1;
        delayed = delayed && check(elaris_ladybird_reply_to_permission(one.get(), stale, 1, &accepted), "stale") &&
                  !accepted && events.prompts[301] == fresh && events.titles[301] != "allowed" &&
                  check(elaris_ladybird_reply_to_permission(one.get(), fresh, 0, &accepted), "dismiss fresh") &&
                  !accepted && pump_until(bridge, [&] { return events.titles[301] == "error:1"; }, 8s);
        // A profile's whole list replaces what its session decided, and only its session's.
        events.titles.erase(301);
        bool replaced = check(elaris_ladybird_set_session_site_permissions(bridge, a, json.c_str()), "A list") &&
                        check(elaris_ladybird_load(one.get(), url.c_str()), "A listed") &&
                        pump_until(bridge, [&] { return events.titles[301] == "allowed"; }, 8s);
        events.titles.erase(301);
        events.prompts.erase(301);
        replaced = replaced && check(elaris_ladybird_set_session_site_permissions(bridge, a, "[]"), "A empty") &&
                   check(elaris_ladybird_load(one.get(), url.c_str()), "A unlisted") &&
                   pump_until(bridge, [&] { return events.prompts[301]; }, 8s) && events.titles[301] != "allowed";
        (void)elaris_ladybird_set_permission(bridge, origin.c_str(), "geolocation", 0);
        if (!granted || !isolated || !delayed || !replaced)
            std::cerr << "permission ownership failed closed=" << closed << " granted=" << granted
                      << " isolated=" << isolated << " delayed=" << delayed << " replaced=" << replaced
                      << " prompts=" << events.prompts[301] << "/" << events.prompts[302]
                      << " titles=" << events.titles[301] << "/" << events.titles[302] << '\n';
        one.reset();
        two.reset();
        ordinary.reset();
        return granted && isolated && delayed && replaced && close_session(a) && close_session(b);
    }
    if (phase == "clear-cache" || phase == "clear-cache-control") {
        namespace fs = std::filesystem;
        auto cache = profile / "cache" / "Identity-1";
        auto moved = profile / "cache" / "moved";
        // A page keeps a request server of A alive through both clears.
        auto view = open(a, 301);
        if (!view || !check(elaris_ladybird_load(view.get(), (origin + "/privacy/cache").c_str()), "navigate") ||
            !pump_until(bridge, [&] { return events.titles[301].starts_with("cache:"); }, 8s))
            return false;
        auto clear = [&](uint64_t request, int64_t since_ms, int expected, std::chrono::seconds timeout) {
            if (!check(elaris_ladybird_clear_session_data(bridge, a, since_ms, ELARIS_LADYBIRD_CLEAR_CACHE, request),
                       "clear cache"))
                return false;
            auto answered = [&] { return events.cleared.contains(request); };
            auto server = elaris_ladybird_test_session_child(view.get(), true, false);
            auto asked = std::chrono::steady_clock::now();
            bool settled = pump_until(bridge, answered, timeout);
            if (settled && events.cleared.at(request) == expected)
                return true;
            auto elapsed =
                std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - asked);
            std::cerr << phase << " clear " << request << ": expected=" << expected
                      << " answer=" << (settled ? std::to_string(events.cleared.at(request)) : "none")
                      << " after=" << elapsed.count() << "ms request server " << server << " -> "
                      << elaris_ladybird_test_session_child(view.get(), true, false) << " sites left:";
            std::error_code error;
            for (auto const& entry : fs::directory_iterator(cache / "Sites", error))
                std::cerr << ' ' << entry.path().filename();
            std::cerr << '\n';
            return false;
        };
        auto dormant = [&](char const* site, timespec used) {
            auto directory = cache / "Sites" / site;
            fs::create_directories(directory);
            std::ofstream(directory / "entry") << site;
            timespec const times[]{used, used};
            return utimensat(AT_FDCWD, (directory / "entry").c_str(), times, 0) == 0;
        };
        // Two sites last used within one second, on either side of the cutoff.
        time_t second = time(nullptr) - 100;
        if (!dormant("older", {.tv_sec = second, .tv_nsec = 200'000'000}) ||
            !dormant("newer", {.tv_sec = second, .tv_nsec = 800'000'000}) ||
            !clear(1, static_cast<int64_t>(second) * 1000 + 500, 1, 8s) || !fs::exists(cache / "Sites" / "older") ||
            fs::exists(cache / "Sites" / "newer")) {
            std::cerr << "a clear did not tell two uses within one second apart\n";
            return false;
        }

        // The control drops the guard, so the same clear must then reach the replacement directory.
        bool control = phase == "clear-cache-control";
        if (control && !check(elaris_ladybird_test_drop_storage_guard(bridge, a), "drop guard"))
            return false;
        fs::rename(cache, moved);
        fs::copy(moved, cache, fs::copy_options::recursive);
        fs::permissions(cache, fs::perms::owner_all);
        bool ready = dormant("decoy", {.tv_sec = second, .tv_nsec = 0});
        std::vector<fs::path> before;
        for (auto const& entry : fs::recursive_directory_iterator(cache))
            before.push_back(entry.path());
        // Only the unguarded control waits for a live RequestServer to clear a moved cache, which can take
        // over 15 seconds on macOS. The guard must reject the swap promptly.
        bool reported = clear(2, -1, control ? 1 : 0, control ? 30s : 8s);
        bool kept = std::all_of(before.begin(), before.end(), [](auto const& path) { return fs::exists(path); });
        bool decoy = fs::exists(cache / "Sites" / "decoy");
        view.reset();
        bool retired = close_session(a) && close_session(b);
        fs::remove_all(cache);
        fs::rename(moved, cache);
        if (!ready || !reported || (control ? decoy : !kept) || !retired)
            std::cerr << phase << " of a replaced cache root: ready=" << ready << " reported=" << reported
                      << " kept=" << kept << " decoy=" << decoy << " retired=" << retired << '\n';
        return ready && reported && (control ? !decoy : kept) && retired;
    }
    if (phase == "replace" || phase == "replace-control") {
        namespace fs = std::filesystem;
        auto cache = profile / "cache" / "Identity-1";
        auto moved = profile / "cache" / "moved";
        if (!fs::is_directory(cache))
            return false;
        // The control drops the guard, so the same swap must then reach the replacement directory.
        // That proves the first run fails because of the guard and not for an unrelated reason.
        bool control = phase == "replace-control";
        if (control && !check(elaris_ladybird_test_drop_storage_guard(bridge, a), "drop guard"))
            return false;
        fs::rename(cache, moved);
        fs::create_directory(cache);
        fs::permissions(cache, fs::perms::owner_all);
        auto view = open(a, 301);
        bool loaded = view &&
                      check(elaris_ladybird_load(view.get(), (origin + "/privacy/cache").c_str()), "navigate") &&
                      pump_until(bridge, [&] { return events.titles[301].starts_with("cache:"); }, 5s);
        bool untouched = fs::is_empty(cache);
        view.reset();
        bool retired = close_session(a) && close_session(b);
        fs::remove_all(cache);
        fs::rename(moved, cache);
        if (control)
            return loaded && !untouched && retired;
        if (loaded || !untouched)
            std::cerr << "a session loaded or wrote into a replaced cache root\n";
        return !loaded && untouched && retired;
    }
    if (phase == "outside-clear") {
        // A session whose roots belong to another profile, outside the application's own, and named like A's. Its
        // probes and its clear must look at its own files, never at A's, which hold data this phase must not touch.
        namespace fs = std::filesystem;
        auto outside = fs::path(profile).parent_path() / "outside";
        for (auto directory : {outside, outside / "data", outside / "cache"}) {
            fs::create_directories(directory);
            fs::permissions(directory, fs::perms::owner_all, fs::perm_options::replace);
        }
        auto data = (outside / "data" / "Identity-1").string();
        auto cache = (outside / "cache" / "Identity-1").string();
        uint64_t c{};
        auto three = [&](std::string_view what, unsigned expected, bool seed) {
            if (!check(elaris_ladybird_open_session_at(bridge, data.c_str(), cache.c_str(), &c), what.data()))
                return false;
            char root[512]{};
            if (!check(elaris_ladybird_test_session_data_root(bridge, c, root, sizeof root), "session data root") ||
                data != root) {
                std::cerr << "a session of another profile reports " << root << " as its data root\n";
                return false;
            }
            auto view = open(c, 303);
            bool stored = view && elaris_ladybird_test_session_stores(view.get(), expected, seed);
            view.reset();
            return stored;
        };
        if (!three("open outside session", 2, true) ||
            !check(elaris_ladybird_test_session_database_intact(bridge, c), "outside database"))
            return false;
        // Negative control: A's root is not the outside root, though they share a name.
        char own[512]{};
        if (!check(elaris_ladybird_test_session_data_root(bridge, a, own, sizeof own), "A data root") ||
            std::string(own) == data || !std::string(own).starts_with(profile.string()))
            return false;
        int result{};
        if (!pump_until(
                bridge,
                [&] {
                    result = elaris_ladybird_test_clear_session(bridge, c, ClearCategory::SiteData);
                    return result != 1;
                },
                5s) ||
            !check(result, "clear outside session"))
            return false;
        // Cleared where it lives, and A, which shares its name, kept everything.
        if (!three("reopen outside session", 0, false))
            return false;
        auto one = open(a, 301);
        if (!one || !elaris_ladybird_test_session_stores(one.get(), 1, false)) {
            std::cerr << "clearing another profile's session changed this one's data\n";
            return false;
        }
        one.reset();
        return close_session(c) && close_session(a) && close_session(b);
    }
    if (phase == "proxy" || phase == "tls") {
        auto one = open(a, 301);
        auto two = open(b, 302);
        if (!load(one, 301, "alpha", phase == "proxy" ? "proxy:alpha" : "reused") ||
            !load(two, 302, "beta", phase == "proxy" ? "proxy:beta" : "reused"))
            return false;
        one.reset();
        two.reset();
        return close_session(a) && close_session(b);
    }
    auto finish_clear = [&](ClearCategory category) {
        bool site = category == ClearCategory::SiteData;
        auto marker = profile / "data" / "Identity-1" / (site ? "ClearSiteData.pending" : "ClearHttpCache.pending");
        auto blocker = marker / "commit-blocker";
        int result{};
        auto drain = [&] {
            return pump_until(
                bridge,
                [&] {
                    result = elaris_ladybird_test_clear_session(bridge, a, category);
                    return result != 1;
                },
                5s);
        };
        auto reopen = [&] {
            auto old = a;
            return check(elaris_ladybird_test_open_session(bridge, 1, &a), "reopen A") && old != a;
        };
        ElarisLadybirdView* rejected{};
        if (!std::filesystem::create_directory(blocker) || !drain() || result >= 0 ||
            std::string_view(elaris_ladybird_last_error()) !=
                (site ? "cannot commit site data clear" : "cannot commit HTTP cache clear") ||
            !reopen() || elaris_ladybird_session_view(bridge, a, 307, &rejected) == 0 || rejected ||
            !std::filesystem::remove(blocker))
            return fail("clear with a blocked commit");
        return (drain() && check(result, "retry clear") && !std::filesystem::exists(marker) && reopen()) ||
               fail("retried clear");
    };
    {
        auto two = open(b, 302);
        // A clear that cannot finish keeps its fence and says why, leaves B alone, and can be retried.
        auto obstructed = [&](ClearCategory category, auto plant, auto unplant, char const* expected, bool consumed,
                              bool fences) {
            bool site = category == ClearCategory::SiteData;
            auto marker = profile / "data" / "Identity-1" / (site ? "ClearSiteData.pending" : "ClearHttpCache.pending");
            int result{};
            auto drain = [&] {
                return pump_until(
                    bridge,
                    [&] {
                        result = elaris_ladybird_test_clear_session(bridge, a, category);
                        return result != 1;
                    },
                    5s);
            };
            ElarisLadybirdView* rejected{};
            bool failed =
                plant() && drain() && result < 0 && std::string_view(elaris_ladybird_last_error()) == expected;
            if (!failed)
                std::cerr << "obstructed clear: expected '" << expected << "' got '" << elaris_ladybird_last_error()
                          << "'\n";
            // The consumed session is gone, so reopening finds the surviving marker and stays fenced.
            if (failed && consumed) {
                auto old = a;
                failed = check(elaris_ladybird_test_open_session(bridge, 1, &a), "reopen fenced A") && old != a;
            }
            // Without a fence the clear refused before changing anything, so no marker may exist.
            bool fenced =
                failed && (fences ? std::filesystem::exists(marker) &&
                                        elaris_ladybird_session_view(bridge, a, 307, &rejected) != 0 && !rejected
                                  : !std::filesystem::exists(marker));
            bool unrelated = fenced && load(two, 302, "idb/beta", "owner:beta");
            unplant();
            bool retried = unrelated && drain() && result == 0 && !std::filesystem::exists(marker);
            if (!retried) {
                std::cerr << "obstructed clear '" << expected << "': failed=" << failed << " fenced=" << fenced
                          << " unrelated=" << unrelated << " result=" << result << " error='"
                          << elaris_ladybird_last_error() << "'\n";
                return false;
            }
            return check(elaris_ladybird_test_open_session(bridge, 1, &a), "reopen cleared A");
        };
        auto data_root = profile / "data" / "Identity-1";
        auto cache_root = profile / "cache" / "Identity-1";
        auto stray = data_root / "FileSystem" / "files" / "stray";
        auto linked = cache_root / "linked";
        auto original = cache_root / "original";
        if (phase == "clear") {
            // Run first: a failed clear leaves the identity fenced, which the next steps then retry.
            auto obstruct_all = [&] {
                return obstructed(
                           ClearCategory::SiteData, [&] { return std::ofstream(stray) << "x" ? true : false; },
                           [&] { std::filesystem::remove(stray); }, "file system contents clear incomplete", true,
                           true) &&
                       obstructed(
                           ClearCategory::HttpCache,
                           [&] {
                               std::ofstream(original) << "x";
                               std::error_code error;
                               std::filesystem::create_hard_link(original, linked, error);
                               return !error;
                           },
                           [&] {
                               std::filesystem::remove(linked);
                               std::filesystem::remove(original);
                           },
                           "cannot fence session", false, false);
            };
            if (!obstruct_all())
                return false;
        }
        if (phase == "clear" || phase == "interrupt" || phase == "resume") {
            ElarisLadybirdView* rejected{};
            if (phase != "resume") {
                auto active = open(a, 306);
                if (!load(active, 306, "idb/busy", "writing") ||
                    elaris_ladybird_test_clear_session(bridge, a, ClearCategory::SiteData) != 1)
                    return fail("start clearing a busy A");
            }
            if (elaris_ladybird_session_view(bridge, a, 307, &rejected) == 0 || rejected ||
                !load(two, 302, "idb/beta", "owner:beta"))
                return fail("fence A while it clears");
            if (phase == "interrupt")
                ::_exit(interrupted_after_fence); // B remains live. Bypass all host and bridge destructors.
            if (!finish_clear(ClearCategory::SiteData))
                return false;
        }
        auto one = open(a, 301);
        if (!one || !two || elaris_ladybird_close_session(bridge, a) == 0)
            return fail("refuse to close a session with open views");
        bool seed = phase == "seed";
        bool cleared = !seed && phase != "read";
        if (!elaris_ladybird_test_session_stores(one.get(), cleared ? 0 : 1, seed) ||
            !elaris_ladybird_test_session_stores(two.get(), 2, seed)) {
            std::cerr << "Partition or HSTS mismatch " << phase << '\n';
            return false;
        }
        if (!load(one, 301, seed ? "opfs/alpha" : "opfs/read", cleared ? "NotFoundError" : "owner:5:alpha") ||
            !load(two, 302, seed ? "opfs/beta" : "opfs/read", "owner:4:beta"))
            return false;
        if (seed) {
            if (!load(one, 301, "cache-storage/alpha", "stored:alpha") ||
                !load(two, 302, "cache-storage/beta", "stored:beta"))
                return false;
            // Route a delayed answer after the host tab was replaced in a different session.
            auto dialog_url = origin + "/privacy/dialog";
            auto ask = [&](View const& view) {
                events.dialogs.erase(309);
                return view && check(elaris_ladybird_load(view.get(), dialog_url.c_str()), "ask") &&
                       pump_until(bridge, [&] { return events.dialogs[309] != 0; }, 5s);
            };
            auto replaced = open(a, 309);
            if (!ask(replaced))
                return fail("dialog of A");
            auto stale = events.dialogs[309];
            replaced.reset();
            auto current = open(b, 309);
            if (!ask(current))
                return fail("dialog of B");
            auto fresh = events.dialogs[309];
            if (stale == fresh ||
                !check(elaris_ladybird_reply_to_dialog(current.get(), stale, 1, nullptr, 0), "stale answer") ||
                events.dialogs[309] != fresh ||
                !check(elaris_ladybird_reply_to_dialog(current.get(), fresh, 0, nullptr, 0), "fresh answer") ||
                !pump_until(bridge, [&] { return events.titles[309] == "declined"; }, 5s))
                return fail("route dialog answers");
            current.reset();
            auto permission_url = origin + "/privacy/permission";
            if (!check(elaris_ladybird_set_session_permission_defaults(bridge, a, "[]"), "A defaults") ||
                !check(elaris_ladybird_set_session_permission_defaults(bridge, b, "[]"), "B defaults") ||
                !check(elaris_ladybird_load(one.get(), permission_url.c_str()), "permission A") ||
                !check(elaris_ladybird_load(two.get(), permission_url.c_str()), "permission B") ||
                !pump_until(bridge, [&] { return events.prompts[301] && events.prompts[302]; }, 8s)) {
                std::cerr << "Missing permission requests " << events.prompts[301] << "/" << events.prompts[302] << " "
                          << events.titles[301] << "/" << events.titles[302] << '\n';
                return false;
            }
            auto first = events.prompts[301];
            auto second = events.prompts[302];
            int32_t accepted = -1;
            if (first == second ||
                !check(elaris_ladybird_reply_to_permission(two.get(), first, 1, &accepted), "wrong view") || accepted ||
                events.prompts[302] != second ||
                !check(elaris_ladybird_reply_to_permission(two.get(), second, 2, &accepted), "deny B") || !accepted ||
                !check(elaris_ladybird_reply_to_permission(one.get(), first, 1, &accepted), "allow A") || !accepted ||
                !pump_until(
                    bridge, [&] { return events.titles[301] == "allowed" && events.titles[302] == "error:1"; }, 8s)) {
                std::cerr << "Permission mismatch " << events.titles[301] << "/" << events.titles[302] << '\n';
                return false;
            }
            if (!load(one, 301, "normal", "empty:normal:normal") || !load(two, 302, "read", "empty:empty:empty") ||
                !load(two, 302, "private", "empty:private:private") || !load(one, 301, "idb/alpha", "owner:empty") ||
                !load(two, 302, "idb/beta", "owner:empty"))
                return false;
            if (!load(one, 301, "auth#explicit", "auth:200:alpha") || !load(two, 302, "auth", "auth:200:anonymous") ||
                !check(elaris_ladybird_load(two.get(), (origin + "/privacy/auth-challenge").c_str()), "challenge") ||
                !pump_until(
                    bridge, [&] { return events.authentication[302] != 0; }, 8s) ||
                events.authentication[301] ||
                !check(elaris_ladybird_reply_to_authentication(two.get(), events.authentication[302], nullptr, 0,
                                                               nullptr, 0),
                       "decline credentials") ||
                !pump_until(
                    bridge, [&] { return events.titles[302] == "auth:401:anonymous"; }, 8s) ||
                !load(one, 301, "connection", "socket:1:1") || !load(two, 302, "connection", "socket:2:2"))
                return fail("authentication and connections");
            if (!check(elaris_ladybird_resize(one.get(), 640, 480, 1), "size opener") ||
                !load(one, 301, "popup", "Open popup") ||
                !check(elaris_ladybird_set_focus(one.get(), 1), "focus opener") || !click_link(one.get()) ||
                !pump_until(bridge, [&] { return events.popups[301] != 0; }, 5s)) {
                std::cerr << "Popup did not open\n";
                return false;
            }
            ElarisLadybirdView* raw{};
            auto request = events.popups[301];
            if (!check(elaris_ladybird_adopt_popup(bridge, 302, request, 310, &raw), "wrong opener") || raw ||
                !check(elaris_ladybird_adopt_popup(bridge, 301, request, 310, &raw), "adopt A") || !raw)
                return fail("adopt popup in its own session");
            View adopted(raw, elaris_ladybird_destroy_view);
            if (!pump_until(bridge, [&] { return events.titles[310] == "normal:normal:normal"; }, 5s)) {
                std::cerr << "Popup identity " << events.titles[310] << '\n';
                return false;
            }
            auto sleep = [&](View& view) {
                events.discarded.erase(310);
                if (!check(elaris_ladybird_set_visible(view.get(), 0), "hide A") ||
                    !check(elaris_ladybird_discard(view.get(), 1, 1), "discard A") ||
                    !pump_until(bridge, [&] { return events.discarded.contains(310); }, 5s) || !events.discarded[310])
                    return false;
                view.reset();
                return true;
            };
            if (!sleep(adopted))
                return fail("discard A");
            auto wrong = open(b, 310);
            if (!wrong || elaris_ladybird_restore_discarded(wrong.get()) >= 0)
                return fail("refuse to restore a discard of A in B");
            wrong.reset();
            auto awake = open(a, 310);
            events.titles.erase(310);
            if (!awake || elaris_ladybird_restore_discarded(awake.get()) != 1 ||
                !pump_until(
                    bridge,
                    [&] { // Forced discard permits losing sessionStorage, never inheriting B's.
                        return events.titles[310] == "normal:normal:normal" ||
                               events.titles[310] == "normal:normal:empty";
                    },
                    5s) ||
                !sleep(awake))
                return fail("restore and discard A again");
            auto peer = open(a, 303);
            auto other = open(b, 304);
            if (!load(peer, 303, "read", "normal:normal:empty") || !load(other, 304, "read", "private:private:empty") ||
                !load(peer, 303, "idb/read", "owner:alpha") || !load(other, 304, "idb/read", "owner:beta") ||
                !load(one, 301, "channel/listen", "listening") || !load(two, 302, "channel/listen", "listening") ||
                !load(peer, 303, "channel/alpha", "sent") || !load(other, 304, "channel/beta", "sent"))
                return false;
            auto until = std::chrono::steady_clock::now() + 500ms;
            if (!pump_until(bridge, [&] { return std::chrono::steady_clock::now() >= until; }) ||
                events.titles[301] != "alpha" || events.titles[302] != "beta") {
                std::cerr << "persistent BroadcastChannel mismatch " << events.titles[301] << " / "
                          << events.titles[302] << '\n';
                return false;
            }
            if (!load(one, 301, "worker", "worker:1") || !load(peer, 303, "worker", "worker:2") ||
                !load(two, 302, "worker", "worker:1") || !load(other, 304, "worker", "worker:2"))
                return false;
            if (!load(one, 301, "cache", "cache:1") || !load(peer, 303, "cache", "cache:1") ||
                !load(two, 302, "cache", "cache:2") || !load(other, 304, "cache", "cache:2"))
                return false;
            if (!check(elaris_ladybird_load(one.get(), (origin + "/privacy/blob").c_str()), "create blob") ||
                !pump_until(bridge, [&] { return events.titles[301].starts_with("blob:"); }, 8s))
                return fail("create blob");
            auto route = "blob#" + events.titles[301];
            if (!load(peer, 303, route, "mine") || !load(other, 304, route, "blocked"))
                return false;
            if (!check(elaris_ladybird_load(one.get(), (origin + "/slow-attachment").c_str()), "start A") ||
                !pump_until(bridge, [&] { return !events.session_downloads[a].empty(); }, 8s))
                return fail("start download of A");
            // A paused partial may be older than the application's orphan sweep threshold.
            auto directory =
                std::filesystem::path(events.session_downloads[a].begin()->second.destination).parent_path();
            std::filesystem::path partial;
            for (auto const& entry : std::filesystem::directory_iterator(directory)) {
                if (entry.path().extension() == ".download")
                    partial = entry.path();
            }
            if (partial.empty() || directory != downloads_a) {
                std::cerr << "download of A: partial=" << !partial.empty()
                          << " own directory=" << (directory == downloads_a) << '\n';
                return false;
            }
            auto old_time = std::filesystem::file_time_type::clock::now() - 48h;
            std::filesystem::last_write_time(partial, old_time);
            auto unrelated = directory / "other.77.12345678-1234-1234-1234-123456789012.download";
            std::ofstream(unrelated) << "paused";
            std::filesystem::last_write_time(unrelated, old_time);
            if (!check(elaris_ladybird_load(two.get(), (origin + "/session-attachment").c_str()), "start B") ||
                !pump_until(bridge, [&] { return !events.session_downloads[b].empty(); }, 8s))
                return fail("start download of B");
            bool partial_kept = std::filesystem::exists(partial);
            bool unrelated_kept = std::filesystem::remove(unrelated);
            if (!partial_kept || !unrelated_kept) {
                std::cerr << "a download of B removed old partials: A kept=" << partial_kept
                          << " unrelated kept=" << unrelated_kept << '\n';
                return false;
            }
            auto& transfer_a = events.session_downloads[a].begin()->second;
            auto& transfer_b = events.session_downloads[b].begin()->second;
            if (transfer_a.id != transfer_b.id || transfer_a.url != origin + "/slow-attachment" ||
                transfer_b.url != origin + "/session-attachment" ||
                std::filesystem::path(transfer_b.destination).parent_path() != downloads_b ||
                elaris_ladybird_test_clear_session(bridge, a, ClearCategory::HttpCache) >= 0 ||
                elaris_ladybird_cancel_session_download(bridge, 0, transfer_a.id) == 0 ||
                !check(elaris_ladybird_cancel_session_download(bridge, a, transfer_a.id), "cancel A") ||
                !pump_until(
                    bridge,
                    [&] {
                        return transfer_a.status == ELARIS_LADYBIRD_DOWNLOAD_CANCELLED &&
                               transfer_b.status == ELARIS_LADYBIRD_DOWNLOAD_COMPLETED;
                    },
                    8s) ||
                !events.downloads.empty() || !events.private_downloads.empty() || std::filesystem::exists(partial) ||
                std::filesystem::exists(transfer_a.destination) || !std::filesystem::exists(transfer_b.destination)) {
                std::cerr << "Unexpected download ownership " << transfer_a.url << " " << transfer_a.status << " "
                          << transfer_b.url << " " << transfer_b.status << '\n';
                return false;
            }
            events.popups.erase(301);
            if (!load(one, 301, "popup", "Open popup") || !click_link(one.get()) ||
                !pump_until(
                    bridge, [&] { return events.popups[301] != 0; }, 5s) ||
                elaris_ladybird_test_clear_session(bridge, a, ClearCategory::HttpCache) != 1 ||
                elaris_ladybird_test_clear_session(bridge, a, ClearCategory::SiteData) >= 0 ||
                !check(elaris_ladybird_adopt_popup(bridge, 301, events.popups[301], 311, &raw), "expired popup") || raw)
                return fail("expire popup when A is cleared");
            one.reset();
            peer.reset();
            if (!load(two, 302, "cache", "cache:2") || !finish_clear(ClearCategory::HttpCache))
                return false;
            auto expired = open(a, 310);
            if (!expired || elaris_ladybird_restore_discarded(expired.get()) != 0)
                return fail("expire discard when A is cleared");
            one = open(a, 308);
            if (!load(one, 308, "cache", "cache:3") || !load(two, 302, "cache", "cache:2") ||
                !load(one, 308, "read", "normal:normal:empty") || !load(one, 308, "idb/read", "owner:alpha"))
                return false;
            uint64_t paused{};
            if (!check(elaris_ladybird_test_block_download_writes(bridge, b, true), "block download writes in B"))
                return false;
            if (!check(elaris_ladybird_load(two.get(), (origin + "/resumable").c_str()), "start resumable B") ||
                !pump_until(bridge,
                            [&] {
                                for (auto const& [id, item] : events.session_downloads[b])
                                    if (item.url == origin + "/resumable" && item.can_resume && item.bytes > 0)
                                        return true;
                                return false;
                            }) ||
                !check(elaris_ladybird_test_pause_transfer(two.get(), true, &paused), "pause B") ||
                !pump_until(bridge, [&] {
                    return events.session_downloads[b][paused].status == ELARIS_LADYBIRD_DOWNLOAD_PAUSED;
                }))
                return fail("pause resumable download of B");
            if (elaris_ladybird_test_clear_session(bridge, b, ClearCategory::SiteData) >= 0)
                return fail("paused transfer must block clearing B");
            other.reset();
            two.reset();
            if (elaris_ladybird_close_session(bridge, b) >= 0 ||
                std::string_view(elaris_ladybird_last_error()) != "session still owns downloads")
                return fail("refuse to close B without a saved transfer");
            if (!check(elaris_ladybird_test_block_download_writes(bridge, b, false), "allow download writes in B"))
                return false;
        } else {
            if (!load(one, 301, "permission", "allowed") || !load(two, 302, "permission", "error:1"))
                return false;
            if (!load(one, 301, "read", cleared ? "empty:empty:empty" : "normal:normal:empty") ||
                !load(two, 302, "read", "private:private:empty") ||
                !load(one, 301, "idb/read", cleared ? "owner:empty" : "owner:alpha") ||
                !load(two, 302, "idb/read", "owner:beta"))
                return false;
            if (phase == "resume" && !load(one, 301, "idb/alpha", "owner:empty"))
                return false;
            if (phase == "read") {
                uint64_t resumed{};
                if (elaris_ladybird_test_pause_transfer(one.get(), false, &resumed) == 0 ||
                    !check(elaris_ladybird_test_pause_transfer(two.get(), false, &resumed), "resume B after restart") ||
                    !pump_until(bridge, [&] {
                        return events.session_downloads[b][resumed].status == ELARIS_LADYBIRD_DOWNLOAD_COMPLETED;
                    }))
                    return fail("resume download of B after restart");
                std::ifstream saved(events.session_downloads[b][resumed].destination, std::ios::binary);
                std::string contents((std::istreambuf_iterator<char>(saved)), {});
                if (contents != std::string(8U * 1024U * 1024U, 'r') || !events.session_downloads[a].empty())
                    return fail("contents and owner of the resumed download");
                if (!load(one, 301, "cache", "cache:3") || !load(two, 302, "cache", "cache:2"))
                    return false;
                for (bool network : {false, true}) {
                    if (!load(one, 301, "redirect", "normal:normal:empty") ||
                        !load(two, 302, "redirect", "private:private:empty"))
                        return false;
                    auto other = elaris_ladybird_test_session_child(two.get(), network, false);
                    // Child registration precedes automatic history restoration. Do not race the
                    // restored document with a new navigation issued as soon as the PID changes.
                    if (!network)
                        events.titles.erase(301);
                    auto lost = elaris_ladybird_test_session_child(one.get(), network, true);
                    if (!other || !lost || other == lost ||
                        !pump_until(
                            bridge,
                            [&] {
                                auto current = elaris_ladybird_test_session_child(one.get(), network, false);
                                return current && current != lost &&
                                       (network || events.titles[301] == "normal:normal:empty");
                            },
                            10s) ||
                        elaris_ladybird_test_session_child(two.get(), network, false) != other) {
                        std::cerr << "Child replacement failed network=" << network << " lost=" << lost
                                  << " other=" << other << " restored title=" << events.titles[301] << '\n';
                        return false;
                    }
                    if (!load(two, 302, "network-worker", "network:private:beta") ||
                        !load(one, 301, "network-worker", "network:normal:alpha") ||
                        !load(one, 301, "read", "normal:normal:empty") || !load(one, 301, "idb/read", "owner:alpha") ||
                        !load(two, 302, "idb/read", "owner:beta"))
                        return false;
                }
            }
        }
    }
    ElarisLadybirdView* stale{};
    return (close_session(a) && elaris_ladybird_session_view(bridge, a, 305, &stale) != 0 && !stale &&
            close_session(b)) ||
           fail("retire both sessions");
}
