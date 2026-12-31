#if defined(AK_OS_MACOS)
// Work that another thread hands to the owner thread. The owner clears `live` before it tears down what the work uses,
// so work that runs later does nothing.
struct OwnerLink {
    NonnullRefPtr<Core::WeakEventLoopReference> loop = Core::EventLoop::current_weak();
    bool live{true};
};

static void post_to_owner(std::shared_ptr<OwnerLink> const& link, AK::Function<void()> work) {
    auto owner = link->loop->take();
    if (!owner)
        return;
    owner->deferred_invoke([link, work = AK::move(work)] {
        if (link->live)
            work();
    });
    owner->wake();
}
#endif

class ElarisWebView final : public WebView::HeadlessWebView {
  public:
    static AK::ErrorOr<AK::NonnullOwnPtr<ElarisWebView>>
    create(Core::AnonymousBuffer theme, Web::DevicePixelSize size, WebView::BrowsingSession& session,
           WebView::CanonicalTraversable* popup, WebView::ViewImplementation* owner, Optional<u64> sidebar_window) {
        auto view = AK::adopt_own(*new ElarisWebView(AK::move(theme), size, session));
        view->m_extension_sidebar_window = sidebar_window;
        if (owner) {
            view->m_is_extension_popup = true;
            view->set_owner_view(*owner);
        }
        if (popup)
            TRY(view->initialize_tab(Web::HTML::VisibilityState::Visible, *popup));
        else
            TRY(view->initialize_tab(Web::HTML::VisibilityState::Visible));
#if defined(AK_OS_LINUX) && defined(USE_VULKAN_DMABUF_IMAGES)
        view->set_gpu_frames(s_gpu_frames_requested);
#else
        view->set_presents_from_cpu_memory(true);
#endif
        return view;
    }

    using WebView::ViewImplementation::browser_ui_load_url;

    void record_blocked_request(URL::URL const& url, StringView kind) override {
        if (kind == "Document"sv)
            blocked_document = url;
        ++blocked_requests;
        if (!log_blocks)
            return;
        auto host = url.serialized_host();
        if (host.is_empty() || host.length() > 255)
            return;
        if (blocked_log.size() == 32)
            blocked_log.pop_front();
        blocked_log.push_back(MUST(String::formatted("{} · {}", kind, host)));
    }

    void clear_blocked_requests() override {
        blocked_requests = 0;
        blocked_log.clear();
        log_blocks = false;
    }

    Optional<URL::URL> blocked_document;
    uint64_t blocked_requests{};
    bool log_blocks{};
    std::deque<String> blocked_log;

    void detach_sidebar() {
        m_navigation_listeners.clear();
    }

    void set_viewport(Web::DevicePixelSize size, double device_pixel_ratio) {
        m_device_pixel_ratio = device_pixel_ratio;
        reset_viewport_size(size);
    }

#if defined(AK_OS_MACOS)
    ~ElarisWebView() override {
        m_resize_link->live = false;
        if (page_host())
            WebView::PageHost::destroy(view_id());
    }

    void set_hosts_remote_layer(bool enabled) {
        if (enabled == (page_host() != nullptr))
            return;
        if (!enabled) {
            WebView::PageHost::destroy(view_id());
            if (on_remote_layer)
                on_remote_layer(0);
            return;
        }
        WebView::PageHost::create(
            view_id(),
            {
                .on_remote_layer_change =
                    [this](auto handle) {
                        if (on_remote_layer)
                            on_remote_layer(
                                handle.kind == Compositing::RemoteLayerHostKind::CoreAnimationContext ? handle.id : 0);
                    },
                .on_synchronized_resize_frame_held = Elaris::resize_frame_held,
                .on_synchronized_resize_committed = Elaris::resize_committed,
            });
        auto* host = WebView::PageHost::find(view_id());
        host->add_view(*this);
        host->show_view(this);
    }

    void resize_hosted_view(u64 id, int width, int height, double scale) {
        auto token = Elaris::claim_resize(id, width, height, [link = m_resize_link, this](uint64_t token) {
            post_to_owner(link, [this, token] {
                if (auto* host = page_host())
                    host->commit_synchronized_resize(token);
                else
                    Elaris::resize_committed(token);
            });
        });
        if (token && page_host())
            page_host()->begin_synchronized_resize(token);
        set_viewport({width, height}, scale);
        if (!token)
            return;
        if (auto* host = page_host())
            host->await_synchronized_resize_frame(token, {width, height});
        else
            Elaris::resize_frame_held(token);
    }
#endif

