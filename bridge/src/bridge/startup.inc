// Ladybird finds its helper processes and resources relative to the directory the application runs from. A packaged
// Elaris keeps them beside its executable (macOS) or under its prefix's libexec (Linux), so use that layout when it is
// present. Development runs fall back to the build tree the bridge was compiled in.
static Optional<AK::ByteString> helper_directory() {
    auto executable = Core::System::current_executable_path();
    if (executable.is_error())
        return Optional<AK::ByteString>{ELARIS_LADYBIRD_HELPER_DIR};
    auto directory = AK::LexicalPath::dirname(executable.value());
    auto packaged = [](AK::ByteString const& candidate) {
#if defined(AK_OS_WINDOWS)
        return FileSystem::exists(AK::LexicalPath::join(candidate, "ladybird-render.exe"sv).string());
#else
        return FileSystem::exists(AK::LexicalPath::join(candidate, "ladybird-render"sv).string());
#endif
    };
    if (packaged(directory))
        return Optional<AK::ByteString>{directory};
    if (packaged(AK::LexicalPath::join(directory, ".."sv, "libexec"sv).string()))
        return Optional<AK::ByteString>{directory};
    return Optional<AK::ByteString>{ELARIS_LADYBIRD_HELPER_DIR};
}

extern "C" void elaris_ladybird_set_dev_options(uint32_t options) {
    s_dev_options = options;
}

extern "C" void elaris_ladybird_set_presentation_device(uint64_t device, uint64_t const* modifiers, size_t count) {
#if defined(AK_OS_LINUX)
#if defined(USE_VULKAN_DMABUF_IMAGES)
    s_presentation_gpu = Elaris::presentation_gpu(static_cast<dev_t>(device));
#else
    (void)device;
#endif
    s_presentation_modifiers.clear();
    if (modifiers) {
        for (size_t index = 0; index < count; ++index)
            s_presentation_modifiers.append(modifiers[index]);
    }
#else
    (void)device;
    (void)modifiers;
    (void)count;
#endif
}

extern "C" void elaris_ladybird_request_gpu_frames(int32_t requested) {
#if defined(AK_OS_LINUX)
    s_gpu_frames_requested = requested != 0;
#else
    // macOS views ask for GPU frames one by one (elaris_ladybird_set_gpu_frames).
    (void)requested;
#endif
}

static std::filesystem::path private_downloads_root();

extern "C" int32_t elaris_ladybird_create(char const* resource_dir, char const* profile_dir,
                                          ElarisLadybirdEventCallback callback, void* context,
                                          ElarisLadybird** out_bridge) {
    return elaris_ladybird_create_with_session(resource_dir, profile_dir, 0, callback, context, out_bridge);
}

extern "C" int32_t elaris_ladybird_create_with_session(char const* resource_dir, char const* profile_dir,
                                                       int32_t restore_session_cookies,
                                                       ElarisLadybirdEventCallback callback, void* context,
                                                       ElarisLadybird** out_bridge) {
    return elaris_ladybird_create_with_options(resource_dir, profile_dir, restore_session_cookies, 0, callback, context,
                                               out_bridge);
}

