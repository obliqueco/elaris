#ifdef ELARIS_BUILD_SMOKE_TESTS
extern "C" int32_t elaris_ladybird_test_disable_extension_startup_fallback(ElarisLadybird* bridge) {
    if (!bridge || !on_owner_thread(bridge) || !s_application || s_application->host != bridge)
        return fail("invalid extension startup probe");
    auto& timer = s_application->extension_startup_timer;
    if (!timer || !timer->is_active())
        return fail("extension startup timer not armed");
    // The ready signal needs an active timer even if setup spans a timer tick.
    timer->set_single_shot(false);
    timer->on_timeout = nullptr;
    return 0;
}

extern "C" int32_t elaris_ladybird_test_create_private_view(ElarisLadybird* bridge, uint64_t view_id,
                                                            ElarisLadybirdView** out_view) {
    return elaris_ladybird_create_private_view(bridge, view_id, out_view);
}

extern "C" int32_t elaris_ladybird_test_open_session(ElarisLadybird* bridge, uint64_t key, uint64_t* id) {
    if (!bridge || !on_owner_thread(bridge) || !id || !key)
        return fail("invalid session request");
    auto const& paths = WebView::Application::profile().paths();
    auto name = AK::ByteString::formatted("Identity-{}", key);
    auto data = AK::LexicalPath::join(paths.data, name).string();
    auto cache = AK::LexicalPath::join(paths.cache, name).string();
    return open_persistent_session(bridge, data, cache, id);
}

// Exercise the real stores without installing a trusted TLS certificate on the host.
extern "C" bool elaris_ladybird_test_session_stores(ElarisLadybirdView* handle, unsigned value, bool seed) {
    if (!handle || !on_owner_thread(handle->bridge) || value > 2 || (seed && !value))
        return false;
    auto& session = handle->view->session();
    if (!handle->bridge->sessions.contains(session.id()) || session.retired())
        return false;
    auto url = URL::Parser::basic_parse("https://widget.example/"sv).release_value();
    auto context = [](StringView top) {
        return Optional<HTTP::Cookie::PartitionContext>{{Utf16String::from_utf8(top), false}};
    };
    auto partition = context("https://first.example"sv);
    auto other = context("https://second.example"sv);
    auto& jar = *session.cookie_jar;
    auto& hsts = *session.hsts_store;
    auto source = HTTP::Cookie::Source::Http;
    auto same_site = HTTP::Cookie::SameSiteContext::same_site();
    if (seed) {
        HTTP::Cookie::ParsedCookie cookie{
            .name = "embedded"_string,
            .value = value == 1 ? "alpha"_string : "beta"_string,
            .expiry_time_from_max_age_attribute = UnixDateTime::now() + AK::Duration::from_seconds(3600),
            .path = "/"_string,
            .secure_attribute_present = true,
        };
        jar.set_cookie(url, cookie, source, partition, same_site);
        hsts.store_policy("widget.example"_string,
                          {.max_age = AK::Duration::from_seconds(3600), .include_sub_domains = value == 1});
    }
    auto expected = !value ? String{} : value == 1 ? "embedded=alpha"_string : "embedded=beta"_string;
    return jar.get_cookie(url, source, partition, same_site) == expected &&
           jar.get_cookie(url, source, other, same_site).is_empty() &&
           hsts.is_known_hsts_host("widget.example"sv) == (value != 0) &&
           hsts.is_known_hsts_host("child.widget.example"sv) == (value == 1);
}

extern "C" int32_t elaris_ladybird_test_pause_transfer(ElarisLadybirdView* handle, bool pause, uint64_t* id) {
    if (!handle || !id || !on_owner_thread(handle->bridge))
        return fail("invalid transfer probe");
    auto& session = handle->view->session();
    if (session.retired() || !handle->bridge->sessions.contains(session.id()) ||
        handle->bridge->clearing.contains(session.id()))
        return fail("inactive transfer session");
    auto& downloader = session.file_downloader();
    using Status = WebView::FileDownloader::DownloadStatus;
    for (auto const& item : downloader.downloads()) {
        if (!item.can_resume || item.status != (pause ? Status::InProgress : Status::Paused))
            continue;
        *id = item.id;
        if (pause)
            downloader.pause_download(*id);
        else
            downloader.resume_download(*id);
        return succeed();
    }
    return fail("no matching resumable transfer");
}

// Only inspect closed stores.
static bool store_query_returns(std::filesystem::path const& path, char const* query, int expected) {
    sqlite3* db{};
    int rc = sqlite3_open_v2(path.string().c_str(), &db, SQLITE_OPEN_READONLY, nullptr);
    sqlite3_stmt* statement{};
    bool matches = rc == SQLITE_OK && sqlite3_prepare_v2(db, query, -1, &statement, nullptr) == SQLITE_OK &&
                   sqlite3_step(statement) == expected;
    sqlite3_finalize(statement);
    sqlite3_close(db);
    return matches;
}

