// An opt-in location source for the loopback permission smoke page.
class TestLocationProvider final : public Core::GeolocationProvider {
    AK_ALLOC_WITH_KMALLOC;

  public:
    ErrorOr<RequestId, Core::GeolocationError> request_current_position(SuccessCallback success,
                                                                        ErrorCallback) override {
        auto id = ++m_next_id;
        auto timer = Core::Timer::create_single_shot(AK::Duration::from_milliseconds(1),
                                                     [this, id, success = AK::move(success)] {
                                                         auto timer = m_pending.extract(id);
                                                         success({51.5, -0.12, 100.0, {}, {}, {}, {}});
                                                     });
        timer->start();
        m_pending.emplace(id, AK::move(timer));
        return id;
    }

    void cancel_current_position_request(RequestId id) override {
        m_pending.erase(id);
    }

    ErrorOr<WatchId, Core::GeolocationError> start_watching_position(SuccessCallback success,
                                                                     ErrorCallback error) override {
        return request_current_position(AK::move(success), AK::move(error));
    }

    void stop_watching_position(WatchId id) override {
        cancel_current_position_request(id);
    }
    Core::GeolocationAuthorization authorization() const override {
        return Core::GeolocationAuthorization::Authorized;
    }

  private:
    RequestId m_next_id{};
    std::map<RequestId, NonnullRefPtr<Core::Timer>> m_pending;
};

// The development and test switches the host set, if any. The bridge reads no environment variables itself.
static uint32_t s_dev_options = 0;

class DevelopmentCaptureAuthorizer final : public WebView::CaptureAuthorizer {
  public:
    explicit DevelopmentCaptureAuthorizer(AK::NonnullOwnPtr<WebView::CaptureAuthorizer> authorizer)
        : m_authorizer(AK::move(authorizer)) {}

    WebView::CaptureAuthorization authorization(WebView::CaptureDevice device) const override {
        if (device == WebView::CaptureDevice::Microphone)
            return WebView::CaptureAuthorization::Denied;
        return m_authorizer->authorization(device);
    }

    void request_authorization(WebView::CaptureDevice device,
                               AK::Function<void(WebView::CaptureAuthorization)> on_complete) override {
        if (device == WebView::CaptureDevice::Microphone) {
            on_complete(WebView::CaptureAuthorization::Denied);
            return;
        }
        m_authorizer->request_authorization(device, AK::move(on_complete));
    }

    void open_system_settings(WebView::CaptureDevice device) override {
        m_authorizer->open_system_settings(device);
    }

  private:
    AK::NonnullOwnPtr<WebView::CaptureAuthorizer> m_authorizer;
};

#if defined(AK_OS_LINUX)
// Whether the host asked for frames in GPU memory (elaris_ladybird_request_gpu_frames).
static bool s_gpu_frames_requested = false;
#if defined(USE_VULKAN_DMABUF_IMAGES)
static Elaris::PresentationGpu s_presentation_gpu;
#endif
static Vector<u64> s_presentation_modifiers;

// Whether the host asked for frames in GPU memory.
static bool gpu_frames_requested() {
    return s_gpu_frames_requested || (s_dev_options & ELARIS_LADYBIRD_DEV_GPU_FRAMES) != 0;
}
#endif

static thread_local std::string s_browser_shortcuts;

extern "C" void elaris_ladybird_set_browser_shortcuts(char const* shortcuts) {
    s_browser_shortcuts = shortcuts ? shortcuts : "";
}

class ElarisApplication final : public WebView::Application {
    WEB_VIEW_APPLICATION(ElarisApplication)

  public:
    ElarisLadybird* host{};
    bool reports_extension_bindings{};
    bool reports_extension_windows{};
    bool ui_places_tabs_in_windows() const override {
        return reports_extension_windows;
    }
    Vector<String> browser_shortcuts() const override {
        Vector<String> shortcuts;
        for (auto key : StringView{s_browser_shortcuts.data(), s_browser_shortcuts.size()}.split_view('\n'))
            shortcuts.append(String::from_utf8_with_replacement_character(key));
        return shortcuts;
    }
    void publish_extension_bindings();
    void extensions_did_change() override;
    void show_extension_install_prompt(WebView::ExtensionInstallPrompt const&) override;
    void show_extension_permission_prompt(WebView::ExtensionPermissionPrompt const&) override;
    void close_extension_permission_prompt(u64) override;
    void show_extension_notice(String const&, String const&) override;
    AK::OwnPtr<WebView::ExtensionPopup> create_extension_popup(WebView::ViewImplementation&, String) override;
    AK::OwnPtr<WebView::ExtensionSidebar> create_extension_sidebar(WebView::ViewImplementation&, u64, String) override;
    WebView::ExtensionToolbarIcons extension_icons{[this] { extensions_did_change(); }};
    void publish_extension_icons();
    Vector<u64> published_icons;
    ElarisLadybirdView* extension_target() const;
    struct PendingExtensionPrompt {
        ElarisExtensionPrompt kind;
        u64 request;
        String message;
    };
    std::deque<PendingExtensionPrompt> extension_prompts;
    void show_next_extension_prompt();
    void clear_extension_prompts();
    // What the extensions page is told of a call it made: an install to answer, or a notice. Set only while that
    // call runs, as the prompts it raises come before it returns.
    struct ManagerPrompt {
        bool install{};
        u64 request{};
        String message;
        bool active{};
    };
    ManagerPrompt* manager_prompt{};
    void prompt_extension(ElarisExtensionPrompt kind, u64 request, String const& message);
    void send_extensions(ElarisLadybirdView&);
    struct CachedPermissions {
        String version;
        bool update_pending;
        Optional<Vector<WebView::ExtensionPermissionGroup>> groups;
    };
    AK::HashMap<String, CachedPermissions> permission_cache;
    AK::JsonArray installed_extensions_json();

