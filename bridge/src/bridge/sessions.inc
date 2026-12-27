static std::set<uint64_t> network_children(WebView::BrowsingSession& session) {
    std::set<uint64_t> children;
    // Retiring disconnects IPC before the child necessarily closes its cache files.
    WebView::Application::process_manager().for_each_process([&](WebView::Process& process) {
        if (process.type() != WebView::ProcessType::RequestServer)
            return;
        auto client = process.client<Requests::RequestControlClient>();
        WebView::Application::request_server_manager().for_each_instance([&](auto& instance) {
            if (&instance.session() == &session && &instance.control_client() == client.ptr())
                children.insert(process.child_id());
            return IterationDecision::Continue;
        });
    });
    return children;
}

static bool children_running(std::set<uint64_t> const& children) {
    bool running = false;
    WebView::Application::process_manager().for_each_process(
        [&](WebView::Process& process) { running |= children.contains(process.child_id()); });
    return running;
}

static void stop_retired_request_servers(std::set<uint64_t> const& children) {
    auto& manager = WebView::Application::process_manager();
    for (auto child : children)
        (void)manager.terminate_child(child, Core::Process::TerminationMode::Graceful);
}

static std::filesystem::path private_downloads_root() {
    return std::filesystem::path(WebView::Application::profile().paths().cache.characters()) / "PrivateDownloads";
}

// Gives the live private generation a directory for partial downloads, or fails closed.
static bool open_private_downloads(ElarisLadybird& bridge) {
    if (bridge.private_downloads)
        return true;
    auto downloads = std::make_unique<Elaris::PrivateDownloads>();
    if (!downloads->create(private_downloads_root()))
        return false;
    s_application->file_downloader().set_private_temporary_directory(downloads->path().c_str());
    bridge.private_downloads = std::move(downloads);
    return true;
}

static bool close_private_downloads(ElarisLadybird& bridge) {
    if (bridge.private_downloads && !bridge.private_downloads->remove(private_downloads_root()))
        return false;
    s_application->file_downloader().set_private_temporary_directory({});
    bridge.private_downloads.reset();
    return true;
}

static int32_t create_private_view(ElarisLadybird* bridge, uint64_t view_id, ElarisLadybirdView** out_view,
                                   bool default_profile) {
    if (!bridge || !on_owner_thread(bridge) || !s_application)
        return fail("view creation requires a live engine on the owner thread");
    if (out_view)
        *out_view = nullptr;
    if (bridge->resetting_private)
        return fail("previous private session is still draining");
    if (!open_private_downloads(*bridge))
        return fail("cannot create the private download directory");
    auto session = WebView::Application::session_for_new_view(WebView::IsPrivate::Yes);
    if (bridge->private_generation && session->private_extensions_enabled != default_profile)
        return fail("private session belongs to another profile");
    session->private_extensions_enabled = default_profile;
    bridge->private_generation = session->make_weak_ptr();
    if (!default_profile && !session->choose_download_path)
        save_downloads_in(*session, {});
    return create_view(bridge, view_id, *session, out_view);
}

extern "C" int32_t elaris_ladybird_create_private_view(ElarisLadybird* bridge, uint64_t view_id,
                                                       ElarisLadybirdView** out_view) {
    return create_private_view(bridge, view_id, out_view, false);
}

extern "C" int32_t elaris_ladybird_create_default_private_view(ElarisLadybird* bridge, uint64_t view_id,
                                                               ElarisLadybirdView** out_view) {
    return create_private_view(bridge, view_id, out_view, true);
}

extern "C" int32_t elaris_ladybird_reset_private_session(ElarisLadybird* bridge) {
    if (!bridge || !s_application || !on_owner_thread(bridge))
        return fail("private session reset requires the bridge owner thread");
    for (auto const* handle : bridge->views) {
        if (handle->view->is_private() == WebView::IsPrivate::Yes)
            return fail("close all private views before resetting the session");
    }
    if (!bridge->resetting_private) {
        bridge->resetting_private = true;
        if (auto session = bridge->private_generation.strong_ref())
            bridge->retiring_private_children = network_children(*session);
        s_application->reset_private_browsing_session();
        stop_retired_request_servers(bridge->retiring_private_children);
        forget_retired_tabs();
        bridge->private_force_dark_overrides.clear();
        bridge->private_blocked.reset();
        return 1;
    }
    if (bridge->private_generation || children_running(bridge->retiring_private_children))
        return 1;
    // Every private download was cancelled with the generation. A leftover file keeps the reset open.
    if (!close_private_downloads(*bridge))
        return fail("cannot remove the private download directory");
    bridge->retiring_private_children.clear();
    bridge->resetting_private = false;
    return succeed();
}