// A query error or a surviving row leaves the identity fenced.
static bool empty_store(std::filesystem::path const& path, char const* query) {
    return store_query_returns(path, query, SQLITE_DONE);
}

extern "C" bool elaris_ladybird_test_only_saved_download(char const* database, uint64_t id) {
    auto sql = "SELECT 1 FROM Downloads JOIN DownloadRequestContexts USING (id, url, temporary_destination) "
               "WHERE (SELECT count(*) FROM Downloads) = 1 AND id = " +
               std::to_string(id);
    return store_query_returns(database, sql.c_str(), SQLITE_ROW);
}

// Where the session's own data lives: the root it was opened in, which belongs to its profile and is not the
// application's. A probe must never look at the default profile's directory in its place.
static std::filesystem::path session_data_root(ElarisLadybird* bridge, uint64_t id) {
    return bridge->roots.at(id)->data.path();
}

extern "C" int32_t elaris_ladybird_test_session_data_root(ElarisLadybird* bridge, uint64_t id, char* out,
                                                          size_t capacity) {
    if (!bridge || !on_owner_thread(bridge) || !out || !bridge->sessions.contains(id) || !bridge->roots.contains(id))
        return fail("unknown session");
    auto path = session_data_root(bridge, id).string();
    if (path.size() + 1 > capacity)
        return fail("path does not fit");
    std::memcpy(out, path.c_str(), path.size() + 1);
    return succeed();
}

// Ends the process in the middle of a write transaction on the session's own database: an open transaction whose
// pages no longer fit the page cache, so some of them are already in the journal or log, and no commit. Nothing runs
// after it, which is what a crash or power cut leaves behind. Never returns.
extern "C" int32_t elaris_ladybird_test_crash_in_session_write(ElarisLadybird* bridge, uint64_t id, int exit_code) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto path = session_data_root(bridge, id) / "Ladybird.db";
    sqlite3* db{};
    if (sqlite3_open_v2(path.string().c_str(), &db, SQLITE_OPEN_READWRITE, nullptr) != SQLITE_OK)
        return fail("cannot open the session database");
    sqlite3_busy_timeout(db, 2000);
    bool started =
        sqlite3_exec(db, "PRAGMA cache_size=8", nullptr, nullptr, nullptr) == SQLITE_OK &&
        sqlite3_exec(db, "BEGIN IMMEDIATE", nullptr, nullptr, nullptr) == SQLITE_OK &&
        sqlite3_exec(db, "CREATE TABLE elaris_crash_probe (value BLOB)", nullptr, nullptr, nullptr) == SQLITE_OK;
    for (int row = 0; started && row < 4096; ++row)
        started = sqlite3_exec(db, "INSERT INTO elaris_crash_probe VALUES (zeroblob(4096))", nullptr, nullptr,
                               nullptr) == SQLITE_OK;
    if (!started)
        return fail("cannot start the interrupted write");
    ::_exit(exit_code);
}

// Fail the second upsert so the transaction must also roll back the download row.
extern "C" int32_t elaris_ladybird_test_block_download_writes(ElarisLadybird* bridge, uint64_t id, bool block,
                                                              uint64_t only) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto path = session_data_root(bridge, id) / "Ladybird.db";
    auto filter = only == UINT64_MAX ? "" : "WHEN NEW.id = " + std::to_string(only) + " ";
    auto sql = block ? "CREATE TRIGGER reject_download BEFORE INSERT ON DownloadRequestContexts " + filter +
                           "BEGIN SELECT RAISE(ABORT, 'blocked download write'); END"
                     : "DROP TRIGGER reject_download";
    sqlite3* db{};
    bool ok = sqlite3_open_v2(path.string().c_str(), &db, SQLITE_OPEN_READWRITE, nullptr) == SQLITE_OK &&
              sqlite3_exec(db, sql.c_str(), nullptr, nullptr, nullptr) == SQLITE_OK;
    sqlite3_close(db);
    return ok ? succeed() : fail("cannot change the download write probe");
}

