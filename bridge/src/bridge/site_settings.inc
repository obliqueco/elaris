static Optional<Web::HTML::AutoplayPolicy> autoplay_policy(Optional<i32> value) {
    switch (value.value_or(-1)) {
    case 0:
        return Web::HTML::AutoplayPolicy::AllowAudioAndVideo;
    case 1:
        return Web::HTML::AutoplayPolicy::BlockAudio;
    case 2:
        return Web::HTML::AutoplayPolicy::BlockAudioAndVideo;
    default:
        return {};
    }
}

struct ParsedAutoplay {
    Web::HTML::AutoplayPolicy policy;
    OrderedHashMap<String, Web::HTML::AutoplayPolicy> sites;
};

static Optional<ParsedAutoplay> parse_autoplay_settings(int32_t default_policy, char const* json) {
    auto policy = autoplay_policy(default_policy);
    auto rows = JsonValue::from_string(AK::StringView{json, strlen(json)});
    if (!policy.has_value() || rows.is_error() || !rows.value().is_array())
        return {};
    OrderedHashMap<String, Web::HTML::AutoplayPolicy> sites;
    for (auto const& row : rows.value().as_array().values()) {
        if (!row.is_array() || row.as_array().size() != 2 || !row.as_array().at(0).is_string())
            return {};
        auto site_policy = autoplay_policy(row.as_array().at(1).get_i32());
        if (!site_policy.has_value())
            return {};
        sites.set(row.as_array().at(0).as_string(), *site_policy);
    }
    return ParsedAutoplay{*policy, AK::move(sites)};
}

// Use the same partial updates as Ladybird's UI so observers see one complete settings change.
static void apply_setting(StringView key, JsonObject value) {
    JsonObject changes;
    changes.set(key, AK::move(value));
    WebView::Application::settings().apply_changes(changes.serialized().to_byte_string());
}

static JsonObject built_in_lists() {
    auto settings = MUST(JsonValue::from_string(WebView::Application::settings().serialized()));
    return AK::move(*settings.as_object().get_object("contentBlockers"sv)->get_object("builtInLists"sv));
}

extern "C" int32_t elaris_ladybird_set_autoplay(ElarisLadybird* bridge, int32_t default_policy, char const* json) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !json)
        return fail("autoplay settings require the bridge owner thread");
    auto parsed = parse_autoplay_settings(default_policy, json);
    if (!parsed.has_value())
        return fail("invalid autoplay settings");
    auto name = [](Web::HTML::AutoplayPolicy policy) {
        switch (policy) {
        case Web::HTML::AutoplayPolicy::AllowAudioAndVideo:
            return "allow-audio-and-video"sv;
        case Web::HTML::AutoplayPolicy::BlockAudio:
            return "block-audio"sv;
        case Web::HTML::AutoplayPolicy::BlockAudioAndVideo:
            return "block-audio-and-video"sv;
        }
        VERIFY_NOT_REACHED();
    };
    JsonArray filters;
    for (auto const& [site, policy] : parsed->sites) {
        JsonObject filter;
        filter.set("filter"sv, site);
        filter.set("policy"sv, name(policy));
        filters.must_append(AK::move(filter));
    }
    JsonObject autoplay;
    autoplay.set("policy"sv, name(parsed->policy));
    autoplay.set("siteFilters"sv, AK::move(filters));
    apply_setting("autoplay"sv, AK::move(autoplay));
    return succeed();
}

static Optional<AK::HashMap<AK::String, bool>> parse_force_dark_overrides(char const* json) {
    if (!json)
        return {};
    auto rows = JsonValue::from_string(AK::StringView{json, strlen(json)});
    if (rows.is_error() || !rows.value().is_array())
        return {};
    AK::HashMap<AK::String, bool> overrides;
    for (auto const& row : rows.value().as_array().values()) {
        if (!row.is_array() || row.as_array().size() != 2 || !row.as_array().at(0).is_string() ||
            !row.as_array().at(1).is_bool() || row.as_array().at(0).as_string().is_empty())
            return {};
        overrides.set(row.as_array().at(0).as_string(), row.as_array().at(1).as_bool());
    }
    return overrides;
}