static std::filesystem::path clear_marker(std::filesystem::path const& root, ClearCategory category) {
    return root / (category == ClearCategory::SiteData ? "ClearSiteData.pending" : "ClearHttpCache.pending");
}

static int32_t open_persistent_session(ElarisLadybird* bridge, AK::ByteString const& data, AK::ByteString const& cache,
                                       uint64_t* id, bool restore_session_cookies = false) {
    for (auto const& item : bridge->sessions) {
        if (item.second->cache_root() == cache)
            return fail("session root is already active");
    }
    auto roots = std::make_unique<Elaris::SessionRoots>();
    if (!roots->data.acquire(data.characters()) || !roots->cache.acquire(cache.characters()))
        return fail("unsafe or busy session root");
    std::optional<ElarisLadybird::PendingClear> pending;
    for (auto category : {ClearCategory::SiteData, ClearCategory::HttpCache}) {
        auto marker = clear_marker(data.characters(), category);
        struct stat info{};
        if (!::fstatat(roots->data.fd(), marker.filename().c_str(), &info, AT_SYMLINK_NOFOLLOW)) {
            if (pending || !S_ISDIR(info.st_mode))
                return fail("invalid clear marker");
            pending.emplace(marker, category);
        } else if (errno != ENOENT)
            return fail("cannot inspect clear marker");
    }
    auto result = WebView::BrowsingSession::create_persistent(data, cache, restore_session_cookies);
    if (result.is_error() || !roots->valid())
        return fail("cannot open session stores");
    auto session = result.release_value();
    WebView::Application::the().observe_session_permissions(*session);
    *id = session->id();
    // Network children reopen the cache by path, so none may start once the roots are replaced.
    session->storage_guard = [bridge, key = *id] {
        auto roots = bridge->roots.find(key);
        return roots != bridge->roots.end() && roots->second->valid();
    };
    save_downloads_in(*session, {});
    bridge->roots.emplace(*id, std::move(roots));
    bridge->sessions.emplace(*id, AK::move(session));
    // Never the engine's own force-dark setting, which belongs to another profile.
    bridge->session_force_dark[*id] = {};
    if (pending)
        bridge->clearing.emplace(*id, std::move(*pending));
    bridge->session_downloads.emplace(
        *id, std::make_unique<ElarisDownloadObserver>(*bridge, bridge->sessions.at(*id)->file_downloader(), *id));
    return succeed();
}

// A profile owns its own directories, so the host names both roots. The same trust rules apply:
// every ancestor must belong to this user, and a root that is busy or replaced is refused.
extern "C" int32_t elaris_ladybird_open_session_at(ElarisLadybird* bridge, char const* data, char const* cache,
                                                   uint64_t* id) {
    return elaris_ladybird_open_session_with_cookies(bridge, data, cache, 0, id);
}

extern "C" int32_t elaris_ladybird_open_session_with_cookies(ElarisLadybird* bridge, char const* data,
                                                             char const* cache, int32_t restore_session_cookies,
                                                             uint64_t* id) {
    if (!bridge || !on_owner_thread(bridge) || !id || !data || !cache || data[0] != '/' || cache[0] != '/')
        return fail("invalid session request");
    return open_persistent_session(bridge, AK::ByteString(data), AK::ByteString(cache), id,
                                   restore_session_cookies != 0);
}

extern "C" int32_t elaris_ladybird_session_view(ElarisLadybird* bridge, uint64_t id, uint64_t tab,
                                                ElarisLadybirdView** out) {
    if (out)
        *out = nullptr;
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    return create_view(bridge, tab, *bridge->sessions.at(id), out);
}

extern "C" int32_t elaris_ladybird_cancel_session_download(ElarisLadybird* bridge, uint64_t session_id,
                                                           uint64_t download_id) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(session_id))
        return fail("unknown download session");
    auto& session = *bridge->sessions.at(session_id);
    if (session.retired() || !session.file_downloader().download(download_id).has_value())
        return fail("unknown download");
    session.file_downloader().cancel_download(download_id);
    return succeed();
}

