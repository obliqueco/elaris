// Checks engine behaviours that Elaris relies on: the bundled site compatibility rules load and override the user agent
// for the sites they name, a PDF opens in Ladybird's pdf.js viewer and saves on request, and Shields uses
// isolated session rules without starting Ladybird's legacy list downloads.

#include <elaris_ladybird.h>

#include <AK/JsonValue.h>

#include <LibURL/Parser.h>
#include <LibWebCommon/HTML/ActivateTab.h>
#include <LibWebCommon/Loader/SiteCompatibility.h>
#include <LibWebCommon/Loader/UserAgent.h>
#include <LibWebView/Application.h>
#include <LibWebView/ExtensionRegistry.h>
#include <LibWebView/FetchController.h>
#include <LibWebView/Settings.h>
#include <LibWebView/ViewImplementation.h>

#include <chrono>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>
#include <memory>
#include <string>
#include <thread>
#include <unistd.h>
#include <utility>
#include <vector>

#include "../src/file_drag.h"
#include "../src/shields/YouTubeFilter.h"
#include "dev_options.h"

namespace {

struct Events {
    std::string title;
    bool saw_viewer_title = false;
    int32_t download_status{};
    std::string destination;
    uint64_t serial{};
    uint64_t popup{};
    uint64_t sidebar{};
    bool sidebar_loaded{};
    bool sidebar_closed{};
    uint64_t source_request{};
    uint64_t activated{};
    uint64_t notice{};
    bool icon{};
    bool installed_icon{};
    bool popup_loaded{};
    bool popup_sized{};
    bool expanded{};
    bool popup_copied{};
    bool window_requested{};
    bool windows_completed{};
    uint64_t window_request{};
    std::string window_json;
    bool picker_ready{};
    bool picker_copied{};
    bool login_filled{};
    bool page_wrote{};
    bool page_copied{};
    bool rich_copy{};
    bool validation{};
    bool file_dropped{};
    bool next_file_dropped{};
    bool internal_drop{};
    bool drag_started{};
    bool drag_over{};
    bool wake_acquired{};
    bool wake_released{};
    bool isolated_event{};
    int peeks{};
};

void on_event(void* context, ElarisLadybirdEvent const* event) {
    auto& events = *static_cast<Events*>(context);
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_WINDOW_REQUEST) {
        events.window_requested = true;
        events.window_request = event->request_id;
        events.window_json = event->text;
    }
    if (event->kind == ELARIS_LADYBIRD_SOURCE_TAB && event->view_id == 2)
        events.source_request = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_ACTIVATE)
        events.activated = event->view_id;
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_SIDEBAR_OPEN && event->view_id == 2)
        events.sidebar = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_SIDEBAR_CLOSED && event->view_id == 7)
        events.sidebar_closed = true;
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_PROMPT && event->value == ELARIS_EXTENSION_NOTICE &&
        event->view_id == 2)
        events.notice = event->request_id;
    if (event->view_id >= 4 &&
        (event->kind == ELARIS_LADYBIRD_EXTENSION || event->kind == ELARIS_LADYBIRD_EXTENSION_PROMPT))
        events.isolated_event = true;
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_PROMPT) {
        if (event->value == ELARIS_EXTENSION_NOTICE)
            std::cerr << event->text << '\n';
    }
    if (event->kind == ELARIS_LADYBIRD_EXTENSION && event->view_id == 0 && event->favicon_rgba) {
        if (event->selection && std::string_view(event->selection) == "toolbar@example.com")
            events.installed_icon = true;
    }
    if (event->kind == ELARIS_LADYBIRD_EXTENSION && event->view_id == 2) {
        events.serial = event->request_id;
        events.icon = event->favicon_rgba != nullptr;
    }
    if (event->kind == ELARIS_LADYBIRD_POPUP && event->value == 2 && std::string(event->text) == "Elaris fixture")
        events.popup = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_SIZE && event->view_id == 3)
        events.popup_sized = event->value >= 240 && event->request_id >= 128;
    if (event->kind == ELARIS_LADYBIRD_EXTENSION_SIZE && event->view_id == 3 && event->request_id == 240)
        events.expanded = true;
    if (event->kind == ELARIS_LADYBIRD_SCREEN_WAKE_LOCK && event->view_id == 6) {
        events.wake_acquired |= event->value != 0;
        events.wake_released |= events.wake_acquired && !event->value;
    }
    if (event->kind == ELARIS_LADYBIRD_VALIDATION_MESSAGE && event->view_id == 2)
        events.validation = std::string_view(event->text) == "Check this field";
    if (event->kind == ELARIS_LADYBIRD_CLIPBOARD) {
        if (event->clipboard && event->clipboard->html && event->view_id == 2 && !event->value)
            events.rich_copy =
                std::string_view(reinterpret_cast<char const*>(event->clipboard->html), event->clipboard->html_length)
                    .find("formatted") != std::string_view::npos;
        bool expected = event->value == 1 && std::string_view(event->text) == "fixture-π";
        if (event->view_id == 3)
            events.popup_copied = expected;
        if (event->view_id == 2 && event->value == 0)
            events.page_copied = std::string_view(event->text) == "web page";
        else if (event->view_id == 2)
            events.picker_copied = expected;
    }
    if (event->kind == ELARIS_LADYBIRD_DOWNLOAD) {
        events.download_status = event->download_status;
        events.destination = event->destination ? event->destination : "";
    }
    if (event->kind == ELARIS_LADYBIRD_PEEK)
        ++events.peeks;
    if (event->kind != ELARIS_LADYBIRD_TITLE)
        return;
    events.title = event->text ? event->text : "";
    events.popup_loaded |= events.title == "Extension popup";
    events.windows_completed |= events.title == "Window requests completed";
    events.sidebar_loaded |= event->view_id == 7 && events.title == "Extension sidebar";
    events.picker_ready |= events.title == "Picker ready";
    events.login_filled |= events.title == "Login filled";
    events.page_wrote |= events.title == "Page wrote";
    events.file_dropped |= events.title == "File received";
    events.next_file_dropped |= events.title == "Next file received";
    events.internal_drop |= events.title == "Internal drop";
    events.drag_started |= events.title == "Drag started";
    events.drag_over |= events.title == "Drag over";
    events.saw_viewer_title = events.saw_viewer_title || events.title == "PDF.js viewer";
}

bool check(int32_t result, char const* operation) {
    if (result == 0)
        return true;
    std::cerr << operation << " failed: " << elaris_ladybird_last_error() << '\n';
    return false;
}