extern "C" int32_t elaris_ladybird_set_force_dark(ElarisLadybird* bridge, int32_t enabled, char const* json) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !json)
        return fail("force dark requires the bridge owner thread");
    auto overrides = parse_force_dark_overrides(json);
    if (!overrides.has_value())
        return fail("invalid force-dark site overrides");
    auto const& current = WebView::Application::settings().content_settings();
    JsonObject hosts;
    for (auto const& [host, value] : current.force_dark_per_host) {
        if (!overrides->contains(host))
            hosts.set(host, JsonValue{});
    }
    for (auto const& [host, value] : *overrides)
        hosts.set(host, value);
    JsonObject content;
    content.set("enableForceDark"sv, enabled != 0);
    content.set("forceDarkPerHost"sv, AK::move(hosts));
    apply_setting("content"sv, AK::move(content));
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_private_force_dark(ElarisLadybird* bridge, int32_t enabled, char const* json) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !json)
        return fail("private force dark requires the bridge owner thread");
    auto overrides = parse_force_dark_overrides(json);
    if (!overrides.has_value())
        return fail("invalid private force-dark site overrides");
    bridge->private_force_dark_overrides = overrides.release_value();
    for (auto* handle : bridge->views) {
        if (handle->view->is_private() == WebView::IsPrivate::Yes)
            handle->view->set_private_force_dark_settings(enabled != 0, bridge->private_force_dark_overrides);
    }
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_content_blocking(ElarisLadybird* bridge, int32_t enabled, char const* json) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !json)
        return fail("content blocking requires the bridge owner thread");
    auto rows = JsonValue::from_string(AK::StringView{json, strlen(json)});
    if (rows.is_error() || !rows.value().is_array())
        return fail("invalid content blocker lists");
    HashTable<String> selected;
    for (auto const& row : rows.value().as_array().values()) {
        if (!row.is_string())
            return fail("invalid content blocker list identifier");
        selected.set(row.as_string());
    }

    auto lists = built_in_lists();
    JsonObject enabled_lists;
    lists.for_each_member([&](auto const& id, auto const&) { enabled_lists.set(id, selected.contains(id)); });
    JsonObject blockers;
    blockers.set("enabled"sv, enabled != 0);
    blockers.set("builtInLists"sv, AK::move(enabled_lists));
    apply_setting("contentBlockers"sv, AK::move(blockers));
    return succeed();
}

extern "C" int32_t elaris_ladybird_add_content_blocker_subscription(ElarisLadybird* bridge, char const* raw_url) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !raw_url)
        return fail("content blocker subscriptions require the bridge owner thread");
    auto url_string = String::from_utf8(StringView{raw_url, strlen(raw_url)});
    if (url_string.is_error())
        return fail("filter subscription URL is not valid UTF-8");
    auto url = URL::Parser::basic_parse(url_string.value());
    if (!url.has_value() || !url->scheme().is_one_of("http"sv, "https"sv))
        return fail("filter subscriptions must use HTTP or HTTPS");

    auto built_in = built_in_lists();
    JsonArray subscriptions;
    auto append = [&](String const& id, URL::URL const& address, bool enabled) {
        JsonObject item;
        item.set("identifier"sv, id);
        item.set("url"sv, address.serialize());
        item.set("enabled"sv, enabled);
        subscriptions.must_append(AK::move(item));
    };
    auto& settings = WebView::Application::settings();
    for (auto const& list : settings.content_blocker_lists()) {
        if (!list.url.has_value() || built_in.has(list.identifier))
            continue;
        if (list.url == url)
            return succeed();
        append(list.identifier, *list.url, list.enabled);
    }
    auto id = MUST(String::formatted("list-{:016x}", AK::get_random<u64>()));
    append(id, *url, true);
    JsonObject blockers;
    blockers.set("customSubscriptions"sv, AK::move(subscriptions));
    apply_setting("contentBlockers"sv, AK::move(blockers));
    if (!settings.content_blocker_list(id).has_value())
        return fail("could not add content blocker subscription");
    return succeed();
}