// The session a host-started download runs in: open, not retired, and not waiting on a clear.
static WebView::BrowsingSession* active_download_session(ElarisLadybird* bridge, uint64_t id) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id) || bridge->clearing.contains(id))
        return nullptr;
    auto& session = *bridge->sessions.at(id);
    return session.retired() ? nullptr : &session;
}

static bool http_url(char const* input, URL::URL& out) {
    if (!input)
        return false;
    auto parsed = URL::Parser::basic_parse(AK::StringView(input, std::char_traits<char>::length(input)));
    if (!parsed.has_value() || !parsed->scheme().is_one_of("http"sv, "https"sv))
        return false;
    out = parsed.release_value();
    return true;
}

static int32_t set_download_directory_of(WebView::BrowsingSession& session, char const* path) {
    if (path && path[0] != '/')
        return fail("download directory must be an absolute path");
    save_downloads_in(session, path ? AK::LexicalPath{AK::ByteString{path}}.string() : AK::ByteString{});
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_session_download_directory(ElarisLadybird* bridge, uint64_t session_id,
                                                                  char const* path) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(session_id))
        return fail("unknown download session");
    return set_download_directory_of(*bridge->sessions.at(session_id), path);
}

extern "C" int32_t elaris_ladybird_set_private_download_directory(ElarisLadybird* bridge, char const* path) {
    if (!bridge || !on_owner_thread(bridge))
        return fail("download directory must be set on the initialization thread");
    auto session = bridge->private_generation.strong_ref();
    if (!session || session->private_extensions_enabled)
        return fail("no private session has a download directory of its own");
    return set_download_directory_of(*session, path);
}

// A transfer in this session's own network state and downloader, so its cookies and its record stay with the
// session.
extern "C" int32_t elaris_ladybird_session_start_download(ElarisLadybird* bridge, uint64_t session_id,
                                                          char const* input_url, char const* suggested_filename,
                                                          uint64_t* out_download_id) {
    if (out_download_id)
        *out_download_id = 0;
    auto* session = active_download_session(bridge, session_id);
    URL::URL url{};
    if (!session || !out_download_id || !http_url(input_url, url))
        return fail("invalid session download request");
    auto filename = suggested_filename && suggested_filename[0] ? AK::ByteString{suggested_filename} : url.basename();
    if (filename.is_empty())
        filename = AK::ByteString{"download"};
    auto destination = session->default_path_for_downloaded_file(filename);
    if (destination.is_error())
        return fail("could not select a destination for the download");
    *out_download_id = session->file_downloader().download_file(
        WebView::IsPrivate::No, url, destination.release_value(), WebView::FileDownloader::MayReplaceDestination::No);
    return succeed();
}

extern "C" int32_t elaris_ladybird_session_start_download_to(ElarisLadybird* bridge, uint64_t session_id,
                                                             char const* input_url, char const* destination,
                                                             uint64_t* out_download_id) {
    if (out_download_id)
        *out_download_id = 0;
    auto* session = active_download_session(bridge, session_id);
    URL::URL url{};
    if (!session || !out_download_id || !destination || !destination[0] || !http_url(input_url, url))
        return fail("invalid session download request");
    AK::LexicalPath path{destination};
    if (!valid_download_destination(path))
        return fail("the chosen download destination is unavailable");
    *out_download_id = session->file_downloader().download_file(WebView::IsPrivate::No, url, AK::move(path),
                                                                WebView::FileDownloader::MayReplaceDestination::No);
    return succeed();
}

extern "C" int32_t elaris_ladybird_pause_session_download(ElarisLadybird* bridge, uint64_t session_id,
                                                          uint64_t download_id, int32_t pause) {
    auto* session = active_download_session(bridge, session_id);
    if (!session || !session->file_downloader().download(download_id).has_value())
        return fail("unknown download");
    if (pause)
        session->file_downloader().pause_download(download_id);
    else
        session->file_downloader().resume_download(download_id);
    return succeed();
}

static void report_search_suggestions(ElarisLadybird const& bridge, uint64_t request_id, std::string const& body) {
    if (!bridge.callback)
        return;
    ElarisLadybirdEvent event{};
    event.kind = ELARIS_LADYBIRD_SEARCH_SUGGESTIONS;
    event.request_id = request_id;
    event.text = body.c_str();
    bridge.callback(bridge.context, &event);
}