// Applies the bundled rules to a page origin, the way a fetch from that page does.
bool user_agent_for(WebView::Application const& application, char const* page, String& user_agent) {
    auto url = URL::Parser::basic_parse(StringView(page, strlen(page)));
    if (!url.has_value())
        return false;
    auto data = Web::SiteCompatibilityData::from_json(application.site_compatibility_data());
    if (data.is_error())
        return false;
    auto origin = url->origin();
    user_agent = data.value().user_agent_for(origin, origin, Web::default_user_agent);
    return true;
}

bool site_compatibility_loads() {
    auto const& application = WebView::Application::the();
    String cnn_user_agent;
    String example_user_agent;
    if (!application.site_compatibility_data().is_array() ||
        application.site_compatibility_data().as_array().is_empty()) {
        std::cerr << "the bundled site compatibility data did not load\n";
        return false;
    }
    if (!user_agent_for(application, "https://cnn.com/", cnn_user_agent) ||
        !user_agent_for(application, "https://example.com/", example_user_agent)) {
        std::cerr << "could not apply the site compatibility data\n";
        return false;
    }
    if (cnn_user_agent.bytes_as_string_view().contains("Ladybird"sv)) {
        std::cerr << "cnn.com should hide Ladybird from its user agent\n";
        return false;
    }
    if (!example_user_agent.bytes_as_string_view().contains("Ladybird"sv)) {
        std::cerr << "example.com should keep Ladybird in its user agent\n";
        return false;
    }
    return true;
}