    Gfx::IntRect damage() const {
        return m_damage;
    }
    void clear_damage() {
        m_damage = {};
    }
    uint64_t serial() const {
        return m_serial;
    }

#if defined(AK_OS_LINUX)
    // Presents frames in dmabufs for the host's GPU to read in place. The Compositor may paint into a backing store
    // again only once the host has read the frame in it, which the host reports.
    bool set_gpu_frames(bool enabled) {
        // Switching to bitmaps does not release GPU buffers still in use by either renderer.
        // Keep tracking releases once GPU presentation has ever been enabled for this view.
        m_gpu_frames |= enabled;
        set_presents_from_cpu_memory(!enabled);
        return true;
    }
    bool gpu_frames() const {
        return m_gpu_frames;
    }

    // Lets the Compositor paint into the backing stores of frames up to `read_serial` again.
    void release_read(uint64_t read_serial) {
        m_read_serial = std::max(m_read_serial, read_serial);
        auto const done = [&](auto const& held) { return held.frame_serial <= m_read_serial; };
        for (auto const& held : m_held_stores) {
            if (done(held))
                ViewImplementation::release_backing_store(held.bitmap_id);
        }
        std::erase_if(m_held_stores, done);
    }

    // A shrinking page keeps its two backing stores for seconds. The host holds on to a frame in one of them, so the
    // page could not paint its new layout. The exact size makes the Compositor allocate new ones. It does not while it
    // renders a frame, so ask again until a frame has the size.
    void fit_backing_stores() {
        WebView::Application::the().update_compositor_viewport(page().compositor_context_id(),
                                                               viewport_size().to_type<int>(), m_device_pixel_ratio);
    }

    // For a few frames after a resize the Compositor still gives frames the old size.
    bool shows_frame_of_its_size() {
        auto frame = backing_stores().displayed_frame();
        return frame.has_value() && frame->size == viewport_size().to_type<int>();
    }

    // The host reads the displayed frame from its backing store from now on.
    void did_take_frame(i32 bitmap_id) {
        m_store_serials[bitmap_id] = m_serial;
    }

    uint64_t frame_serial_of_store(i32 bitmap_id) const {
        auto it = m_store_serials.find(bitmap_id);
        return it == m_store_serials.end() ? 0 : it->second;
    }
#endif
#if defined(AK_OS_MACOS)
    // Shows frames to the host as GPU surfaces: each is copied on the GPU into a surface of the blitter's, which the
    // host samples in place. The backing stores themselves are released as they would be for CPU reads.
    bool set_gpu_frames(bool enabled) {
        // The copy reads each frame on the GPU, after the Compositor's work to draw it, so the Compositor hands a frame
        // over once that work is scheduled rather than polling until it is done.
        set_presents_from_cpu_memory(!enabled);
        if (!enabled) {
            m_blitter.reset();
            return true;
        }
        if (!m_blitter)
            m_blitter = Elaris::FrameBlitter::create();
        return m_blitter != nullptr;
    }
    Elaris::FrameBlitter* blitter() const {
        return m_blitter.get();
    }
    // Each copy surface is as large as the page, so once the page stops painting only the one on screen is kept.
    void did_copy_frame() {
        if (!m_trim_timer) {
            m_trim_timer = Core::Timer::create_single_shot(BLITTER_IDLE_TRIM, [this] {
                if (m_blitter)
                    m_blitter->trim();
            });
        }
        m_trim_timer->restart();
    }
    bool gpu_frames() const {
        return m_blitter != nullptr;
    }
#endif

    // Called when whether the view can go back or forward changes.
    AK::Function<void()> on_navigation_state_change;
    AK::Function<void(WebView::ContextMenuRequest, Optional<URL::URL>)> on_menu;
    AK::Function<void(Web::Clipboard::SystemClipboardItem const&, bool)> on_copy;
    AK::Function<void(WebView::WebContentPage::NavigationFromPage, Web::HTML::ActivateTab)> on_open_tab;
    // Called on the owner thread each time the view presents a frame.
    AK::Function<void()> on_presented;
    // The Compositor's CoreAnimation context showing the view's frames, or 0 for none.
    AK::Function<void(u64)> on_remote_layer;

    void set_owner(WebView::ViewImplementation& owner) {
        set_owner_view(owner);
    }

    // Force dark for this view's pages, in place of Ladybird's process-wide setting. A private view always has
    // one; a view of another profile's session has one once its host has chosen.
    void set_force_dark_settings(bool enabled, AK::HashMap<AK::String, bool> overrides) {
        m_force_dark_chosen = true;
        m_force_dark_enabled = enabled;
        m_force_dark_overrides = AK::move(overrides);
        page().async_set_force_dark_settings(m_force_dark_enabled, m_force_dark_overrides);
    }

    bool force_dark_enabled() const {
        return m_force_dark_enabled;
    }
    size_t force_dark_override_count() const {
        return m_force_dark_overrides.size();
    }

    void set_private_force_dark_settings(bool enabled, AK::HashMap<AK::String, bool> overrides) {
        if (is_private() != WebView::IsPrivate::Yes)
            return;
        set_force_dark_settings(enabled, AK::move(overrides));
    }