extern "C" int32_t elaris_ladybird_fetch_search_suggestions(ElarisLadybird* bridge, uint64_t session_id,
                                                            char const* input_url, uint64_t request_id) {
    if (!bridge || !on_owner_thread(bridge) || bridge->suggestion_fetches.contains(request_id))
        return fail("invalid search suggestions request");
    auto* session = session_id ? active_download_session(bridge, session_id) : &WebView::Application::default_session();
    URL::URL url{};
    if (!session || !http_url(input_url, url))
        return fail("invalid search suggestions request");
    auto instance = WebView::Application::request_server_manager().browser_instance(*session);
    if (instance.is_error() || !instance.value()->ui_client().is_open())
        return fail("the network service is unavailable");
    auto headers = HTTP::HeaderList::create();
    headers->set({"User-Agent"sv, Web::default_user_agent});
    auto request =
        instance.value()->ui_client().start_request("GET"sv, url, HTTP::Cookie::SameSiteContext::same_site(), *headers,
                                                    {}, HTTP::CacheMode::NoStore, HTTP::Cookie::IncludeCredentials::No);
    if (!request)
        return fail("could not request search suggestions");
    request->set_buffered_request_finished_callback(
        [bridge, request_id](u64, Requests::RequestTimingInfo const&,
                             Optional<Requests::NetworkError> const& network_error, HTTP::HeaderList const&,
                             Optional<u32> response_code, Optional<String> const&, Requests::CacheState,
                             Core::ImmutableBytes payload) {
            auto fetch = bridge->suggestion_fetches.find(request_id);
            if (fetch == bridge->suggestion_fetches.end())
                return;
            // A request cannot be destroyed inside its own callback.
            Core::deferred_invoke([request = fetch->second.request] {});
            bridge->suggestion_fetches.erase(fetch);
            // An answer is about a kilobyte. Anything far larger is not one.
            constexpr size_t maximum_size = 64 * KiB;
            auto bytes = payload.bytes();
            std::string body;
            if (!network_error.has_value() && response_code == 200u && bytes.size() <= maximum_size)
                body.assign(reinterpret_cast<char const*>(bytes.data()), bytes.size());
            report_search_suggestions(*bridge, request_id, body);
        });
    bridge->suggestion_fetches.emplace(
        request_id, ElarisLadybird::SuggestionFetch{.session = session_id, .request = request.release_nonnull()});
    return succeed();
}

// Stops the requests that match. They report nothing.
template <typename Matches> static void stop_search_suggestions(ElarisLadybird& bridge, Matches const& matches) {
    auto& fetches = bridge.suggestion_fetches;
    for (auto fetch = fetches.begin(); fetch != fetches.end();) {
        if (!matches(fetch->first, fetch->second)) {
            ++fetch;
            continue;
        }
        auto request = fetch->second.request;
        fetch = fetches.erase(fetch);
        request->stop();
    }
}

extern "C" void elaris_ladybird_cancel_search_suggestions(ElarisLadybird* bridge, uint64_t request_id) {
    if (bridge && on_owner_thread(bridge))
        stop_search_suggestions(*bridge, [&](uint64_t id, auto const&) { return id == request_id; });
}

extern "C" int32_t elaris_ladybird_close_session(ElarisLadybird* bridge, uint64_t id) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    if (bridge->clearing.contains(id))
        return fail("clear pending");
    for (auto* handle : bridge->views) {
        if (handle->view->session().id() == id)
            return fail("session still has views");
    }
    auto& session = *bridge->sessions.at(id);
    if (session.file_downloader().has_active_downloads() || !session.pending_download_fetches.is_empty())
        return fail("session still owns downloads");
    stop_search_suggestions(*bridge, [&](uint64_t, auto const& fetch) { return fetch.session == id; });
    if (!session.retired()) {
        bridge->closing_children.emplace(id, network_children(session));
        WebView::Application::request_server_manager().retire_session(session);
        stop_retired_request_servers(bridge->closing_children.at(id));
        forget_retired_tabs();
    }
    // CookieJar and HSTSStore commit pending writes in their destructors.
    // Let the event loop drain content and worker clients before acknowledging close.
    auto children = bridge->closing_children.find(id);
    if (children == bridge->closing_children.end())
        return fail("missing session retirement state");
    if (session.ref_count() != 1 || children_running(children->second))
        return 1;
    bridge->closing_children.erase(children);
    bridge->session_downloads.erase(id);
    bridge->session_blocked.erase(id);
    bridge->session_force_dark.erase(id);
    bridge->sessions.erase(id);
    bridge->roots.erase(id);
    return succeed();
}

