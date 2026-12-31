#include <algorithm>
#include <arpa/inet.h>
#include <atomic>
#include <cctype>
#include <chrono>
#include <csignal>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <fcntl.h>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>
#include <map>
#include <memory>
#include <mutex>
#include <netinet/in.h>
#include <optional>
#include <spawn.h>
#include <string>
#include <string_view>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <thread>
#include <unistd.h>
#include <utility>
#include <vector>

#include "../src/private_downloads.h"
#include "../src/session_directory.h"
#include "dev_options.h"
#include "private_session.h"

using namespace std::chrono_literals;
extern char** environ;

struct DownloadState {
    uint64_t id{};
    int32_t status{};
    uint64_t bytes{};
    uint64_t total{};
    bool has_total{};
    std::string url;
    std::string filename;
    std::string destination;
    std::string error;
    bool can_resume{};
};

struct Events {
    std::map<uint64_t, DownloadState> downloads;
    std::map<uint64_t, std::map<uint64_t, DownloadState>> session_downloads;
    /* Downloads the bridge marked private, which only private windows list. */
    std::map<uint64_t, DownloadState> private_downloads;
    std::map<uint64_t, std::string> titles;
    std::map<uint64_t, uint64_t> frames;
    std::map<uint64_t, uint64_t> callbacks;
    std::map<uint64_t, uint64_t> prompts;
    std::map<uint64_t, std::pair<uint64_t, std::string>> download_prompts;
    std::map<uint64_t, uint64_t> authentication;
    std::map<uint64_t, uint64_t> dialogs;
    std::map<uint64_t, uint64_t> popups;
    std::map<uint64_t, int> discarded;
    /* What each clear of browsing data reported, by request. */
    std::map<uint64_t, int> cleared;
    bool saw_unknown_length{};
};

static void on_event(void* context, ElarisLadybirdEvent const* event) {
    auto& events = *static_cast<Events*>(context);
    ++events.callbacks[event->view_id];
    if (event->kind == ELARIS_LADYBIRD_AUTHENTICATION)
        events.authentication[event->view_id] = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_POPUP)
        events.popups[event->view_id] = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_DISCARD)
        events.discarded[event->view_id] = event->value;
    if (event->kind == ELARIS_LADYBIRD_BROWSING_DATA_CLEARED)
        events.cleared[event->request_id] = event->value;
    if (event->kind == ELARIS_LADYBIRD_PAGE_DIALOG)
        events.dialogs[event->view_id] = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_PERMISSION_PROMPT)
        events.prompts[event->view_id] = event->request_id;
    if (event->kind == ELARIS_LADYBIRD_DOWNLOAD_PROMPT)
        events.download_prompts[event->view_id] = {event->request_id, event->text};
    if (event->kind == ELARIS_LADYBIRD_TITLE) {
        events.titles[event->view_id] = event->text ? event->text : "";
        return;
    }
    if (event->kind == ELARIS_LADYBIRD_FRAME) {
        ++events.frames[event->view_id];
        return;
    }
    if (event->kind != ELARIS_LADYBIRD_DOWNLOAD)
        return;
    DownloadState state{
        .id = event->download_id,
        .status = event->download_status,
        .bytes = event->bytes_downloaded,
        .total = event->total_bytes,
        .has_total = event->has_total_bytes != 0,
        .url = event->text ? event->text : "",
        .filename = event->selection ? event->selection : "",
        .destination = event->destination ? event->destination : "",
        .error = event->error ? event->error : "",
        .can_resume = (event->value & 2) != 0,
    };
    events.saw_unknown_length |= state.status == ELARIS_LADYBIRD_DOWNLOAD_IN_PROGRESS && !state.has_total;
    if (event->request_id) {
        events.session_downloads[event->request_id][state.id] = std::move(state);
        return;
    }
    auto& store = (event->value & 1) ? events.private_downloads : events.downloads;
    store[state.id] = std::move(state);
}

#include "download_smoke/http_fixture.inc"

static bool check(int32_t result, char const* operation) {
    if (result == 0)
        return true;
    std::cerr << operation << " failed: " << elaris_ladybird_last_error() << '\n';
    return false;
}

template <typename Predicate>
static bool pump_until(ElarisLadybird* bridge, Predicate predicate, std::chrono::seconds timeout = 30s) {
    auto deadline = std::chrono::steady_clock::now() + timeout;
    while (!predicate()) {
        if (std::chrono::steady_clock::now() >= deadline || !check(elaris_ladybird_pump(bridge), "pump"))
            return false;
        std::this_thread::sleep_for(4ms);
    }
    return true;
}