bool pdf_opens_and_saves(ElarisLadybird* bridge, Events& events, std::filesystem::path const& fixture,
                         std::filesystem::path const& downloads) {
    auto original = downloads / "sample.pdf";
    std::filesystem::copy_file(fixture, original);
    ElarisLadybirdView* raw = nullptr;
    if (!check(elaris_ladybird_create_view(bridge, 1, &raw), "create view"))
        return false;
    using View = std::unique_ptr<ElarisLadybirdView, decltype(&elaris_ladybird_destroy_view)>;
    View view(raw, elaris_ladybird_destroy_view);
    if (!check(elaris_ladybird_resize(view.get(), 1280, 800, 1), "resize view") ||
        !check(elaris_ladybird_load(view.get(), ("file://" + original.string()).c_str()), "load PDF"))
        return false;

    auto wait = [&](auto ready) {
        auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(30);
        while (!ready()) {
            if (std::chrono::steady_clock::now() >= deadline || !check(elaris_ladybird_pump(bridge), "pump"))
                return false;
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
        return true;
    };
    if (!wait([&] { return events.saw_viewer_title && events.title == "sample.pdf"; }) || events.download_status) {
        std::cerr << "expected the PDF viewer without a download; last title '" << events.title << "'\n";
        return false;
    }
    // The viewer sets its title before it has read any bytes. Wait for Ladybird's first rendered page marker.
    WebView::ViewImplementation::for_each_view([](WebView::ViewImplementation& viewer) {
        viewer.run_javascript(R"js(
            addEventListener("unhandledrejection", e => document.title = String(e.reason));
            addEventListener("click", e => {
                if (e.target.matches("a[download]"))
                    setTimeout(() => document.title = "Download requested: " + e.target.protocol, 0);
            }, true);
            const save = () => {
                if (!document.documentElement.hasAttribute("data-ladybird-page-rendered"))
                    return requestAnimationFrame(save);
                document.title = "Saving PDF";
                document.getElementById("downloadButton").click();
            };
            save();
        )js"_string);
        return IterationDecision::Break;
    });
    if (!wait([&] { return events.download_status == ELARIS_LADYBIRD_DOWNLOAD_COMPLETED; })) {
        std::cerr << "PDF Save failed; status " << events.download_status << ", title '" << events.title << "'\n";
        return false;
    }
    auto bytes = [](auto const& path) {
        std::ifstream file(path, std::ios::binary);
        return std::string(std::istreambuf_iterator<char>(file), {});
    };
    auto expected = bytes(fixture);
    if (events.destination != downloads / "sample (1).pdf" || expected.empty() || bytes(original) != expected ||
        bytes(events.destination) != expected) {
        std::cerr << "PDF Save did not preserve the original and save an identical copy\n";
        return false;
    }
    return true;
}

bool content_blocker_settings_apply(ElarisLadybird* bridge) {
    auto& settings = WebView::Application::settings();
    auto enabled_list = [&](StringView identifier) {
        auto list = settings.content_blocker_list(identifier);
        return list.has_value() && list.value().enabled;
    };
    if (!check(elaris_ladybird_set_content_blocking(bridge, 1, R"(["easyList","easyPrivacy"])"),
               "enable content blocking"))
        return false;
    if (!settings.content_blocker_enabled() || !enabled_list("easyList"sv) || !enabled_list("easyPrivacy"sv) ||
        enabled_list("fanboySocial"sv)) {
        std::cerr << "the engine did not apply the enabled content blocker lists\n";
        return false;
    }
    if (WebView::Application::the().content_blocker_list_update_in_progress() ||
        WebView::Application::the().content_blocking_enabled_for(WebView::Application::default_session())) {
        std::cerr << "legacy settings activated Ladybird's updater or a session policy\n";
        return false;
    }
    if (elaris_ladybird_set_content_blocking(bridge, 1, "{") == 0) {
        std::cerr << "malformed content blocker lists unexpectedly succeeded\n";
        return false;
    }
    if (!check(elaris_ladybird_set_content_blocking(bridge, 0, "[]"), "disable content blocking"))
        return false;
    if (settings.content_blocker_enabled() || enabled_list("easyList"sv)) {
        std::cerr << "disabling content blocking did not reach the engine\n";
        return false;
    }
    return true;
}

bool custom_content_blocker_filters_apply(ElarisLadybird* bridge) {
    auto& settings = WebView::Application::settings();
    if (!check(elaris_ladybird_set_custom_content_blocker_filters(bridge, "||ads.example^"),
               "set custom content blocker filters"))
        return false;
    if (settings.custom_content_blocker_filters() != "||ads.example^"sv || Web::ContentBlocker::the().has_rules()) {
        std::cerr << "the engine did not apply the custom filters\n";
        return false;
    }
    if (!check(elaris_ladybird_import_content_blocker_list(bridge, "Elaris test list", "||local-ads.example^"),
               "import local content blocker list"))
        return false;
    String imported_identifier;
    for (auto const& list : settings.content_blocker_lists())
        if (!list.built_in && list.name == "Elaris test list"sv)
            imported_identifier = list.identifier;
    if (imported_identifier.is_empty()) {
        std::cerr << "the local filter list was not added to Ladybird's settings\n";
        return false;
    }
    char* list_json = nullptr;
    if (!check(elaris_ladybird_content_blocker_lists(bridge, &list_json), "read custom content blocker lists"))
        return false;
    bool listed = list_json && std::string(list_json).find("Elaris test list") != std::string::npos;
    elaris_ladybird_free_string(list_json);
    if (!listed) {
        std::cerr << "the imported list was not visible to Elaris\n";
        return false;
    }
    if (!check(elaris_ladybird_set_content_blocking(bridge, 1, R"(["easyList","easyPrivacy"])"),
               "enable content blocking with the imported list"))
        return false;
    auto imported = settings.content_blocker_list(imported_identifier);
    if (!imported.has_value() || !imported->enabled) {
        std::cerr << "enabling built-in filters disabled the imported list\n";
        return false;
    }
    if (!check(elaris_ladybird_set_content_blocking(bridge, 0, "[]"), "disable content blocking with imported list"))
        return false;
    imported = settings.content_blocker_list(imported_identifier);
    if (!imported.has_value() || !imported->enabled) {
        std::cerr << "disabling content blocking disabled the imported list\n";
        return false;
    }
    if (!check(elaris_ladybird_remove_content_blocker_list(bridge, imported_identifier.to_byte_string().characters()),
               "remove local content blocker list"))
        return false;
    if (settings.content_blocker_list(imported_identifier).has_value()) {
        std::cerr << "the imported list remained in Ladybird settings after removal\n";
        return false;
    }
    return true;
}

bool shields_isolate_sessions(ElarisLadybird* bridge, ElarisLadybirdView* tab, ElarisLadybirdView* private_tab,
                              uint64_t other_id) {
    auto& ordinary = WebView::Application::default_session();
    auto private_session = WebView::Application::session_for_new_view(WebView::IsPrivate::Yes);
    WebView::BrowsingSession* other = nullptr;
    WebView::ViewImplementation::for_each_view([&](WebView::ViewImplementation& view) {
        if (view.session().id() == other_id)
            other = &view.session();
        return IterationDecision::Continue;
    });
    if (!other || !check(elaris_ladybird_set_session_content_blocking(bridge, 0, 1, "[]"), "default policy") ||
        !check(elaris_ladybird_set_session_shields_rules(bridge, 0, "||ordinary.test^"), "default rules") ||
        !check(elaris_ladybird_set_session_shields_rules(bridge, other_id, "||other.test^"), "profile rules") ||
        !check(elaris_ladybird_set_view_shields(private_tab, 1, "[]", "||private.test^"), "private rules") ||
        !check(elaris_ladybird_set_view_shields(tab, 1, R"(["allowed.test"])", nullptr), "retain default rules") ||
        elaris_ladybird_set_view_shields(tab, 0, "{", "||wrong.test^") == 0)
        return false;

    auto matches = [](WebView::BrowsingSession& session, StringView url) {
        using Loader = WebView::NetworkLoader;
        auto loader = Loader::create(Loader::client_provider_for(session, {}), Loader::ContentBlocking::Enabled,
                                     WebView::MayReadLocalFile::No);
        loader->set_content_blocking_session(session);
        Web::Fetch::Engine::NetworkLoader const& engine = *loader;
        return engine.content_blocker().is_filtered(URL::Parser::basic_parse(url).value());
    };
    if (!matches(ordinary, "https://ordinary.test/"sv) || matches(ordinary, "https://private.test/"sv) ||
        !matches(*other, "https://other.test/"sv) || matches(*other, "https://ordinary.test/"sv) ||
        !matches(*private_session, "https://private.test/"sv) || matches(*private_session, "https://other.test/"sv) ||
        !WebView::Application::the().content_blocking_enabled_for(ordinary) ||
        !WebView::Application::the().sites_without_content_blocking_for(ordinary).contains("allowed.test"_string) ||
        !WebView::Application::the().sites_without_content_blocking_for(*private_session).is_empty())
        return false;

    return check(elaris_ladybird_set_view_shields(tab, 0, "[]", ""), "clear default rules") &&
           !matches(ordinary, "https://ordinary.test/"sv) && matches(*other, "https://other.test/"sv) &&
           matches(*private_session, "https://private.test/"sv) && !Web::ContentBlocker::the().has_rules();
}

bool youtube_player_fixture(std::filesystem::path const& page) {
    using namespace Elaris::Shields;
    auto matches = [](StringView address) { return is_youtube_site(URL::Parser::basic_parse(address).value()); };
    if (!matches("https://www.youtube.com/watch?v=example"sv) || !matches("https://m.youtube.com/"sv) ||
        !matches("https://www.youtube-nocookie.com/embed/example"sv) || matches("https://www.youtube.com.example/"sv) ||
        matches("https://example.org/?url=https://www.youtube.com"sv) || matches("http://www.youtube.com/"sv))
        return false;
    std::ofstream html(page);
    html << "<!doctype html><title>waiting</title><script>const untouched = !('ytInitialPlayerResponse' in window);"
         << youtube_player_filter.to_byte_string().characters() << R"js(</script><script>
        const player = () => ({
            videoDetails: { videoId: 'video' }, playabilityStatus: { status: 'OK' },
            streamingData: { formats: ['content'] }, captions: ['en'],
            adPlacements: ['pre', 'mid'], playerAds: [{}], adSlots: [{}], adBreakHeartbeatParams: 'ads'
        });
        var ytInitialPlayerResponse = player();
        const clean = p => p.videoDetails.videoId === 'video' && p.streamingData.formats[0] === 'content' &&
            p.captions[0] === 'en' && p.playabilityStatus.status === 'OK' && !('adPlacements' in p) &&
            !('playerAds' in p) && !('adSlots' in p) && !('adBreakHeartbeatParams' in p);
        const next = JSON.parse(JSON.stringify({playerResponse: player(), adSlots: ['other']}));
        const other = JSON.parse('{"adSlots":[1]}', (key, value) => key === '0' ? 2 : value);
        new Response(JSON.stringify(player())).json().then(fetched => {
            document.title = untouched && clean(ytInitialPlayerResponse) && clean(next.playerResponse) &&
                clean(fetched) && next.adSlots[0] === 'other' && other.adSlots[0] === 2 ? 'player ok' : 'player failed';
        });
    </script>)js";
    return html.good();
}