// Whether the session's database opens, passes SQLite's integrity check and shows nothing of an interrupted write.
extern "C" int32_t elaris_ladybird_test_session_database_intact(ElarisLadybird* bridge, uint64_t id) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto path = session_data_root(bridge, id) / "Ladybird.db";
    sqlite3* db{};
    if (sqlite3_open_v2(path.string().c_str(), &db, SQLITE_OPEN_READONLY, nullptr) != SQLITE_OK) {
        sqlite3_close(db);
        return fail("cannot open the session database");
    }
    auto text = [&](char const* query) {
        sqlite3_stmt* statement{};
        std::string value = "<error>";
        if (sqlite3_prepare_v2(db, query, -1, &statement, nullptr) == SQLITE_OK &&
            sqlite3_step(statement) == SQLITE_ROW) {
            auto const* column = sqlite3_column_text(statement, 0);
            value = column ? reinterpret_cast<char const*>(column) : "";
        }
        sqlite3_finalize(statement);
        return value;
    };
    bool intact = text("PRAGMA integrity_check") == "ok" &&
                  text("SELECT count(*) FROM sqlite_master WHERE name = 'elaris_crash_probe'") == "0";
    sqlite3_close(db);
    return intact ? succeed() : fail("session database is damaged or kept an interrupted write");
}

// Pending (1) requires the caller to drop this identity's views and pump. Completion consumes the ID.
extern "C" int32_t elaris_ladybird_test_clear_session(ElarisLadybird* bridge, uint64_t id, ClearCategory category) {
    namespace fs = std::filesystem;
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto& session = *bridge->sessions.at(id);
    if (category != ClearCategory::HttpCache && category != ClearCategory::SiteData)
        return fail("unknown clear category");
    if (session.file_downloader().blocks_session_operation(WebView::FileDownloader::SessionOperation::Clear))
        return fail("clear blocked by downloads");
    auto& roots = *bridge->roots.at(id);
    if (!bridge->clearing.contains(id)) {
        auto root = roots.data.path();
        auto marker = clear_marker(root, category);
        if (session.retired() || !roots.valid() || !roots.data.create_marker(marker))
            return fail("cannot fence session");
        bridge->clearing.emplace(id, ElarisLadybird::PendingClear{marker, category});
    }
    auto& pending = bridge->clearing.at(id);
    if (pending.category != category)
        return fail("another category is pending");
    for (auto* handle : bridge->views) {
        if (handle->view->session().id() == id)
            return 1;
    }
    if (!session.retired()) {
        s_application->unload_extension_copies_of(session);
        pending.children = network_children(session);
        WebView::Application::request_server_manager().retire_session(session);
        stop_retired_request_servers(pending.children);
        forget_retired_tabs();
    }
    if (children_running(pending.children) || session.ref_count() != 1)
        return 1;
    if (!roots.valid())
        return fail("session root changed during clear");
    if (category == ClearCategory::SiteData &&
        !session.clear_site_data_since(UnixDateTime::from_seconds_since_epoch(0)))
        return fail("site database clear incomplete");
    bridge->session_downloads.erase(id);
    bridge->sessions.erase(id);
    auto marker = pending.marker;
    bridge->clearing.erase(id);
    auto ownership = bridge->roots.extract(id);
    if (category == ClearCategory::HttpCache) {
        if (!roots.data.valid() || !roots.cache.clear_cache())
            return fail("HTTP cache clear incomplete");
        if (!roots.valid() || !roots.data.remove_marker(marker))
            return fail("cannot commit HTTP cache clear");
        return succeed();
    }
    auto root = marker.parent_path();
    if (!roots.valid() ||
        !empty_store(root / "Ladybird.db",
                     "SELECT 1 FROM Cookies UNION ALL SELECT 1 FROM WebStorage "
                     "UNION ALL SELECT 1 FROM HSTSPolicies UNION ALL SELECT 1 FROM IndexedDBDatabases "
                     "UNION ALL SELECT 1 FROM IndexedDBRecords LIMIT 1"))
        return fail("site database clear incomplete");
    if (!empty_store(root / "FileSystem/Index.db", "SELECT 1 FROM FileSystemEntries LIMIT 1"))
        return fail("file system index clear incomplete");
    std::error_code ec;
    if (!fs::is_empty(root / "FileSystem/files", ec) || ec)
        return fail("file system contents clear incomplete");
    if (!roots.valid() || !roots.data.remove_marker(marker))
        return fail("cannot commit site data clear");
    return succeed();
}

extern "C" int32_t elaris_ladybird_test_drop_storage_guard(ElarisLadybird* bridge, uint64_t id) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    bridge->sessions.at(id)->storage_guard = {};
    return succeed();
}

// Whether blocking is on for this view's session, and how many sites it is off for, as its pages were last told.
extern "C" int32_t elaris_ladybird_test_view_content_blocking(ElarisLadybirdView* handle, int32_t* enabled,
                                                              uint64_t* sites) {
    if (!handle || !enabled || !sites || !on_owner_thread(handle->bridge))
        return fail("invalid content blocking probe");
    auto& session = handle->view->session();
    *enabled = WebView::Application::the().content_blocking_enabled_for(session);
    *sites = session.content_blocking_policy.has_value() ? session.content_blocking_policy->disabled_sites.size() : 0;
    return succeed();
}