static bool start(ElarisLadybird* bridge, std::string const& url, char const* filename, uint64_t& id) {
    return check(elaris_ladybird_start_download(bridge, url.c_str(), filename, &id), "start download");
}

static bool finished(Events const& events, uint64_t id, int32_t status) {
    auto it = events.downloads.find(id);
    return it != events.downloads.end() && it->second.status == status;
}

static bool has_temporary_download(std::filesystem::path const& directory, uintmax_t minimum_bytes = 0) {
    std::error_code error;
    std::filesystem::directory_iterator entry(directory, error);
    std::filesystem::directory_iterator end;
    while (!error && entry != end) {
        if (entry->path().extension() == ".download") {
            if (!minimum_bytes)
                return true;
            std::error_code size_error;
            auto size = entry->file_size(size_error);
            if (!size_error && size >= minimum_bytes)
                return true;
        }
        entry.increment(error);
    }
    return false;
}

#include "download_smoke/private_downloads.inc"
#include "download_smoke/private_recovery.inc"

static bool test_remote_page_cannot_navigate_to_local_file(ElarisLadybird* bridge, Events& events,
                                                           std::filesystem::path const& test_root) {
    using View = std::unique_ptr<ElarisLadybirdView, decltype(&elaris_ladybird_destroy_view)>;
    auto secret_file = test_root / "file-boundary-secret.html";
    {
        std::ofstream secret(secret_file);
        secret << "<!doctype html><title>Local file secret</title>";
        if (!secret) {
            std::cerr << "could not create local file boundary fixture\n";
            return false;
        }
    }

    ElarisLadybirdView* raw_view = nullptr;
    if (!check(elaris_ladybird_create_view(bridge, 207, &raw_view), "create local file boundary view"))
        return false;
    View view(raw_view, elaris_ladybird_destroy_view);
    auto file_url = "file://" + std::filesystem::absolute(secret_file).generic_string();
    auto page = "data:text/html,<title>File boundary</title><script>"
                "setTimeout(()=>location.href='" +
                file_url + "',0);setTimeout(()=>document.title='File navigation blocked',500)</script>";
    events.titles.erase(207);
    if (!check(elaris_ladybird_load(view.get(), page.c_str()), "load local file boundary page"))
        return false;

    auto settled = pump_until(
        bridge,
        [&] { return events.titles[207] == "File navigation blocked" || events.titles[207] == "Local file secret"; },
        5s);
    std::error_code error;
    std::filesystem::remove(secret_file, error);
    if (!settled) {
        std::cerr << "local file boundary navigation did not settle\n";
        return false;
    }
    if (events.titles[207] != "File navigation blocked") {
        std::cerr << "a remote renderer navigated to a local file\n";
        return false;
    }
    return true;
}

static bool click_link(ElarisLadybirdView* link_view) {
    ElarisLadybirdMouseEvent click{};
    click.type = ELARIS_LADYBIRD_MOUSE_DOWN;
    click.x = 42;
    click.y = 20;
    click.button = ELARIS_LADYBIRD_BUTTON_PRIMARY;
    click.buttons = ELARIS_LADYBIRD_BUTTON_PRIMARY;
    click.click_count = 1;
    bool passed = check(elaris_ladybird_mouse_event(link_view, &click), "press link");
    click.type = ELARIS_LADYBIRD_MOUSE_UP;
    click.buttons = 0;
    return passed && check(elaris_ladybird_mouse_event(link_view, &click), "release link");
}

static bool prompted_link(ElarisLadybird* bridge, ElarisLadybirdView* view, Events& events,
                          std::filesystem::path const& destination, std::string const& name,
                          std::string const& expected, std::filesystem::path const& saved_path) {
    auto before = events.downloads.size();
    events.download_prompts.erase(98);
    if (!click_link(view) || !pump_until(bridge, [&] { return events.download_prompts.contains(98); })) {
        std::cerr << "no Save prompt for " << name << '\n';
        return false;
    }
    auto [request, suggested] = events.download_prompts.at(98);
    if (!request || suggested != name || events.downloads.size() != before) {
        std::cerr << "unexpected Save prompt or download started before approval: " << suggested << '\n';
        return false;
    }
    if (!check(elaris_ladybird_reply_to_download(view, request, destination.c_str()), "choose path") ||
        !pump_until(bridge, [&] {
            return std::any_of(events.downloads.begin(), events.downloads.end(), [&](auto const& entry) {
                return entry.second.destination == saved_path.string() &&
                       entry.second.status == ELARIS_LADYBIRD_DOWNLOAD_COMPLETED;
            });
        }))
        return false;
    std::ifstream file(saved_path, std::ios::binary);
    std::string saved((std::istreambuf_iterator<char>(file)), {});
    return saved == expected && events.downloads.size() == before + 1;
}