// Page processes read their filters from a file the browser shares, so an engine opened from that file must decide as
// the one compiled from the rules does, and a page must get its hiding rules.
bool shared_filters_match_rules(ElarisLadybird* bridge, Events& events, std::string const& profile_dir) {
    constexpr auto rules = "||ads.test^\n@@||ads.test/allowed^\n||tracker.test^$third-party\n||scripts.test^$script\n"
                           "||query.test^$removeparam=utm\n||stub.test^$script,redirect=noop.js\n"
                           "||policy.test^$csp=script-src 'none'\n##.elaris-ad\n###elaris-banner\n"
                           "##.listed-one, .listed-two\nsite.test##.only-here\nsite.test#@#.elaris-ad\n"sv;
    Web::ContentBlocker compiled;
    Web::ContentBlocker shared;
    if (compiled.set_rules_from_bytes(rules.bytes()).is_error())
        return false;
    auto file = compiled.share_engine();
    if (file.is_error() || shared.use_shared_engine(file.value()).is_error()) {
        std::cerr << "the compiled filters could not be shared\n";
        return false;
    }
    bool writable = pwrite(file.value(), "x", 1, 0) >= 0 || ftruncate(file.value(), 0) == 0;
    close(file.value());
    if (writable) {
        std::cerr << "the shared filters can be changed\n";
        return false;
    }

    using Type = Web::ContentBlocker::ResourceType;
    auto parse = [](StringView url) { return URL::Parser::basic_parse(url).value(); };
    auto source = parse("https://site.test/"sv);
    size_t blocked = 0;
    for (auto address : {"https://ads.test/a.js"sv, "https://ads.test/allowed"sv, "https://tracker.test/p"sv,
                         "https://scripts.test/s"sv, "https://query.test/?utm=1&keep=2"sv, "https://stub.test/s.js"sv,
                         "https://policy.test/"sv, "https://plain.test/"sv}) {
        auto url = parse(address);
        for (auto type : {Type::Document, Type::Script, Type::Image}) {
            auto expected = compiled.check_request(url, source, type, "GET"sv);
            auto actual = shared.check_request(url, source, type, "GET"sv);
            blocked += expected.blocked;
            if (actual.blocked != expected.blocked || actual.rewritten_url != expected.rewritten_url ||
                actual.redirect != expected.redirect ||
                shared.csp_directives(url, source, type, "GET"sv) !=
                    compiled.csp_directives(url, source, type, "GET"sv)) {
                std::cerr << "shared filters decide differently for " << address.to_byte_string().characters() << '\n';
                return false;
            }
        }
    }
    Vector<Utf16FlyString> classes{"elaris-ad"_utf16_fly_string, "listed-two"_utf16_fly_string,
                                   "only-here"_utf16_fly_string};
    Vector<Utf16FlyString> ids{"elaris-banner"_utf16_fly_string};
    for (auto address : {"https://site.test/"sv, "https://plain.test/"sv}) {
        auto url = parse(address);
        auto expected = compiled.cosmetic_style_sheet_for_url(url, classes, ids);
        if (expected.is_empty() || shared.cosmetic_style_sheet_for_url(url, classes, ids) != expected) {
            std::cerr << "shared filters hide different elements on " << address.to_byte_string().characters() << '\n';
            return false;
        }
    }
    if (!blocked || !compiled.has_cosmetic_rules() || !shared.has_cosmetic_rules())
        return false;

    auto page = std::filesystem::path(profile_dir) / "filters.html";
    auto player = std::filesystem::path(profile_dir) / "player.html";
    if (!youtube_player_fixture(player))
        return false;
    std::ofstream(page) << "<!doctype html><title>waiting</title><p class=elaris-ad>ad</p><p id=kept>kept</p><script>"
                           "setInterval(() => { const shown = e => getComputedStyle(e).display !== 'none';"
                           "document.title = 'ad ' + shown(document.querySelector('.elaris-ad')) + ' kept ' +"
                           "shown(document.getElementById('kept')); }, 20)</script>";
    ElarisLadybirdView* view = nullptr;
    auto shows = [&](std::string const& title) {
        auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(30);
        while (events.title != title && std::chrono::steady_clock::now() < deadline) {
            if (!check(elaris_ladybird_pump(bridge), "pump"))
                return false;
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
        if (events.title != title)
            std::cerr << "expected '" << title << "' from the filtered page, got '" << events.title << "'\n";
        return events.title == title;
    };
    bool passed = check(elaris_ladybird_create_view(bridge, 1, &view), "create filtered view") &&
                  check(elaris_ladybird_set_view_shields(view, 1, "[]", "##.elaris-ad"), "set hiding rules") &&
                  check(elaris_ladybird_resize(view, 800, 600, 1), "resize filtered view") &&
                  check(elaris_ladybird_load(view, ("file://" + player.string()).c_str()), "load player fixture") &&
                  shows("player ok") &&
                  check(elaris_ladybird_load(view, ("file://" + page.string()).c_str()), "load filtered page") &&
                  shows("ad false kept true") &&
                  check(elaris_ladybird_set_view_shields(view, 1, "[]", "##.other"), "replace hiding rules") &&
                  shows("ad true kept true") &&
                  check(elaris_ladybird_set_view_shields(view, 1, "[]", "##.elaris-ad"), "restore hiding rules") &&
                  shows("ad false kept true") &&
                  check(elaris_ladybird_set_view_shields(view, 0, "[]", ""), "clear hiding rules") &&
                  shows("ad true kept true");
    if (view)
        elaris_ladybird_destroy_view(view);
    return passed;
}

// An extension's frame is an overlay, so it stays transparent over a page of another color scheme. Ladybird gives a
// frame of a different scheme than the element that embeds it an opaque backdrop, which painted a white box behind a
// password manager's prompt on a dark site.
bool extension_frame_is_transparent(ElarisLadybird* bridge, ElarisLadybirdView* tab) {
    auto extension = WebView::Application::extension_registry().find_by_id("toolbar@example.com"sv);
    if (!extension) {
        std::cerr << "the fixture extension is not loaded\n";
        return false;
    }
    auto frame_url = URL::Parser::basic_parse(extension->base_url().serialize()).value().complete_url("frame.html"sv);
    std::string page =
        "data:text/html,<html style=\"color-scheme:dark;background:rgb(0,128,255)\"><body style=\"margin:0\">"
        "<iframe src=\"" +
        std::string(frame_url->serialize().to_byte_string().characters()) +
        "\" style=\"position:fixed;left:0;top:0;width:100px;height:100px;border:0\"></iframe>";
    if (!check(elaris_ladybird_resize(tab, 200, 200, 1.0), "resize") ||
        !check(elaris_ladybird_load(tab, page.c_str()), "load page"))
        return false;
    auto pixel = [&](int x, int y, uint8_t* rgb) {
        ElarisLadybirdFrame frame{};
        if (elaris_ladybird_frame(tab, &frame) != 0 || frame.width != 200 || frame.height != 200 ||
            frame.format != ELARIS_LADYBIRD_PIXEL_FORMAT_RGBA8)
            return false;
        std::vector<uint8_t> rgba(static_cast<size_t>(frame.stride) * frame.height);
        if (elaris_ladybird_copy_frame(tab, rgba.data(), rgba.size()) != 0)
            return false;
        std::memcpy(rgb, &rgba[(static_cast<size_t>(y) * frame.width + x) * 4], 3);
        return true;
    };
    // The frame has painted once its marker shows, and the page around it once its blue does.
    auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(15);
    uint8_t marker[3]{}, nested[3]{}, outside[3]{}, inside[3]{};
    while (std::chrono::steady_clock::now() < deadline) {
        if (!check(elaris_ladybird_pump(bridge), "pump"))
            return false;
        if (pixel(5, 5, marker) && pixel(25, 5, nested) && pixel(150, 150, outside) && marker[0] == 255 &&
            marker[1] == 0 && nested[0] == 0 && nested[1] == 255 && nested[2] == 0 && outside[2] == 255 &&
            pixel(50, 50, inside))
            break;
        std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    if (marker[0] != 255 || outside[2] != 255) {
        std::cerr << "the extension frame never painted\n";
        return false;
    }
    // The sandboxed frame inside it has an opaque origin, yet loads its script from the same extension.
    if (nested[0] != 0 || nested[1] != 255 || nested[2] != 0) {
        std::cerr << "the sandboxed extension frame could not load its own script\n";
        return false;
    }
    if (inside[0] != 0 || inside[1] != 128 || inside[2] != 255) {
        std::cerr << "the extension frame hides the page behind an opaque backdrop: " << int(inside[0]) << ','
                  << int(inside[1]) << ',' << int(inside[2]) << '\n';
        return false;
    }
    return true;
}

// A Shift-click on a link opens it in Peek, and only there: the page the link is on stays where it is. A plain click
// follows the link, which shows the page notices that.
bool shift_click_peeks_without_following(ElarisLadybird* bridge, Events& events, ElarisLadybirdView* tab) {
    std::string const page =
        "data:text/html,<title>start</title><body style=\"margin:0\"><a href=\"%23next\" style=\"display:block;"
        "width:100px;height:100px\">link</a><script>addEventListener('hashchange',()=>document.title='followed')"
        "</script>";
    auto settle = [&](char const* title) {
        auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(15);
        while (events.title != title && std::chrono::steady_clock::now() < deadline) {
            if (!check(elaris_ladybird_pump(bridge), "pump"))
                return false;
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
        return events.title == title;
    };
    auto click = [&](int32_t modifiers) {
        ElarisLadybirdMouseEvent press{};
        press.type = ELARIS_LADYBIRD_MOUSE_DOWN;
        press.x = 20;
        press.y = 20;
        press.button = ELARIS_LADYBIRD_BUTTON_PRIMARY;
        press.buttons = ELARIS_LADYBIRD_BUTTON_PRIMARY;
        press.modifiers = modifiers;
        press.click_count = 1;
        auto release = press;
        release.type = ELARIS_LADYBIRD_MOUSE_UP;
        release.buttons = 0;
        return check(elaris_ladybird_mouse_event(tab, &press), "press") &&
               check(elaris_ladybird_mouse_event(tab, &release), "release");
    };
    auto pump_for = [&](std::chrono::milliseconds duration) {
        auto end = std::chrono::steady_clock::now() + duration;
        while (std::chrono::steady_clock::now() < end) {
            if (!check(elaris_ladybird_pump(bridge), "pump"))
                return false;
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
        return true;
    };
    events.peeks = 0;
    if (!check(elaris_ladybird_resize(tab, 200, 200, 1.0), "resize") ||
        !check(elaris_ladybird_load(tab, page.c_str()), "load link page") || !settle("start") ||
        !pump_for(std::chrono::milliseconds(300)) || !click(ELARIS_LADYBIRD_MOD_SHIFT) ||
        !pump_for(std::chrono::seconds(2)))
        return false;
    if (events.peeks != 1) {
        std::cerr << "a Shift-click did not open Peek exactly once: " << events.peeks << '\n';
        return false;
    }
    if (events.title != "start") {
        std::cerr << "a Shift-click on a link also followed it in the page it is on\n";
        return false;
    }
    if (!click(0) || !settle("followed")) {
        std::cerr << "a plain click did not follow the link\n";
        return false;
    }
    return true;
}

bool extension_lifecycle(ElarisLadybird*& bridge, Events& events, char const* package, char const* resources,
                         std::string const& profile) {
    auto wait = [&](bool const& condition, char const* step) {
        auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(10);
        while (!condition && std::chrono::steady_clock::now() < deadline) {
            if (!check(elaris_ladybird_pump(bridge), "pump"))
                break;
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
        if (!condition)
            std::cerr << step << " failed, last title " << events.title << '\n';
        return condition;
    };
    ElarisLadybirdView* tab{};
    if (!check(elaris_ladybird_create_view(bridge, 2, &tab), "create tab"))
        return false;
    // The extensions page installs through one call that answers with the list and what the user is asked.
    auto manage = [&](ElarisExtensionManagement action, char const* argument, uint64_t request) {
        char* text{};
        if (!check(elaris_ladybird_manage_extensions(bridge, action, argument, request, &text), "manage extensions"))
            return std::string{};
        std::string json = text;
        elaris_ladybird_free_string(text);
        return json;
    };
    auto request_of = [](std::string const& json) -> uint64_t {
        auto prompt = json.find("\"kind\":\"install\"");
        auto request = json.find("\"request\":", prompt);
        return prompt == std::string::npos || request == std::string::npos ? 0 : std::stoull(json.substr(request + 10));
    };
    auto install = [&](ElarisExtensionManagement answer) {
        auto asked = request_of(manage(ELARIS_EXTENSION_INSTALL, package, 0));
        if (!asked)
            return false;
        auto done = manage(answer, nullptr, asked);
        // An answered install is not asked again.
        return !done.empty() && done.find("\"prompt\"") == std::string::npos;
    };
    if (!check(elaris_ladybird_set_visible(tab, 0), "hide tab") || !install(ELARIS_EXTENSION_ANSWER_DECLINE) ||
        events.serial || !install(ELARIS_EXTENSION_ANSWER_ACCEPT) || events.serial ||
        !wait(events.installed_icon, "installed icon while the web tab is hidden") ||
        !check(elaris_ladybird_set_visible(tab, 1), "show tab") || !wait(events.icon, "toolbar icon"))
        return false;
    // An install that nobody answers is declined, so the web can't install one, and a bad package is a notice.
    auto missing = manage(ELARIS_EXTENSION_INSTALL, "/nonexistent/extension.xpi", 0);
    if (missing.find("\"kind\":\"notice\"") == std::string::npos || request_of(missing))
        return false;
    // The list names the extension with what it may do, and a disabled one still lists, to enable again.
    auto listed = manage(ELARIS_EXTENSION_LIST, nullptr, 0);
    if (listed.find("\"enabled\":true") == std::string::npos || listed.find("\"permissions\"") == std::string::npos)
        return false;
    elaris_ladybird_destroy_view(tab);
    elaris_ladybird_destroy(bridge);
    bridge = nullptr;
    events = {};
    // Keep the installed package and UUID, but restore the legacy list without package approval.
    namespace fs = std::filesystem;
    auto directory = fs::path(profile) / "data" / "Extensions";
    auto packages = fs::directory_iterator(directory / "Installed");
    if (packages == fs::directory_iterator{})
        return false;
    auto uuid = packages->path().stem().string();
    std::ofstream legacy(directory / "InstalledExtensions.json");
    legacy << R"({"extensions":[{"id":"toolbar@example.com","name":"Elaris fixture","version":"1","uuid":")" << uuid
           << R"(","enabled":true}]})";
    legacy.close();
    if (!legacy || !check(elaris_ladybird_create(resources, profile.c_str(), on_event, &events, &bridge), "upgrade") ||
        !check(elaris_ladybird_create_view(bridge, 2, &tab), "tab after upgrade"))
        return false;
    auto blocked = [](std::string const& json) {
        return json.find("\"can_review\":true") != std::string::npos &&
               json.find("\"loaded\":false") != std::string::npos &&
               json.find("\"load_error\":\"Review this extension before it can run.") != std::string::npos;
    };
    auto review = [&] { return request_of(manage(ELARIS_EXTENSION_REVIEW, "toolbar@example.com", 0)); };
    if (!blocked(manage(ELARIS_EXTENSION_LIST, nullptr, 0)) || events.serial)
        return false;
    auto declined = review();
    if (!declined || !blocked(manage(ELARIS_EXTENSION_ANSWER_DECLINE, nullptr, declined)) || events.serial)
        return false;
    auto accepted = review();
    if (!accepted || events.serial ||
        manage(ELARIS_EXTENSION_ANSWER_ACCEPT, nullptr, accepted).find("\"loaded\":true") == std::string::npos ||
        !wait(events.icon, "reviewed icon"))
        return false;
    elaris_ladybird_destroy_view(tab);
    elaris_ladybird_destroy(bridge);
    bridge = nullptr;
    events = {};
    if (!check(elaris_ladybird_create(resources, profile.c_str(), on_event, &events, &bridge), "restart") ||
        !check(elaris_ladybird_create_view(bridge, 2, &tab), "new tab after restart") ||
        !wait(events.icon, "restored icon"))
        return false;

    // The same load serial gives neither a private view nor a different persistent session an action.
    auto root = fs::path(profile) / "other";
    fs::create_directories(root);
    fs::permissions(root, fs::perms::owner_all);
    uint64_t session{};
    ElarisLadybirdView* other{};
    ElarisLadybirdView* private_tab{};
    if (!check(elaris_ladybird_create_private_view(bridge, 4, &private_tab), "private tab") ||
        !check(elaris_ladybird_open_session_at(bridge, (root / "Identity-data").c_str(),
                                               (root / "Identity-cache").c_str(), &session),
               "other session") ||
        !check(elaris_ladybird_session_view(bridge, session, 5, &other), "other tab") || events.isolated_event ||
        elaris_ladybird_extension(private_tab, ELARIS_EXTENSION_CLICK, events.serial) == 0 ||
        elaris_ladybird_extension(other, ELARIS_EXTENSION_REMOVE, events.serial) == 0 ||
        !shields_isolate_sessions(bridge, tab, private_tab, session))
        return false;
    elaris_ladybird_destroy_view(private_tab);
    ElarisLadybirdView* sidebar{};
    if (!check(elaris_ladybird_set_focus(tab, 1), "focus sidebar owner") ||
        !check(elaris_ladybird_extension_command(tab, "Alt+Shift+Y"), "open sidebar") || !events.sidebar ||
        !check(elaris_ladybird_adopt_extension_sidebar(bridge, 2, events.sidebar, 7, &sidebar), "adopt sidebar") ||
        !sidebar || !check(elaris_ladybird_resize(sidebar, 360, 400, 1), "resize sidebar") ||
        !wait(events.sidebar_loaded, "sidebar content") ||
        !check(elaris_ladybird_extension_command(tab, "Alt+Shift+Y"), "close sidebar") ||
        !wait(events.sidebar_closed, "sidebar closed"))
        return false;
    elaris_ladybird_destroy_view(sidebar);
    elaris_ladybird_destroy_view(other);

    elaris_ladybird_watch_extension_windows(bridge);
    uint64_t tabs[] = {2};
    int32_t bounds[] = {20, 30, 900, 700};
    if (!check(elaris_ladybird_report_window(bridge, 101, tabs, 1, 0, 0, bounds, 0, 0, 1, 0, 0, 0), "owner window"))
        return false;
    ElarisLadybirdView* popup{};
    if (!check(elaris_ladybird_extension(tab, ELARIS_EXTENSION_CLICK, events.serial), "click extension") ||
        !events.popup ||
        !check(elaris_ladybird_adopt_popup(bridge, 2, events.popup, 3, &popup), "adopt extension popup") || !popup ||
        !wait(events.popup_loaded, "popup page") || !wait(events.popup_sized, "popup size"))
        return false;
    ElarisLadybirdMouseEvent press{};
    press.type = ELARIS_LADYBIRD_MOUSE_DOWN;
    press.x = 20;
    press.y = 10;
    press.button = ELARIS_LADYBIRD_BUTTON_PRIMARY;
    press.buttons = ELARIS_LADYBIRD_BUTTON_PRIMARY;
    press.click_count = 1;
    auto release = press;
    release.type = ELARIS_LADYBIRD_MOUSE_UP;
    release.buttons = 0;
    if (!check(elaris_ladybird_set_focus(popup, 1), "focus popup") ||
        !check(elaris_ladybird_mouse_event(popup, &press), "press") ||
        !check(elaris_ladybird_mouse_event(popup, &release), "release") ||
        !wait(events.expanded, "resize after click") || !wait(events.popup_copied, "extension popup clipboard write"))
        return false;
    auto requested = [&](char const* kind) {
        if (!wait(events.window_requested, kind))
            return false;
        events.window_requested = false;
        return events.window_json.find(std::string{"\"kind\":\""} + kind + "\"") != std::string::npos;
    };
    if (!requested("SetTabPinned") || events.window_json.find("\"tab\":2") == std::string::npos ||
        events.window_json.find("\"window\":101") == std::string::npos ||
        !check(elaris_ladybird_report_window(bridge, 101, tabs, 1, 1, 0, bounds, 0, 0, 1, 0, 0, 0), "pin owner tab"))
        return false;
    elaris_ladybird_window_request_done(bridge, events.window_request, nullptr, 0);
    if (!requested("OpenWindow") || events.window_json.find("sidebar.html") == std::string::npos ||
        events.window_json.find("\"popup\":true") == std::string::npos)
        return false;
    ElarisLadybirdView* popout{};
    uint64_t popout_tabs[] = {8};
    int32_t frame[] = {10, 20, 420, 520};
    auto report = [&](bool closing) {
        return check(elaris_ladybird_report_window(bridge, 102, popout_tabs, 1, 0, 0, frame, 0, 1, 0, closing, 0, 0),
                     "popup window");
    };
    if (!check(elaris_ladybird_create_view(bridge, 8, &popout), "create popout") || !report(false))
        return false;
    elaris_ladybird_window_request_done(bridge, events.window_request, nullptr, 102);
    frame[2] = 480;
    if (!requested("ChangeWindow") || events.window_json.find("\"window\":102") == std::string::npos ||
        events.window_json.find("\"width\":480") == std::string::npos || !report(false))
        return false;
    elaris_ladybird_window_request_done(bridge, events.window_request, nullptr, 0);
    if (!requested("RemoveWindow") || !report(true))
        return false;
    elaris_ladybird_destroy_view(popout);
    elaris_ladybird_window_request_done(bridge, events.window_request, nullptr, 0);
    if (!wait(events.windows_completed, "extension window promises"))
        return false;
    // A background page has no related view. Focus is still on the popup.
    auto& app = WebView::Application::the();
    auto opened = app.open_blank_new_tab(Web::HTML::ActivateTab::Yes, nullptr, WebView::Application::MayBePrivate::No);
    ElarisLadybirdView* child{};
    if (!opened.has_value() || !events.source_request ||
        !check(elaris_ladybird_adopt_popup(bridge, 2, events.source_request, 6, &child), "adopt background tab") ||
        !opened->on_activate_tab_and_window)
        return false;
    opened->on_activate_tab_and_window();
    if (events.activated != 6 || !opened->on_screen_wake_lock_state_changed)
        return false;
    opened->on_screen_wake_lock_state_changed(Web::ScreenWakeLockState::Acquired);
    opened->on_screen_wake_lock_state_changed(Web::ScreenWakeLockState::Released);
    if (!events.wake_acquired || !events.wake_released)
        return false;
    elaris_ladybird_destroy_view(child);
    app.show_extension_notice("Fixture"_string, "First"_string);
    auto first = events.notice;
    app.show_extension_notice("Fixture"_string, "Second"_string);
    if (!first || events.notice != first || elaris_ladybird_extension(tab, ELARIS_EXTENSION_DISMISS, first) ||
        events.notice == first || elaris_ladybird_extension(tab, ELARIS_EXTENSION_DISMISS, events.notice))
        return false;
    elaris_ladybird_destroy_view(popup);
    auto login = fs::path(profile) / "login.html";
    std::ofstream(login) << R"(<form><input name="username"><input name="password" type="password"></form>
        <script>
            document.addEventListener("dragover", event => {
                event.preventDefault();
                if (document.title === "Drag started") document.title = "Drag over";
            });
            document.addEventListener("drop", async event => {
                event.preventDefault();
                const file = event.dataTransfer.files[0];
                if (file && file.name === "drop.txt" && await file.text() === "payload")
                    document.title = "File received";
                else if (file && file.name === "next.txt" && await file.text() === "next")
                    document.title = "Next file received";
                else if (!file && event.dataTransfer.getData("text/plain") === "internal")
                    document.title = "Internal drop";
            });
            const source = document.createElement("div");
            source.draggable = true;
            source.style = "position:fixed;left:10px;top:100px;width:90px;height:60px";
            source.ondragstart = event => {
                event.dataTransfer.setData("text/plain", "internal");
                document.title = "Drag started";
            };
            document.body.append(source);
            const values = {};
            document.addEventListener("input", ({target}) => values[target.name] = target.value);
            document.addEventListener("change", () => {
                if (values.username === "example" && values.password === "fixture")
                    document.title = "Login filled";
            });
            let copied = false;
            document.addEventListener("click", async () => {
                if (copied) {
                    await navigator.clipboard.write([new ClipboardItem({
                        "text/html": new Blob(["<b>formatted</b>"], {type: "text/html"})
                    })]);
                    const field = document.querySelector("input");
                    field.setCustomValidity("Check this field");
                    field.reportValidity();
                    return;
                }
                await navigator.clipboard.writeText("web page");
                copied = true;
                document.title = "Page wrote";
            });
        </script>)";
    if (!check(elaris_ladybird_set_focus(tab, 1), "focus login tab") ||
        !check(elaris_ladybird_resize(tab, 400, 300, 1), "resize login tab") ||
        !check(elaris_ladybird_load(tab, ("file://" + login.string()).c_str()), "load login") ||
        !wait(events.picker_ready, "inline login picker") ||
        !check(elaris_ladybird_mouse_event(tab, &press), "press login") ||
        !check(elaris_ladybird_mouse_event(tab, &release), "choose login") ||
        !wait(events.picker_copied, "inline extension clipboard write") ||
        !wait(events.login_filled, "fill username and password") ||
        !check(elaris_ladybird_mouse_event(tab, &press), "press page") ||
        !check(elaris_ladybird_mouse_event(tab, &release), "click page") ||
        !wait(events.page_wrote, "ordinary page clipboard write") ||
        !wait(events.page_copied, "ordinary page clipboard event") || !events.picker_copied ||
        !check(elaris_ladybird_mouse_event(tab, &press), "press rich copy") ||
        !check(elaris_ladybird_mouse_event(tab, &release), "click rich copy") ||
        !wait(events.rich_copy, "HTML clipboard event") || !wait(events.validation, "form validation message"))
        return false;
    auto path = (fs::path(profile) / "drop.txt").string();
    std::ofstream(path) << "payload";
    auto preview_paths = path + '\0' + (fs::path(profile) / "another.txt").string();
    for (auto stage : {ELARIS_LADYBIRD_FILE_DRAG_START, ELARIS_LADYBIRD_FILE_DRAG_MOVE}) {
        auto preview = Elaris::files_for_drag(stage, {preview_paths.data(), preview_paths.size()});
        if (preview.size() != 2) {
            return false;
        }
        for (auto const& file : preview) {
            auto const& data = file.file_or_contents();
            if (!file.name().is_empty() || file.last_modified().has_value() || !data.has<ByteBuffer>() ||
                !data.get<ByteBuffer>().is_empty()) {
                return false;
            }
        }
    }
    auto drag = [&](ElarisLadybirdFileDragType stage, bool files) {
        return check(elaris_ladybird_file_drag_event(tab, stage, 210, 150, 0,
                                                     files ? reinterpret_cast<uint8_t const*>(path.data()) : nullptr,
                                                     files ? path.size() : 0),
                     "file drag");
    };
    if (!drag(ELARIS_LADYBIRD_FILE_DRAG_START, true) || !drag(ELARIS_LADYBIRD_FILE_DRAG_MOVE, false) ||
        !drag(ELARIS_LADYBIRD_FILE_DRAG_END, false) || !drag(ELARIS_LADYBIRD_FILE_DRAG_DROP, true) ||
        !wait(events.file_dropped, "file contents dropped on page"))
        return false;
    if (!drag(ELARIS_LADYBIRD_FILE_DRAG_START, true) || !drag(ELARIS_LADYBIRD_FILE_DRAG_MOVE, false)) {
        return false;
    }
    path = (fs::path(profile) / "next.txt").string();
    std::ofstream(path) << "next";
    if (!drag(ELARIS_LADYBIRD_FILE_DRAG_DROP, true) || !wait(events.next_file_dropped, "drop during file preview")) {
        return false;
    }
    press.y = 120;
    auto move = press;
    move.type = ELARIS_LADYBIRD_MOUSE_MOVE;
    move.button = 0;
    move.x = 65;
    release.x = 250;
    release.y = 120;
    if (!check(elaris_ladybird_mouse_event(tab, &press), "press drag source") ||
        !check(elaris_ladybird_mouse_event(tab, &move), "start internal drag") ||
        !wait(events.drag_started, "internal dragstart"))
        return false;
    move.x = release.x;
    if (!check(elaris_ladybird_mouse_event(tab, &move), "move to target") ||
        !wait(events.drag_over, "internal dragover") ||
        !check(elaris_ladybird_mouse_event(tab, &release), "release drag") ||
        !wait(events.internal_drop, "internal drag data"))
        return false;
    if (!extension_frame_is_transparent(bridge, tab) || !shift_click_peeks_without_following(bridge, events, tab))
        return false;
    auto removed = check(elaris_ladybird_extension(tab, ELARIS_EXTENSION_REMOVE, events.serial), "remove extension") &&
                   !events.serial;
    elaris_ladybird_destroy_view(tab);
    return removed;
}

} // namespace