    // The theme of this view's pages: open ones now, and each one a later navigation starts.
    void set_page_theme(Core::AnonymousBuffer theme) {
        m_page_theme = AK::move(theme);
        update_system_theme(m_page_theme);
    }

    Core::AnonymousBuffer system_theme() override {
        return m_page_theme;
    }

    // A page that starts after the display is set paces its frames to it, as Ladybird's Hub view does.
    void prepare_page_for_navigable(WebView::WebContentPage& page) override {
        HeadlessWebView::prepare_page_for_navigable(page);
        update_compositor_display_metadata(page);
        if (is_private() == WebView::IsPrivate::Yes || m_force_dark_chosen)
            page.async_set_force_dark_settings(m_force_dark_enabled, m_force_dark_overrides);
    }

    void insert_clipboard_item(Web::Clipboard::SystemClipboardItem item) override {
        auto& page = focused_navigable_host();
        auto extension = page.client().hosted_extension();
        bool activated = traversable().has_system_focus() && page.has_transient_user_activation();
        bool extension_copy =
            activated && extension && is_clipboard_data_written_by(item, extension->base_url().origin());
        if (on_copy && ((activated && !extension) || extension_copy || is_running_clipboard_command_on(page)))
            on_copy(item, extension_copy);
        HeadlessWebView::insert_clipboard_item(AK::move(item));
    }

    void did_request_context_menu(WebView::ContextMenuRequest request) override {
        if (m_menu_timeout)
            m_menu_timeout->stop();
        m_waiting_menu.reset();
        // A native menu snapshots its rows once. Wait only if the range is still being resolved.
        if (request.makes_link_to_highlight && !m_early_highlight_url.has_value()) {
            m_waiting_menu_id = m_context_menu_request_id;
            m_waiting_menu = std::make_unique<WebView::ContextMenuRequest>(AK::move(request));
            if (!m_menu_timeout)
                m_menu_timeout = Core::Timer::create_single_shot(AK::Duration::from_milliseconds(100),
                                                                 [this] { finish_waiting_menu(); });
            m_menu_timeout->start();
            return;
        }
        if (!request.makes_link_to_highlight)
            m_early_highlight_url.clear();
        if (on_menu)
            on_menu(AK::move(request), AK::move(m_early_highlight_url));
    }

    void did_make_link_to_highlight(Optional<URL::URL> url) override {
        // Ladybird clears the previous link before incrementing the menu ID. An empty callback
        // can also mean generation failed, so let the deadline resolve it under the correct ID.
        if (!url.has_value() || m_waiting_menu_id != m_context_menu_request_id)
            m_early_highlight_url = AK::move(url);
        else if (m_waiting_menu)
            finish_waiting_menu(AK::move(url));
    }

    WebView::ViewImplementation* create_view_for_new_tab_or_window(WebView::IsPrivate) override {
        return nullptr;
    }

    // Elaris decides which tabs sleep; Ladybird saves and restores what they hold.
    Function<void(u64)> on_discard_requested;

    // Sends a press or key that can open a page menu, so that `menu_opener` can name it when its menu arrives.
    // `press` is 0 for a key or an unnamed press. A page asks for the menu of an input before it finishes handling
    // that input, and asks for none if it cancels the input.
    void enqueue_menu_input(Web::InputEvent event, u64 press) {
        settle_menu_request();
        auto event_id = m_next_input_event_id;
        m_menu_inputs.push_back({press, event_id, event.has<Web::KeyEvent>()});
        enqueue_input_event(AK::move(event));
        // The view took the event for itself.
        if (m_next_input_event_id == event_id)
            m_menu_inputs.pop_back();
    }

    // Returns the ID the page finishes the event under, or none if the view took the event for itself.
    Optional<u64> enqueue_wheel(Web::MouseEvent event) {
        auto event_id = m_next_input_event_id;
        enqueue_input_event(AK::move(event));
        return m_next_input_event_id == event_id ? Optional<u64>{} : event_id;
    }

    // Takes every mouse event. A press can leave the queue unfinished when its page closes or the compositor dies, and
    // may still open a menu if it had reached the page. It stops counting once the page finishes a later event.
    void did_finish_mouse_event(u64 event_id) {
        settle_menu_request();
        std::erase_if(m_menu_inputs, [&](auto const& sent) {
            return sent.event_id == event_id || (sent.event_id < event_id && !is_pending(sent));
        });
    }

    struct MenuOpener {
        u64 press{}; // 0 when it is not known.
        bool is_key{};
    };