#include "download_smoke/persistent_session.inc"
#include "download_smoke/service_workers.inc"

// The parent keeps the same origin alive while each child starts a fresh engine.
static bool restart_probe(char** argv, std::string origin) {
    std::string profile = (std::filesystem::canonical(argv[2]) / "sessions").string();
    std::filesystem::create_directories(profile);
    for (std::string phase :
         {"permissions", "seed", "outside-clear", "read", "crashwrite", "recover", "interrupt", "resume", "clear",
          "verify", "clear-cache", "clear-cache-control", "replace", "replace-control"}) {
        std::cerr << "Starting session phase: " << phase << '\n';
        char* args[]{argv[0], argv[1], profile.data(), origin.data(), phase.data(), nullptr};
        pid_t pid{};
        int status{};
        if (posix_spawn(&pid, argv[0], nullptr, nullptr, args, environ) || waitpid(pid, &status, 0) != pid ||
            !WIFEXITED(status) ||
            WEXITSTATUS(status) != (phase == "interrupt"    ? interrupted_after_fence
                                    : phase == "crashwrite" ? interrupted_in_write
                                                            : 0)) {
            std::cerr << "Persistent session probe failed during " << phase << " status " << status << '\n';
            return false;
        }
        if (phase == "seed") {
            auto data = std::filesystem::path(profile) / "data";
            for (auto file : {"Ladybird.db", "FileSystem/Index.db"}) {
                auto first = data / "Identity-1" / file;
                auto second = data / "Identity-2" / file;
                if (!std::filesystem::is_regular_file(first) || !std::filesystem::is_regular_file(second) ||
                    std::filesystem::equivalent(first, second)) {
                    std::cerr << "sessions do not each have their own " << file << '\n';
                    return false;
                }
            }
            std::filesystem::create_directory_symlink(data / "Identity-1", data / "Identity-3");
        }
    }
    return true;
}

static bool directory_probe(char* executable, std::filesystem::path const& fixture) {
    namespace fs = std::filesystem;
    auto path = fixture / "Identity-42";
    Elaris::SessionDirectory owner;
    if (!owner.acquire(path))
        return false;
    std::string name = path.string();
    char flag[] = "--try-lock";
    char* args[]{executable, flag, name.data(), nullptr};
    pid_t child{};
    int status{};
    if (posix_spawn(&child, executable, nullptr, nullptr, args, environ) || waitpid(child, &status, 0) != child ||
        !WIFEXITED(status) || WEXITSTATUS(status) != 0)
        return false;
    auto moved = fixture / "moved";
    fs::rename(path, moved);
    fs::create_directory(path);
    fs::permissions(path, fs::perms::owner_all);
    auto sentinel = path / "keep";
    std::ofstream(sentinel) << "unrelated";
    if (owner.clear_cache() || !fs::exists(sentinel))
        return false;
    fs::rename(path, fixture / "replacement");
    fs::rename(moved, path);
    auto outside = fixture / "replacement" / "keep";
    fs::create_hard_link(outside, path / "alias");
    if (owner.clear_cache() || !fs::exists(outside))
        return false;
    fs::remove(path / "alias");
    fs::create_directory_symlink(fixture / "replacement", path / "alias");
    if (owner.clear_cache() || !fs::exists(outside))
        return false;
    fs::remove(path / "alias");
    fs::create_directory(path / "owned");
    std::ofstream(path / "owned" / "file") << "cache";
    if (!owner.clear_cache() || !fs::is_empty(path) || !fs::exists(outside))
        return false;
    // Another user could rename a directory above the root while stores reopen files by path.
    auto open_parent = fixture / "open-parent";
    fs::create_directory(open_parent);
    fs::permissions(open_parent, fs::perms::owner_all | fs::perms::group_write | fs::perms::others_write);
    Elaris::SessionDirectory exposed;
    if (exposed.acquire(open_parent / "Identity-43") || fs::exists(open_parent / "Identity-43"))
        return false;
    // Sticky stops others renaming entries they do not own, so it vouches only for this user's entries.
    struct stat sticky{}, mine{}, theirs{}, closed_directory{};
    sticky.st_uid = ::geteuid();
    sticky.st_mode = S_IFDIR | 01777;
    mine.st_uid = ::geteuid();
    theirs.st_uid = ::geteuid() + 1;
    closed_directory.st_uid = ::geteuid();
    closed_directory.st_mode = S_IFDIR | 0755;
    if (!Elaris::SessionDirectory::trusts_ancestor(sticky, &mine) ||
        Elaris::SessionDirectory::trusts_ancestor(sticky, &theirs) ||
        !Elaris::SessionDirectory::trusts_ancestor(closed_directory, &theirs))
        return false;
    sticky.st_mode = S_IFDIR | 0777;
    if (Elaris::SessionDirectory::trusts_ancestor(sticky, &mine))
        return false;
    fs::permissions(open_parent, fs::perms::owner_all);
    Elaris::SessionDirectory closed;
    return closed.acquire(open_parent / "Identity-43");
}