static bool parse_permission_names(char const* json, std::set<Web::Permissions::PermissionName>& names) {
    auto data = JsonValue::from_string(AK::StringView{json, strlen(json)});
    if (data.is_error() || !data.value().is_array())
        return false;
    for (auto const& item : data.value().as_array().values()) {
        if (!item.is_string())
            return false;
        auto key = item.as_string().to_byte_string();
        auto name = permission_name({key.characters(), key.length()});
        if (!name.has_value())
            return false;
        names.insert(*name);
    }
    return true;
}

// The permissions a profile blocks by default, for one native session, or the private session when `id` is 0.
// A session opened for a profile blocks every prompt until its profile's policy arrives.
extern "C" int32_t elaris_ladybird_set_session_permission_defaults(ElarisLadybird* bridge, uint64_t id,
                                                                   char const* json) {
    if (!bridge || !on_owner_thread(bridge) || !json || (id && !bridge->sessions.contains(id)))
        return fail("unknown session");
    std::set<Web::Permissions::PermissionName> names;
    if (!parse_permission_names(json, names))
        return fail("invalid permission list");
    if (id)
        bridge->session_blocked[id] = AK::move(names);
    else
        bridge->private_blocked = AK::move(names);
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_session_site_permission(ElarisLadybird* bridge, uint64_t id, char const* site,
                                                               char const* key, int32_t choice) {
    if (!bridge || !on_owner_thread(bridge) || !site || !key || choice < 0 || choice > 2 ||
        !bridge->sessions.contains(id))
        return fail("invalid site permission");
    if (auto target = permission_site({site, strlen(site)}, {key, strlen(key)}); target.has_value())
        bridge->sessions.at(id)->permission_manager->set_decision(target->first, target->second,
                                                                  permission_choice(choice));
    return succeed();
}

// Makes a JSON list of site, key and choice rows everything the session has decided. A session reopens with what it
// last wrote to its own file, which can still hold a decision its profile has reset since. The live private session,
// when `id` is 0, only honors the blocks in the list, in place of the default profile's.
extern "C" int32_t elaris_ladybird_set_session_site_permissions(ElarisLadybird* bridge, uint64_t id, char const* json) {
    if (!bridge || !on_owner_thread(bridge) || !json || (id && !bridge->sessions.contains(id)))
        return fail("invalid site permissions");
    if (!id) {
        auto session = bridge->private_generation.strong_ref();
        if (!session)
            return fail("no private session is open");
        auto choices = parse_site_choices(json);
        if (!choices.has_value())
            return fail("invalid site permission list");
        Vector<WebView::InheritedBlock> blocks;
        for (auto const& row : *choices) {
            if (row.decision == WebView::PermissionDecision::Block)
                blocks.append({row.name, row.origin});
        }
        session->permission_manager->set_inherited_blocks(AK::move(blocks));
        return succeed();
    }
    if (!replace_site_decisions(*bridge->sessions.at(id)->permission_manager, json))
        return fail("invalid site permission list");
    return succeed();
}

// Force dark for one native session: the views it has now and the ones it opens later.
extern "C" int32_t elaris_ladybird_set_session_force_dark(ElarisLadybird* bridge, uint64_t id, int32_t enabled,
                                                          char const* json) {
    if (!bridge || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto overrides = parse_force_dark_overrides(json);
    if (!overrides.has_value())
        return fail("invalid force-dark site overrides");
    bridge->session_force_dark[id] = {enabled != 0, *overrides};
    for (auto* handle : bridge->views) {
        if (handle->view->session().id() == id)
            handle->view->set_force_dark_settings(enabled != 0, *overrides);
    }
    return succeed();
}

// Autoplay for one native session. The settings are the session's own, so no other session or the engine follows them.
extern "C" int32_t elaris_ladybird_set_session_autoplay(ElarisLadybird* bridge, uint64_t id, int32_t default_policy,
                                                        char const* json) {
    if (!bridge || !on_owner_thread(bridge) || !json || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto settings = parse_autoplay_settings(default_policy, json);
    if (!settings.has_value())
        return fail("invalid autoplay settings");
    auto& session = *bridge->sessions.at(id);
    session.autoplay_settings = WebView::BrowsingSession::AutoplaySettings{settings->policy, AK::move(settings->sites)};
    WebView::Application::the().apply_session_policies(session);
    return succeed();
}

static WebView::BrowsingSession* shields_session(ElarisLadybird* bridge, uint64_t id) {
    if (!bridge || !s_application || !on_owner_thread(bridge))
        return nullptr;
    if (!id)
        return &WebView::Application::default_session();
    auto it = bridge->sessions.find(id);
    return it == bridge->sessions.end() ? nullptr : it->second.ptr();
}

static ErrorOr<bool> install_filter_snapshot(WebView::BrowsingSession& session, char const* rules) {
    if (!rules)
        return false;
    auto bytes = AK::StringView{rules, strlen(rules)}.bytes();
    if (bytes.size() > 256 * MiB)
        return Error::from_string_literal("content blocker lists are too large");
    auto digest = Crypto::Hash::digest(Crypto::Hash::HashKind::SHA256, bytes);
    if (session.filter_snapshot && session.filter_snapshot->rules_digest.bytes() == digest.bytes())
        return false;
    // Sessions usually have the same rules, so one that starts later takes the filters the last one compiled.
    static WeakPtr<WebView::BrowsingSession::FilterSnapshot> s_latest;
    if (auto latest = s_latest.strong_ref(); latest && latest->rules_digest.bytes() == digest.bytes()) {
        session.filter_snapshot = AK::move(latest);
        return true;
    }
    auto snapshot = adopt_ref(*new WebView::BrowsingSession::FilterSnapshot);
    snapshot->rules_digest = digest;
    TRY(snapshot->blocker.set_rules_from_bytes(bytes));
    if (snapshot->blocker.has_rules()) {
        snapshot->shared_engine = IPC::File::adopt_fd(TRY(snapshot->blocker.share_engine()));
        TRY(snapshot->blocker.use_shared_engine(snapshot->shared_engine.fd()));
    }
    s_latest = snapshot->make_weak_ptr();
    session.filter_snapshot = AK::move(snapshot);
    return true;
}

static int32_t set_shields(WebView::BrowsingSession* session, int32_t enabled, char const* json, char const* rules) {
    if (!session || session->retired() || !json)
        return fail("invalid content blocking session or sites");
    auto rows = JsonValue::from_string(AK::StringView{json, strlen(json)});
    if (rows.is_error() || !rows.value().is_array())
        return fail("invalid content blocking sites");
    WebView::BrowsingSession::ContentBlockingPolicy policy{enabled != 0, {}};
    for (auto const& row : rows.value().as_array().values()) {
        auto host = row.is_string() ? Web::canonical_content_blocking_host(row.as_string()) : Optional<String>{};
        if (!host.has_value())
            return fail("invalid content blocking site");
        policy.disabled_sites.set(host.release_value());
    }
    auto changed = install_filter_snapshot(*session, rules);
    if (changed.is_error())
        return fail("could not install content blocking rules");
    session->content_blocking_policy = AK::move(policy);
    WebView::Application::the().apply_session_policies(*session, changed.value());
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_session_content_blocking(ElarisLadybird* bridge, uint64_t id, int32_t enabled,
                                                                char const* json) {
    return set_shields(shields_session(bridge, id), enabled, json, nullptr);
}

extern "C" int32_t elaris_ladybird_set_session_shields_rules(ElarisLadybird* bridge, uint64_t id, char const* rules) {
    auto* session = shields_session(bridge, id);
    if (!session || session->retired() || !rules)
        return fail("invalid content blocking session or rules");
    auto changed = install_filter_snapshot(*session, rules);
    if (changed.is_error())
        return fail("could not install content blocking rules");
    if (changed.value())
        WebView::Application::the().apply_session_policies(*session, true);
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_view_shields(ElarisLadybirdView* handle, int32_t enabled, char const* json,
                                                    char const* rules) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid shields view");
    return set_shields(&handle->view->session(), enabled, json, rules);
}

// Clears a native session's data while its views stay open. Other sessions are untouched.
extern "C" int32_t elaris_ladybird_clear_session_data(ElarisLadybird* bridge, uint64_t id, int64_t since_ms,
                                                      int32_t flags, uint64_t request_id) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !bridge->sessions.contains(id))
        return fail("unknown session");
    auto& session = *bridge->sessions.at(id);
    if (session.retired() || bridge->clearing.contains(id))
        return fail("session is being cleared");
    return clear_session_data(bridge, &session, since_ms, flags, request_id);
}