    // What opened the menu `on_menu` is reporting. Pages in different processes finish inputs in any order, so a menu
    // asked for while several were in flight is not credited to one press. Keys alone still mean a key opened it.
    MenuOpener menu_opener() const {
        if (m_context_menu_request_id == m_settled_menu_request)
            return m_settled_menu_opener;
        return {m_menu_inputs.size() == 1 ? m_menu_inputs.front().press : 0,
                !m_menu_inputs.empty() && std::ranges::all_of(m_menu_inputs, &MenuInput::is_key)};
    }

  private:
    std::unique_ptr<WebView::ContextMenuRequest> m_waiting_menu;
    u64 m_waiting_menu_id{};
    Optional<URL::URL> m_early_highlight_url;
    RefPtr<Core::Timer> m_menu_timeout;

    void finish_waiting_menu(Optional<URL::URL> highlight = {}) {
        m_menu_timeout->stop();
        auto menu = AK::move(m_waiting_menu);
        if (menu && m_waiting_menu_id == m_context_menu_request_id && on_menu)
            on_menu(AK::move(*menu), AK::move(highlight));
    }

    struct MenuInput {
        u64 press;
        u64 event_id;
        bool is_key;
    };
    // The inputs that may still ask for a menu.
    std::vector<MenuInput> m_menu_inputs;
    // The newest menu request whose opener is decided. Its menu can still be on its way.
    u64 m_settled_menu_request{};
    MenuOpener m_settled_menu_opener;

    bool is_pending(MenuInput const& sent) const {
        return m_pending_input_events.contains(
            [&](auto const& pending) { return Web::input_event_id(pending.event) == sent.event_id; });
    }

    // Decides the opener of the newest menu request from the inputs in flight, before that set changes.
    void settle_menu_request() {
        m_settled_menu_opener = menu_opener();
        m_settled_menu_request = m_context_menu_request_id;
        // Ladybird does not report a finished Menu key, which only leaves the queue.
        std::erase_if(m_menu_inputs, [&](auto const& sent) { return sent.is_key && !is_pending(sent); });
    }

#if defined(AK_OS_MACOS)
    std::shared_ptr<OwnerLink> m_resize_link = std::make_shared<OwnerLink>();
#endif
    Core::AnonymousBuffer m_page_theme;
    bool m_force_dark_chosen{};
    bool m_force_dark_enabled{};
    AK::HashMap<AK::String, bool> m_force_dark_overrides;

    void did_change_state() override {
        if (on_navigation_state_change)
            on_navigation_state_change();
    }

    bool supports_discarding() const override {
        return true;
    }

    void did_request_discard(u64 generation) override {
        if (on_discard_requested)
            on_discard_requested(generation);
    }

    ElarisWebView(Core::AnonymousBuffer theme, Web::DevicePixelSize size, WebView::BrowsingSession& session)
        : HeadlessWebView(theme, size, session), m_page_theme(AK::move(theme)) {}

#if defined(AK_OS_LINUX)
    void release_backing_store(i32 bitmap_id) override {
        // A replaced backing store is free once the host read the frame it took from it. A frame the host took and
        // never drew is covered by the next one it read.
        auto frame_serial = frame_serial_of_store(bitmap_id);
        m_store_serials.erase(bitmap_id);
        if (m_gpu_frames && bitmap_id >= 0 && frame_serial > m_read_serial)
            m_held_stores.push_back({bitmap_id, frame_serial});
        else
            ViewImplementation::release_backing_store(bitmap_id);
    }
#endif

    // The frame is on screen already; the host only hears that there is a new one.
    void did_present_frame_in_remote_layer(Gfx::IntSize, double) override {
        ++m_serial;
        if (on_ready_to_paint)
            on_ready_to_paint();
    }

    void did_accept_presented_backing_store(i32 bitmap_id, Gfx::IntRect damage_rect) override {
        m_damage = m_damage.is_empty() ? damage_rect : m_damage.united(damage_rect);
        ++m_serial;
#if defined(AK_OS_LINUX)
        m_store_serials.erase(bitmap_id);
#else
        (void)bitmap_id;
#endif
        if (on_presented)
            on_presented();
    }

    Gfx::IntRect m_damage;
    uint64_t m_serial{};
#if defined(AK_OS_MACOS)
    // How long a page goes without a new frame before its spare copy surfaces are freed.
    static constexpr auto BLITTER_IDLE_TRIM = AK::Duration::from_seconds(5);
    std::unique_ptr<Elaris::FrameBlitter> m_blitter;
    RefPtr<Core::Timer> m_trim_timer;
#endif
#if defined(AK_OS_LINUX)
    struct HeldStore {
        i32 bitmap_id;
        uint64_t frame_serial;
    };
    bool m_gpu_frames{};
    uint64_t m_read_serial{};
    // The frame the host took from each backing store, and the stores waiting for the host to read theirs.
    std::map<i32, uint64_t> m_store_serials;
    std::vector<HeldStore> m_held_stores;
#endif
};