// What this view's session does with a permission prompt for a site: whether its policy blocks the permission, and
// the site's own decision (0 none, 1 allow, 2 block).
extern "C" int32_t elaris_ladybird_test_view_permission(ElarisLadybirdView* handle, char const* site, char const* key,
                                                        int32_t* blocked, int32_t* decision) {
    if (!handle || !site || !key || !blocked || !decision || !on_owner_thread(handle->bridge))
        return fail("invalid permission probe");
    auto name = permission_name(AK::StringView{key, strlen(key)});
    auto url = URL::Parser::basic_parse(AK::StringView{site, strlen(site)});
    if (!name.has_value() || !url.has_value())
        return fail("invalid permission probe");
    auto& session = handle->view->session();
    *blocked = blocked_by_policy(*handle->bridge, session, *name);
    auto found = session.permission_manager->site_permission(*name, url->origin()).decision;
    *decision = found == WebView::PermissionDecision::Allow ? 1 : found == WebView::PermissionDecision::Block ? 2 : 0;
    return succeed();
}

// The force-dark setting this view's pages were last given, as the page sees it.
extern "C" int32_t elaris_ladybird_test_view_force_dark(ElarisLadybirdView* handle, int32_t* enabled,
                                                        uint64_t* overrides) {
    if (!handle || !enabled || !overrides || !on_owner_thread(handle->bridge))
        return fail("invalid force-dark probe");
    *enabled = handle->view->force_dark_enabled();
    *overrides = handle->view->force_dark_override_count();
    return succeed();
}

extern "C" int32_t elaris_ladybird_test_reset_private_session(ElarisLadybird* bridge) {
    auto deadline = MonotonicTime::now() + AK::Duration::from_seconds(5);
    int32_t result;
    while ((result = elaris_ladybird_reset_private_session(bridge)) == 1) {
        if (MonotonicTime::now() >= deadline || elaris_ladybird_wait(bridge, 4000) < 0)
            return fail("private retirement did not drain");
    }
    return result;
}

extern "C" int32_t elaris_ladybird_test_start_private_download(ElarisLadybirdView* view, char const* url,
                                                               char const* filename) {
    if (!view || !url || !filename || !on_owner_thread(view->bridge) ||
        view->view->is_private() != WebView::IsPrivate::Yes)
        return fail("private download probe requires a private view");
    auto parsed = URL::Parser::basic_parse(AK::StringView(url, std::char_traits<char>::length(url)));
    if (!parsed.has_value())
        return fail("invalid test URL");
    auto destination = view->view->session().default_path_for_downloaded_file(filename);
    if (destination.is_error())
        return fail("could not create private download destination");
    s_application->file_downloader().download_file(WebView::IsPrivate::Yes, *parsed, destination.release_value(),
                                                   WebView::FileDownloader::MayReplaceDestination::No);
    return succeed();
}

// Only exercise the secondary session's own child. The test supplies neither a PID nor a session ID.
extern "C" uint64_t elaris_ladybird_test_session_child(ElarisLadybirdView* handle, bool network, bool terminate) {
    if (!handle || !on_owner_thread(handle->bridge))
        return 0;
    auto& session = handle->view->session();
    if (!handle->bridge->sessions.contains(session.id()) || session.retired())
        return 0;
    uint64_t child = 0;
    WebView::Application::process_manager().for_each_process([&](WebView::Process& process) {
        if (child || process.pid() <= 1)
            return;
        if (!network && process.type() == WebView::ProcessType::WebContent) {
            auto client = process.client<WebView::WebContentClient>();
            if (client && &client->session() == &session && client->is_open() &&
                &handle->view->page().client() == client.ptr())
                child = process.child_id();
        } else if (network && process.type() == WebView::ProcessType::RequestServer) {
            auto client = process.client<Requests::RequestControlClient>();
            if (!client || !client->is_open())
                return;
            WebView::Application::request_server_manager().for_each_instance([&](auto& instance) {
                if (instance.session() == &session && instance.site().has_value() &&
                    &instance.control_client() == client.ptr())
                    child = process.child_id();
                return IterationDecision::Continue;
            });
        }
    });
    if (child && terminate &&
        WebView::Application::process_manager()
            .terminate_child(child, Core::Process::TerminationMode::Forceful)
            .is_error())
        return 0;
    return child;
}

extern "C" uint64_t elaris_ladybird_test_private_request_servers(ElarisLadybird* bridge) {
    if (!bridge || !s_application || !on_owner_thread(bridge))
        return 0;
    uint64_t count = 0;
    WebView::Application::request_server_manager().for_each_instance([&](auto& instance) {
        if (instance.session() && instance.session()->is_private() == WebView::IsPrivate::Yes)
            ++count;
        return IterationDecision::Continue;
    });
    return count;
}
#endif