int main(int argc, char** argv) {
    apply_dev_options_from_environment();
    if (argc != 5) {
        std::cerr << "usage: elaris_ladybird_engine_features RESOURCE_DIR PROFILE_DIR PDF_FILE EXTENSION\n";
        return 2;
    }

    Events events;
    ElarisLadybird* bridge = nullptr;
    auto profile_dir = std::filesystem::absolute(argv[2]).string();
    // Restore disabled metadata without trying to execute a missing package.
    auto extension_dir = std::filesystem::path(profile_dir) / "data" / "Extensions";
    std::filesystem::create_directories(extension_dir);
    std::ofstream metadata(extension_dir / "InstalledExtensions.json");
    metadata << R"({"extensions":[{"id":"fixture@example.com","enabled":false,)"
                R"("uuid":"c4ccfc3f-bc74-45d1-94b8-37410ef506c3"}]})";
    metadata.close();
    if (!metadata)
        return 1;
    // Exercise Ladybird's default destination in a fresh folder even after an interrupted run.
    auto downloads = profile_dir + "/Downloads-XXXXXX";
    if (!mkdtemp(downloads.data()) || setenv("XDG_DOWNLOAD_DIR", downloads.c_str(), 1) != 0) {
        std::cerr << "could not isolate the default Downloads directory\n";
        return 1;
    }
    if (!check(elaris_ladybird_create(argv[1], profile_dir.c_str(), on_event, &events, &bridge), "initialize"))
        return 1;
    // The fixture package is unsigned, and the pinned engine rejects those unless this is on. The setting is
    // saved in the profile, so the restart in the lifecycle test keeps it.
    constexpr auto unsigned_extensions = WebView::ConfigVariableID::AllowUnsignedExtensions;
    WebView::Application::settings().set_config_variable(unsigned_extensions, JsonValue{true});

    auto installed = WebView::Application::extension_registry().installed();
    bool restored = installed.size() == 1 && !installed.first().enabled && !installed.first().is_loaded;
    if (!restored)
        std::cerr << "the disabled extension was not restored safely\n";
    bool passed = restored && site_compatibility_loads() && pdf_opens_and_saves(bridge, events, argv[3], downloads) &&
                  content_blocker_settings_apply(bridge) && custom_content_blocker_filters_apply(bridge) &&
                  shared_filters_match_rules(bridge, events, profile_dir) &&
                  extension_lifecycle(bridge, events, argv[4], argv[1], profile_dir);
    elaris_ladybird_destroy(bridge);
    std::filesystem::remove_all(profile_dir);
    return passed ? 0 : 1;
}