extern "C" int32_t elaris_ladybird_create_with_options(char const* resource_dir, char const* profile_dir,
                                                       int32_t restore_session_cookies, int32_t global_privacy_control,
                                                       ElarisLadybirdEventCallback callback, void* context,
                                                       ElarisLadybird** out_bridge) {
    if (out_bridge)
        *out_bridge = nullptr;
    if (!profile_dir || !out_bridge)
        return fail("profile_dir and out_bridge are required");
    if (s_application)
        return fail("Ladybird is already initialized in this process");
#if defined(AK_OS_WINDOWS)
    // The Rust host replaces LibMain. Keep Winsock initialized across engine restarts.
    struct WindowsRuntime {
        WindowsRuntime() {
            windows_init();
        }
        ~WindowsRuntime() {
            windows_shutdown();
        }
    };
    static WindowsRuntime runtime;
#endif
    if (s_event_loop_thread != std::thread::id{} && s_event_loop_thread != std::this_thread::get_id())
        return fail("Ladybird must be initialized on the event loop's original thread");
    if (!s_event_loop && Core::EventLoop::is_running()) {
        s_event_loop = &Core::EventLoop::current();
        s_event_loop_thread = std::this_thread::get_id();
    }

    if (resource_dir)
        WebView::s_ladybird_resource_root = resource_dir;
    s_download_directory_override.clear();
    if (s_dev_options & ELARIS_LADYBIRD_DEV_TEST_LOCATION) {
        Core::GeolocationProvider::set_provider_functions(
            []() -> ErrorOr<NonnullOwnPtr<Core::GeolocationProvider>> { return make<TestLocationProvider>(); },
            [] { return true; });
    }

    // Headless manual mode initializes Ladybird without starting its blocking execute() loop.
    AK::StringView arguments[]{
        "elaris"sv,
        "--headless=manual"sv,
        "--profile-path"sv,
        AK::StringView(profile_dir, std::char_traits<char>::length(profile_dir)),
    };
    // Emulated x86_64 containers cannot start the sandbox's file broker, so their tests opt out of it.
    AK::StringView sandbox_free_arguments[]{
        "elaris"sv,
        "--headless=manual"sv,
        "--profile-path"sv,
        AK::StringView(profile_dir, std::char_traits<char>::length(profile_dir)),
        "--disable-sandbox"sv,
    };
    bool const sandbox_free = (s_dev_options & ELARIS_LADYBIRD_DEV_SANDBOX_OFF) != 0;
    Main::Arguments main_arguments{
        0, nullptr, sandbox_free ? Span<AK::StringView>{sandbox_free_arguments} : Span<AK::StringView>{arguments}};
#ifdef ELARIS_BUILD_SMOKE_TESTS
    Vector<AK::StringView> fixture_arguments;
    if (auto* ca = ::getenv("ELARIS_TEST_CA")) {
        for (auto arg : main_arguments.strings)
            fixture_arguments.append(arg);
        fixture_arguments.append("--certificate"sv);
        fixture_arguments.append(AK::StringView(ca, std::strlen(ca)));
        main_arguments.strings = fixture_arguments.span();
    }
#endif
    auto privacy = global_privacy_control ? WebView::GlobalPrivacyControl::Yes : WebView::GlobalPrivacyControl::No;
    auto application =
        ElarisApplication::create(main_arguments, helper_directory(), restore_session_cookies != 0, privacy);
    if (application.is_error()) {
        if (Core::EventLoop::is_running()) {
            s_event_loop = &Core::EventLoop::current();
            s_event_loop_thread = std::this_thread::get_id();
        }
        return fail("Ladybird application initialization failed");
    }

    s_application = application.release_value();
    // Ladybird's platform initialization during create() resets the root from its own search, so set it again.
    if (resource_dir)
        WebView::s_ladybird_resource_root = resource_dir;
    s_event_loop = &Core::EventLoop::current();
    s_event_loop_thread = std::this_thread::get_id();
    // Pages receive gamepads from this source, which SDL starts only once a page asks for them.
    WebView::GamepadManager::the().set_source(make<Gamepad::SDLGamepadSource>(Gamepad::IgnoreSystemGamepads::No));
#if defined(ELARIS_HAS_TRANSLATOR)
    // The translator answers on the event loop, which only exists once the application does.
    s_application->set_translator(Ladybird::create_platform_translator());
#endif
    *out_bridge = new ElarisLadybird{
        .callback = callback,
        .context = context,
        .owner_thread = std::this_thread::get_id(),
        .views = {},
        .download_observer = nullptr,
        .next_request = 0,
        .permissions_initialized = false,
        .blocked_by_default = {},
        .session_blocked = {},
        .private_blocked = {},
        .private_force_dark_overrides = {},
        .session_force_dark = {},
        .focused_view = nullptr,
#if defined(AK_OS_MACOS)
        .media_link = nullptr,
        .media_controls = nullptr,
#endif
    };
    s_application->host = *out_bridge;
    s_application->set_media_session_platform_backend(make<PlaybackObserver>(**out_bridge));
    // What an earlier process left behind, found by its unheld lock and never by name or age.
    (void)Elaris::PrivateDownloads::recover(private_downloads_root());
#if defined(AK_OS_MACOS)
    auto* bridge = *out_bridge;
    bridge->media_link = std::make_shared<OwnerLink>();
    bridge->media_controls =
        Elaris::MediaControls::create([link = bridge->media_link, bridge](Elaris::MediaCommand command) {
            post_to_owner(link, [bridge, command] { media_command(*bridge, command); });
        });
#endif
    (*out_bridge)->download_observer =
        std::make_unique<ElarisDownloadObserver>(**out_bridge, s_application->file_downloader());
    return succeed();
}