int main(int argc, char** argv) {
    if (argc == 3 && std::string_view(argv[1]) == "--try-lock") {
        Elaris::SessionDirectory contender;
        return contender.acquire(argv[2]) ? 1 : 0;
    }
    if (argc == 5)
        setenv("ELARIS_TEST_LOCATION", "1", 1);
    apply_dev_options_from_environment();
    if (argc == 5) {
        Events events;
        ElarisLadybird* bridge{};
        if (!check(elaris_ladybird_create(argv[1], argv[2], on_event, &events, &bridge), "session engine"))
            return 1;
        auto downloads = std::filesystem::path(argv[2]) / "Downloads";
        std::filesystem::create_directories(downloads);
        if (!check(elaris_ladybird_set_download_directory(bridge, downloads.c_str()), "isolate session downloads"))
            return 1;
        if (std::string_view(argv[4]).starts_with("service-")) {
            bool ok = service_worker_probe(bridge, events, argv[3], argv[4]);
            elaris_ladybird_destroy(bridge);
            return ok ? 0 : 1;
        }
        if (std::string_view(argv[4]).starts_with("kill-")) {
            auto destination = std::filesystem::path(std::getenv("ELARIS_TEST_DESTINATION"));
            bool ok = kill_child(bridge, argv[3], argv[4], argv[2], destination);
            elaris_ladybird_destroy(bridge);
            return ok ? 0 : 1;
        }
        if (std::string_view(argv[4]) == "tls" || std::string_view(argv[4]) == "proxy" ||
            std::string_view(argv[4]) == "replace" || std::string_view(argv[4]) == "replace-control" ||
            std::string_view(argv[4]).starts_with("clear-cache") || std::string_view(argv[4]) == "permissions" ||
            std::string_view(argv[4]) == "outside-clear") {
            bool ok = persistent_probe(bridge, events, argv[3], argv[4], argv[2]);
            elaris_ladybird_destroy(bridge);
            return ok ? 0 : 1;
        }
        uint64_t alias{};
        bool refused = std::string_view(argv[4]) == "seed" || elaris_ladybird_test_open_session(bridge, 3, &alias) != 0;
        if (!refused)
            std::cerr << argv[4] << " opened a session through a symlinked root\n";
        bool ok = refused && persistent_probe(bridge, events, argv[3], argv[4], argv[2]);
        elaris_ladybird_destroy(bridge);
        // Every session names its own directory, so a file in the default profile's has left its session.
        bool leaked = !std::filesystem::is_empty(downloads);
        auto own = std::filesystem::path(argv[2]) / "Downloads-b";
        bool saved = std::filesystem::is_directory(own) && !std::filesystem::is_empty(own);
        if (ok && (leaked || !saved))
            std::cerr << argv[4] << " session downloads: leaked=" << leaked << " saved=" << saved << '\n';
        return ok && !leaked && saved ? 0 : 1;
    }
    if (argc != 3) {
        std::cerr << "usage: elaris_ladybird_download_smoke RESOURCE_DIR ISOLATED_TEST_ROOT\n";
        return 2;
    }

    auto root = std::filesystem::weakly_canonical(std::filesystem::absolute(argv[2]));
    auto profile = root / "profile";
    auto downloads_dir = root / "Downloads";
    auto home = std::getenv("HOME");
    std::error_code filesystem_error;
    if (home) {
        auto user_downloads = std::filesystem::weakly_canonical(std::filesystem::path(home) / "Downloads");
        auto relative = root.lexically_relative(user_downloads);
        if (relative.empty() || *relative.begin() != "..") {
            std::cerr << "download smoke root is inside the user's Downloads directory\n";
            return 1;
        }
    }
    if (profile == downloads_dir) {
        std::cerr << "download smoke paths are not isolated\n";
        return 1;
    }
    std::filesystem::remove_all(root, filesystem_error);
    if (filesystem_error) {
        std::cerr << "could not clear isolated download smoke root: " << filesystem_error.message() << '\n';
        return 1;
    }
    std::filesystem::create_directories(downloads_dir, filesystem_error);
    if (filesystem_error) {
        std::cerr << "could not create isolated Downloads directory: " << filesystem_error.message() << '\n';
        return 1;
    }
    std::filesystem::create_directories(profile, filesystem_error);
    if (filesystem_error) {
        std::cerr << "could not create isolated profile directory: " << filesystem_error.message() << '\n';
        return 1;
    }

    HttpFixture fixture;
    if (!fixture.valid()) {
        std::cerr << fixture.error() << '\n';
        return 1;
    }
    std::cerr << "Starting download smoke: directory ownership\n";
    if (!directory_probe(argv[0], root)) {
        std::cerr << "Session directory ownership failure\n";
        return 1;
    }
    std::cerr << "Starting download smoke: download termination recovery\n";
    if (!deferred_private_cleanup(root)) {
        std::cerr << "Private download deferred cleanup failure\n";
        return 1;
    }
    if (!kill_probe(argv, fixture.url(""), root)) {
        std::cerr << "Private download termination recovery failure\n";
        return 1;
    }
    if (!restart_probe(argv, fixture.url("")) || !fixture.saw_session_download() || fixture.crossed_connection())
        return 1;
    if (!service_worker_restart_probe(argv, fixture.url("")))
        return 1;
    std::cerr << "Starting download smoke: private and ordinary downloads\n";
    // Directories an earlier process left: one nobody holds, one a live owner holds, one that is not ours.
    namespace fs = std::filesystem;
    auto private_root = profile / "cache" / "PrivateDownloads";
    fs::create_directories(profile / "cache");
    Elaris::PrivateDownloads live;
    if (!live.create(private_root)) {
        std::cerr << "could not create a live private generation\n";
        return 1;
    }
    g_live_generation = live.path();
    std::ofstream(live.path() / "held.download") << "live";
    auto abandoned = private_root / "Private-abandoned";
    auto foreign = private_root / "Unrelated";
    fs::create_directory(abandoned);
    fs::create_directory(foreign);
    fs::permissions(abandoned, fs::perms::owner_all);
    fs::permissions(foreign, fs::perms::owner_all);
    std::ofstream(abandoned / "left.download") << "abandoned";
    std::ofstream(foreign / "keep") << "unrelated";
    fs::create_symlink(foreign, private_root / "Private-link");
    Events events;
    ElarisLadybird* bridge = nullptr;
    if (!check(elaris_ladybird_create(argv[1], profile.c_str(), on_event, &events, &bridge), "initialize") ||
        !check(elaris_ladybird_set_download_directory(bridge, downloads_dir.c_str()), "isolate Downloads"))
        return 1;

    if (fs::exists(abandoned) || !fs::exists(live.path() / "held.download") || !fs::exists(foreign / "keep") ||
        !fs::is_symlink(private_root / "Private-link")) {
        std::cerr << "recovery removed a live or unrelated directory, or kept an abandoned one\n";
        return 1;
    }
    fs::remove(private_root / "Private-link");
    fs::remove(live.path() / "held.download");
    (void)live.remove(private_root);
    g_live_generation.clear();
    bool passed = test_remote_page_cannot_navigate_to_local_file(bridge, events, root) &&
                  test_private_session(bridge, fixture, events, downloads_dir) &&
                  test_private_transfers(bridge, fixture, events, downloads_dir);
    auto personal = downloads_dir / "personal.77.12345678-1234-1234-1234-123456789012.download";
    std::ofstream(personal) << "user file";
    std::filesystem::last_write_time(personal, std::filesystem::file_time_type::clock::now() - 48h);
    uint64_t unsafe_id{};
    passed = passed && start(bridge, fixture.url("/small"), "../../unsafe.txt", unsafe_id) &&
             pump_until(bridge, [&] { return finished(events, unsafe_id, ELARIS_LADYBIRD_DOWNLOAD_COMPLETED); });
    if (!std::filesystem::remove(personal)) {
        std::cerr << "Default downloader removed an unrelated file\n";
        passed = false;
    }
    auto unsafe = events.downloads[unsafe_id];
    if (passed &&
        (unsafe.filename != "unsafe.txt" || std::filesystem::path(unsafe.destination).parent_path() != downloads_dir ||
         !std::filesystem::exists(unsafe.destination))) {
        std::cerr << "unsafe filename escaped the isolated destination or did not complete\n";
        passed = false;
    }

    uint64_t duplicate_one{};
    uint64_t duplicate_two{};
    passed = passed && start(bridge, fixture.url("/large"), "same.bin", duplicate_one) &&
             start(bridge, fixture.url("/large"), "same.bin", duplicate_two) && pump_until(bridge, [&] {
                 return finished(events, duplicate_one, ELARIS_LADYBIRD_DOWNLOAD_COMPLETED) &&
                        finished(events, duplicate_two, ELARIS_LADYBIRD_DOWNLOAD_COMPLETED);
             });
    if (passed && events.downloads[duplicate_one].destination == events.downloads[duplicate_two].destination) {
        std::cerr << "duplicate downloads overwrote one another\n";
        passed = false;
    }

    uint64_t unknown_id{};
    passed = passed && start(bridge, fixture.url("/unknown"), "unknown.bin", unknown_id) &&
             pump_until(bridge, [&] { return finished(events, unknown_id, ELARIS_LADYBIRD_DOWNLOAD_COMPLETED); });
    if (passed && !events.saw_unknown_length) {
        std::cerr << "unknown content length was never reported as unknown\n";
        passed = false;
    }

    ElarisLadybirdView* link_view = nullptr;
    if (passed)
        passed = check(elaris_ladybird_create_view(bridge, 98, &link_view), "create download link tab") &&
                 check(elaris_ladybird_resize(link_view, 640, 480, 1), "size download link tab") &&
                 check(elaris_ladybird_load(link_view, fixture.url("/link-page").c_str()), "load download link page") &&
                 pump_until(bridge, [&] { return events.titles[98] == "Download Link" && events.frames[98] > 0; });
    if (passed)
        passed = click_link(link_view);
    uint64_t link_download_id{};
    if (passed)
        passed = pump_until(bridge, [&] {
            for (auto const& [id, state] : events.downloads) {
                if (state.url.find("/link-file") != std::string::npos &&
                    state.status == ELARIS_LADYBIRD_DOWNLOAD_COMPLETED) {
                    link_download_id = id;
                    return true;
                }
            }
            return false;
        });
    if (passed && events.downloads[link_download_id].filename != "link-suggested.txt") {
        std::cerr << "download attribute filename did not reach the download observer\n";
        passed = false;
    }
    if (passed) {
        elaris_ladybird_set_download_prompt(link_view, 1);
        auto chosen = root / "renamed.txt";
        std::ofstream(chosen) << "mine";
        passed = prompted_link(bridge, link_view, events, chosen, "link-suggested.txt", std::string(65536, 'x'),
                               root / "renamed (1).txt") &&
                 fs::file_size(chosen) == 4;
        auto frames = events.frames[98];
        auto pdf = root / "renamed.pdf";
        passed = passed && check(elaris_ladybird_load(link_view, fixture.url("/blob-page").c_str()), "load blob") &&
                 pump_until(bridge, [&] { return events.titles[98] == "Blob ready" && events.frames[98] > frames; }) &&
                 prompted_link(bridge, link_view, events, pdf, "viewer.pdf", "%PDF-1.7\nfixture", pdf);
        elaris_ladybird_set_download_prompt(link_view, 0);
    }
    if (passed) {
        // The PDF viewer names a saved file after the response's suggested filename, not its address.
        constexpr auto name = "Invoice March.pdf";
        ElarisLadybirdKeyEvent save{ELARIS_LADYBIRD_KEY_PRESS, ELARIS_LADYBIRD_KEY_CHARACTER, ELARIS_LADYBIRD_MOD_CTRL,
                                    's', 0};
        passed = check(elaris_ladybird_set_focus(link_view, 1), "focus PDF viewer") &&
                 check(elaris_ladybird_load(link_view, fixture.url("/inline-pdf").c_str()), "load inline PDF") &&
                 pump_until(bridge, [&] { return events.titles[98] == name; }) &&
                 check(elaris_ladybird_key_event(link_view, &save), "press Save shortcut");
        save.type = ELARIS_LADYBIRD_KEY_RELEASE;
        passed =
            passed && check(elaris_ladybird_key_event(link_view, &save), "release Save shortcut") &&
            pump_until(bridge, [&] {
                return std::any_of(events.downloads.begin(), events.downloads.end(), [&](auto const& entry) {
                    return entry.second.filename == name && entry.second.status == ELARIS_LADYBIRD_DOWNLOAD_COMPLETED;
                });
            });
        if (!passed)
            std::cerr << "the PDF viewer ignored the suggested filename; title '" << events.titles[98] << "'\n";
    }
    if (link_view)
        elaris_ladybird_destroy_view(link_view);

    uint64_t missing_id{};
    passed = passed && start(bridge, fixture.url("/missing"), "missing.bin", missing_id) &&
             pump_until(bridge, [&] { return finished(events, missing_id, ELARIS_LADYBIRD_DOWNLOAD_FAILED); });
    if (passed && events.downloads[missing_id].error.empty()) {
        std::cerr << "failed download did not report an error\n";
        passed = false;
    }
    if (passed &&
        (std::filesystem::exists(events.downloads[missing_id].destination) || has_temporary_download(downloads_dir))) {
        std::cerr << "failed download left a final or temporary file behind\n";
        passed = false;
    }

    uint64_t cancelled_id{};
    passed = passed && start(bridge, fixture.url("/slow"), "cancelled.bin", cancelled_id) && pump_until(bridge, [&] {
                 auto it = events.downloads.find(cancelled_id);
                 return it != events.downloads.end() && it->second.status == ELARIS_LADYBIRD_DOWNLOAD_IN_PROGRESS &&
                        it->second.bytes > 0;
             });
    if (passed) {
        bool found_partial = false;
        for (auto const& entry : fs::directory_iterator(downloads_dir)) {
            if (entry.path().extension() != ".download")
                continue;
            found_partial = true;
            uint64_t conflict{};
            if (elaris_ladybird_start_download_to(bridge, fixture.url("/small").c_str(), entry.path().c_str(),
                                                  &conflict) == 0) {
                std::cerr << "a Save request claimed another transfer's partial file\n";
                passed = false;
            }
        }
        passed = passed && found_partial;
    }
    if (passed)
        passed = check(elaris_ladybird_cancel_download(bridge, cancelled_id), "cancel download") &&
                 pump_until(bridge, [&] { return finished(events, cancelled_id, ELARIS_LADYBIRD_DOWNLOAD_CANCELLED); });
    if (passed && (std::filesystem::exists(events.downloads[cancelled_id].destination) ||
                   has_temporary_download(downloads_dir))) {
        std::cerr << "cancelled download left a final or temporary file behind\n";
        passed = false;
    }

    ElarisLadybirdView* view = nullptr;
    if (passed)
        passed = check(elaris_ladybird_create_view(bridge, 99, &view), "create download source tab") &&
                 check(elaris_ladybird_load(view, fixture.url("/slow-attachment").c_str()), "load attachment URL") &&
                 pump_until(bridge, [&] {
                     return std::any_of(events.downloads.begin(), events.downloads.end(), [](auto const& entry) {
                         auto const& state = entry.second;
                         return state.url.find("/slow-attachment") != std::string::npos &&
                                state.status == ELARIS_LADYBIRD_DOWNLOAD_IN_PROGRESS && state.bytes > 0;
                     });
                 });
    uint64_t attachment_id{};
    if (passed) {
        for (auto const& [id, state] : events.downloads) {
            if (state.url.find("/slow-attachment") != std::string::npos) {
                attachment_id = id;
                break;
            }
        }
        elaris_ladybird_destroy_view(view);
        passed =
            pump_until(bridge, [&] { return finished(events, attachment_id, ELARIS_LADYBIRD_DOWNLOAD_COMPLETED); });
        if (passed && events.downloads[attachment_id].filename != "page-suggested.txt") {
            std::cerr << "Content-Disposition filename did not reach the download observer\n";
            passed = false;
        }
    } else if (view) {
        elaris_ladybird_destroy_view(view);
    }

    uint64_t ranged_id{};
    auto ranged_path = downloads_dir / "ranged.bin";
    passed = passed &&
             check(elaris_ladybird_start_download_to(bridge, fixture.url("/resumable").c_str(), ranged_path.c_str(),
                                                     &ranged_id),
                   "start chosen download") &&
             pump_until(bridge, [&] {
                 auto it = events.downloads.find(ranged_id);
                 return it != events.downloads.end() && it->second.can_resume && it->second.bytes > 0;
             });
    passed = passed && check(elaris_ladybird_pause_download(bridge, ranged_id, 1), "pause download") &&
             pump_until(bridge, [&] { return finished(events, ranged_id, ELARIS_LADYBIRD_DOWNLOAD_PAUSED); });
    if (passed)
        std::ofstream(ranged_path) << "arrived during transfer";
    passed = passed && check(elaris_ladybird_pause_download(bridge, ranged_id, 0), "resume download") &&
             pump_until(bridge, [&] { return finished(events, ranged_id, ELARIS_LADYBIRD_DOWNLOAD_COMPLETED); });
    if (passed) {
        auto const& ranged = events.downloads[ranged_id];
        std::error_code error;
        auto size = std::filesystem::file_size(ranged.destination, error);
        if (error || size != 8U * 1024U * 1024U || ranged.destination != (downloads_dir / "ranged (1).bin").string() ||
            fs::file_size(ranged_path) != std::string_view("arrived during transfer").size()) {
            std::cerr << "a paused and resumed download did not finish whole: " << size << " bytes\n";
            passed = false;
        }
    } else if (ranged_id) {
        auto const& ranged = events.downloads[ranged_id];
        std::cerr << "a resumable download did not pause and resume: status " << ranged.status << ", can resume "
                  << ranged.can_resume << ", " << ranged.bytes << " bytes, error '" << ranged.error << "'\n";
    }

    uint64_t shutdown_id{};
    if (passed)
        passed = start(bridge, fixture.url("/slow"), "shutdown.bin", shutdown_id) &&
                 pump_until(bridge,
                            [&] {
                                auto it = events.downloads.find(shutdown_id);
                                return it != events.downloads.end() &&
                                       it->second.status == ELARIS_LADYBIRD_DOWNLOAD_IN_PROGRESS &&
                                       it->second.bytes > 0;
                            }) &&
                 check(elaris_ladybird_cancel_active_downloads(bridge), "cancel on shutdown") &&
                 pump_until(bridge, [&] { return finished(events, shutdown_id, ELARIS_LADYBIRD_DOWNLOAD_CANCELLED); });
    if (passed && has_temporary_download(downloads_dir)) {
        std::cerr << "shutdown cancellation left a temporary file behind\n";
        passed = false;
    }

    // Keep the first pause unwritable through destruction. The second must still be saved without an explicit close.
    uint64_t session{}, blocked{}, recovered{};
    auto pause_session_download = [&](char const* name, uint64_t& id) {
        auto& transfers = events.session_downloads[session];
        return check(elaris_ladybird_session_start_download_to(bridge, session, fixture.url("/resumable").c_str(),
                                                               (root / name).c_str(), &id),
                     "start session transfer") &&
               pump_until(bridge, [&] { return transfers[id].can_resume && transfers[id].bytes > 0; }) &&
               check(elaris_ladybird_pause_session_download(bridge, session, id, 1), "pause session transfer") &&
               pump_until(bridge, [&] { return transfers[id].status == ELARIS_LADYBIRD_DOWNLOAD_PAUSED; });
    };
    passed = passed && check(elaris_ladybird_test_open_session(bridge, 1, &session), "open shutdown session") &&
             check(elaris_ladybird_test_block_download_writes(bridge, session, true), "block both saves") &&
             pause_session_download("blocked.bin", blocked) && pause_session_download("recovered.bin", recovered);

    uint64_t destroy_id{};
    if (passed)
        passed = start(bridge, fixture.url("/slow"), "destroy.bin", destroy_id) && pump_until(bridge, [&] {
                     auto it = events.downloads.find(destroy_id);
                     return it != events.downloads.end() && it->second.status == ELARIS_LADYBIRD_DOWNLOAD_IN_PROGRESS &&
                            it->second.bytes > 0;
                 });

    passed =
        passed && check(elaris_ladybird_test_block_download_writes(bridge, session, false), "unblock saves") &&
        check(elaris_ladybird_test_block_download_writes(bridge, session, true, blocked), "keep first save blocked");
    if (passed) {
        auto final_path = std::filesystem::path(events.downloads[destroy_id].destination);
        elaris_ladybird_destroy(bridge);
        bridge = nullptr;
        if (!elaris_ladybird_test_only_saved_download((profile / "data/Identity-1/Ladybird.db").c_str(), recovered)) {
            std::cerr << "shutdown did not save only the recovered download and its request context\n";
            passed = false;
        }
        if (!finished(events, destroy_id, ELARIS_LADYBIRD_DOWNLOAD_CANCELLED) || std::filesystem::exists(final_path) ||
            has_temporary_download(downloads_dir)) {
            std::cerr << "destroying the bridge did not safely cancel the active download\n";
            passed = false;
        }
    }

    if (bridge)
        elaris_ladybird_destroy(bridge);
    std::filesystem::remove_all(root, filesystem_error);
    return passed ? 0 : 1;
}