extern "C" int32_t elaris_ladybird_shields_snapshot(ElarisLadybirdView* handle, int32_t logging, char** out_json) {
    if (!handle || !on_owner_thread(handle->bridge) || !out_json)
        return fail("invalid Shields view");
    auto& view = *handle->view;
    if (logging >= 0) {
        view.log_blocks = logging && view.is_private() == WebView::IsPrivate::No;
        if (!view.log_blocks)
            view.blocked_log.clear();
    }
    JsonObject result;
    result.set("blocked"sv, view.blocked_requests);
    result.set("logging"sv, view.log_blocks);
    JsonArray records;
    for (auto const& entry : view.blocked_log)
        records.must_append(entry);
    result.set("log"sv, AK::move(records));
    *out_json = strdup(result.serialized().to_byte_string().characters());
    return *out_json ? succeed() : fail("out of memory");
}

extern "C" int32_t elaris_ladybird_content_blocker_lists(ElarisLadybird* bridge, char** out_json) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !out_json)
        return fail("content blocker lists require the bridge owner thread");

    auto built_in = built_in_lists();
    AK::JsonArray lists;
    for (auto const& list : WebView::Application::settings().content_blocker_lists()) {
        if (built_in.has(list.identifier))
            continue;
        AK::JsonObject item;
        item.set("identifier"sv, list.identifier);
        item.set("name"sv, list.name);
        if (list.url.has_value())
            item.set("url"sv, list.url->serialize());
        MUST(lists.append(move(item)));
    }
    *out_json = strdup(lists.serialized().to_byte_string().characters());
    return *out_json ? succeed() : fail("out of memory");
}

extern "C" int32_t elaris_ladybird_remove_content_blocker_list(ElarisLadybird* bridge, char const* raw_identifier) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !raw_identifier)
        return fail("removing a content blocker list requires the bridge owner thread");
    auto identifier = String::from_utf8(StringView{raw_identifier, strlen(raw_identifier)});
    if (identifier.is_error() || identifier.value().is_empty())
        return fail("content blocker list identifier must be valid UTF-8");

    auto& settings = WebView::Application::settings();
    auto list = settings.content_blocker_list(identifier.value());
    if (!list.has_value() || built_in_lists().has(list->identifier))
        return fail("custom content blocker list was not found");
    if (!settings.remove_content_blocker_list(identifier.value()))
        return fail("custom content blocker list could not be removed");

    auto path = LexicalPath::join(WebView::Application::profile().paths().data,
                                  ByteString::formatted("ContentBlocking/Lists/{}.txt", identifier.value()))
                    .string();
    (void)FileSystem::remove(path, FileSystem::RecursionMode::Disallowed);
    return succeed();
}

extern "C" int32_t elaris_ladybird_import_content_blocker_list(ElarisLadybird* bridge, char const* raw_name,
                                                               char const* raw_contents) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !raw_name || !raw_contents)
        return fail("content blocker imports require the bridge owner thread");
    auto name = String::from_utf8(StringView{raw_name, strlen(raw_name)});
    auto contents = String::from_utf8(StringView{raw_contents, strlen(raw_contents)});
    if (name.is_error() || name.value().is_empty() || contents.is_error())
        return fail("filter list name and contents must be valid UTF-8");
    auto result = s_application->import_local_content_blocker_list(name.release_value(), contents.release_value());
    if (result.is_error())
        return fail("Ladybird could not import the filter list");
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_custom_content_blocker_filters(ElarisLadybird* bridge, char const* raw_filters) {
    if (!bridge || !s_application || !on_owner_thread(bridge) || !raw_filters)
        return fail("custom content filters require the bridge owner thread");
    auto filters = String::from_utf8(StringView{raw_filters, strlen(raw_filters)});
    if (filters.is_error() || filters.value().bytes().size() > 4 * MiB)
        return fail("custom content filters must be valid UTF-8 and no larger than 4 MiB");
    JsonObject blockers;
    blockers.set("customFilters"sv, filters.release_value());
    apply_setting("contentBlockers"sv, AK::move(blockers));
    return succeed();
}