    ElarisApplication(Optional<AK::ByteString> helper_directory, bool restore_session_cookies,
                      WebView::GlobalPrivacyControl global_privacy_control)
        : WebView::Application(AK::move(helper_directory)), m_restore_session_cookies(restore_session_cookies),
          m_global_privacy_control(global_privacy_control) {
#if defined(AK_OS_MACOS)
        set_spell_checker(Elaris::make_spell_checker_macos());
#endif
    }
    bool host_manages_content_blocking() const override {
        return true;
    }
    // Ladybird opens a page's highlighted source in a blank tab. Elaris adopts it like a popup.
    Optional<WebView::ViewImplementation&>
    open_blank_new_tab(Web::HTML::ActivateTab, WebView::ViewImplementation const*, MayBePrivate) const override;

    // The host process is Elaris, not a Ladybird browser, so its own crashes are never captured or reported.
    bool captures_browser_crashes() const override {
        return false;
    }
    Optional<bool> restore_session_cookies() const override {
        return m_restore_session_cookies;
    }
    // Ladybird has loaded its saved settings and registered the loader observer, but has not started extensions yet.
    void create_platform_actions() override {
        if (settings().global_privacy_control() != m_global_privacy_control)
            settings().set_global_privacy_control(m_global_privacy_control);
    }
    NonnullOwnPtr<WebView::NotificationBackend> create_notification_backend() override {
#if defined(AK_OS_MACOS)
        return Elaris::make_notification_backend_macos();
#elif defined(AK_OS_LINUX)
        return make<WebView::NotificationBackendFreedesktop>();
#else
        return WebView::Application::create_notification_backend();
#endif
    }

    NonnullOwnPtr<WebView::CaptureAuthorizer> create_capture_authorizer() override {
#if defined(AK_OS_MACOS)
        NonnullOwnPtr<WebView::CaptureAuthorizer> authorizer = make<Ladybird::CaptureAuthorizerMacOS>();
#else
        NonnullOwnPtr<WebView::CaptureAuthorizer> authorizer = WebView::Application::create_capture_authorizer();
#endif
        if (s_dev_options & ELARIS_LADYBIRD_DEV_MICROPHONE_DENIED)
            return make<DevelopmentCaptureAuthorizer>(AK::move(authorizer));
        return authorizer;
    }

    ErrorOr<AK::LexicalPath> default_path_for_downloaded_file(AK::ByteString const& file) const override;
#if defined(AK_OS_MACOS) || defined(AK_OS_LINUX)
    void resolve_external_url_handler(URL::URL const& url,
                                      WebView::ExternalURLHandlerCallback callback) const override {
        Elaris::resolve_external_url_handler(url, AK::move(callback));
    }
#endif
    void display_error_dialog(AK::StringView message) const override;

    bool supports_picture_in_picture() const override {
#if defined(AK_OS_MACOS)
        return true;
#else
        return false;
#endif
    }
    AK::OwnPtr<WebView::PictureInPictureWindow>
    create_picture_in_picture_window(WebView::WebContentPage& requesting_page,
                                     WebView::CanonicalTraversable& traversable, Gfx::IntSize video_size) override;

  private:
    bool const m_restore_session_cookies;
    WebView::GlobalPrivacyControl const m_global_privacy_control;

    void open_navigation_in_new_tab(Web::HTML::PreparedNavigationDescriptor, Web::HTML::ActivateTab,
                                    WebView::ViewImplementation const*) const override;
    Core::EventLoop& create_platform_event_loop() override;

    bool should_coordinate_browser_process() const override {
        return false;
    }

    // Pulling past a scroller's edge and springing back needs to know when the fingers lift, which the host reports
    // with each scroll's gesture phase. Hosts report it from macOS touchpads.
    bool platform_scrolls_elastically() const override {
#if defined(AK_OS_MACOS)
        return true;
#else
        return false;
#endif
    }

    // Only macOS sends the momentum scroll events that keep a flick gliding after the fingers lift. Elsewhere the
    // Compositor synthesizes that momentum itself.
    bool platform_reports_scroll_momentum() const override {
#if defined(AK_OS_MACOS)
        return true;
#else
        return false;
#endif
    }

#if defined(AK_OS_LINUX)
    // Prefer layouts advertised by Wayland. Without feedback keep the linear layout Rune can import.
    Vector<u64> platform_presentation_drm_format_modifiers() const override {
        if (!gpu_frames_requested())
            return {};
        if (!s_presentation_modifiers.is_empty())
            return s_presentation_modifiers;
        return {0 /* DRM_FORMAT_MOD_LINEAR */};
    }

#if defined(USE_VULKAN_DMABUF_IMAGES)
    // The Compositor paints on the GPU the window system presents on, as in Ladybird's own Linux UI, so the frames it
    // shares need no copy from another GPU.
    Optional<Gfx::GpuDeviceIdentity> platform_presentation_gpu_device() const override {
        return s_presentation_gpu.identity;
    }
    Optional<Gfx::DrmRenderNode> platform_presentation_render_node() const override {
        return s_presentation_gpu.render_node;
    }
#endif
#endif
};
