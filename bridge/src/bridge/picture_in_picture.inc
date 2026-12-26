#if defined(AK_OS_MACOS)
// Shows a view's Picture-in-Picture video in a floating panel. The view is a page of its own, and the panel shows the
// frames it presents. Input and size changes from the panel reach the owner thread, which owns the view.
class ElarisPictureInPictureWindow final : public WebView::PictureInPictureWindow {
  public:
    AK_ALLOC_WITH_KMALLOC;

    ElarisPictureInPictureWindow(ElarisLadybirdView& handle, Gfx::IntSize video_size)
        : m_handle(&handle), m_screen(Elaris::PictureInPicturePanel::screen_size()),
          m_size(initial_size(video_size, m_screen)), m_link(std::make_shared<OwnerLink>()) {
        report_page_close_of(*m_handle->view);

        Elaris::PictureInPicturePanel::Handlers handlers;
        handlers.on_mouse = [link = m_link, this](ElarisLadybirdMouseEvent event) {
            post_to_owner(link, [this, event] { elaris_ladybird_mouse_event(m_handle, &event); });
        };
        handlers.on_resize = [link = m_link, this](Gfx::IntSize size) {
            post_to_owner(link, [this, size] { apply_panel_size(size); });
        };
        m_panel = Elaris::PictureInPicturePanel::create(m_size, AK::move(handlers));
        m_scale = m_panel->scale();
        m_handle->view->set_viewport(device_size(m_size), m_scale);
        m_panel->configure(m_size, video_size, minimum_size(video_size), maximum_size(video_size, m_screen));

        m_handle->view->enable_picture_in_picture_controls();
        m_handle->view->on_picture_in_picture_control_activated = [this](Compositing::PictureInPictureControl control) {
            // Going back to the tab leaves the video playing there, as Ladybird's Qt frontend does.
            if (on_close)
                on_close(control == Compositing::PictureInPictureControl::BackToTab ? VideoKeepsPlaying::Yes
                                                                                    : VideoKeepsPlaying::No);
        };
        m_handle->view->on_presented = [this] { present_frame(); };
    }

    ~ElarisPictureInPictureWindow() override {
        m_link->live = false;
        m_panel = nullptr;
        elaris_ladybird_destroy_view(m_handle);
    }

    Gfx::IntSize size() const override {
        return m_size;
    }
    String handle() const override {
        return m_handle->view->handle();
    }
    void hide() override {
        m_panel->hide();
    }

    void set_video_size(Gfx::IntSize video_size) override {
        auto size = size_for_video_size(m_size, video_size, m_screen);
        m_panel->configure(size, video_size, minimum_size(video_size), maximum_size(video_size, m_screen));
        apply_panel_size(size);
    }

  private:
    void apply_panel_size(Gfx::IntSize size) {
        if (size == m_size)
            return;
        m_size = size;
        m_handle->view->set_viewport(device_size(size), m_scale);
        if (on_resize)
            on_resize(size);
    }

    Web::DevicePixelSize device_size(Gfx::IntSize size) const {
        return Gfx::IntSize(static_cast<int>(size.width() * m_scale), static_cast<int>(size.height() * m_scale))
            .to_type<Web::DevicePixels>();
    }

    void present_frame() {
        ElarisLadybirdFrame frame{};
        if (elaris_ladybird_frame(m_handle, &frame) != 0)
            return;
        std::vector<uint8_t> pixels(static_cast<size_t>(frame.width) * static_cast<size_t>(frame.height) * 4);
        if (elaris_ladybird_copy_frame(m_handle, pixels.data(), pixels.size()) != 0)
            return;
        m_panel->show_frame(std::move(pixels), frame.width, frame.height);
    }

    ElarisLadybirdView* m_handle;
    Gfx::IntSize m_screen;
    Gfx::IntSize m_size;
    double m_scale{1};
    std::shared_ptr<OwnerLink> m_link;
    AK::OwnPtr<Elaris::PictureInPicturePanel> m_panel;
};

AK::OwnPtr<WebView::PictureInPictureWindow> ElarisApplication::create_picture_in_picture_window(
    WebView::WebContentPage& requesting_page, WebView::CanonicalTraversable& traversable, Gfx::IntSize video_size) {
    if (!host)
        return {};
    auto& owner = requesting_page.view();
    ElarisLadybirdView* handle = nullptr;
    if (create_view(host, 0, owner.session(), &handle, &traversable) != 0 || !handle)
        return {};
    handle->view->set_owner(owner);
    return AK::make<ElarisPictureInPictureWindow>(*handle, video_size);
}
#else
AK::OwnPtr<WebView::PictureInPictureWindow>
ElarisApplication::create_picture_in_picture_window(WebView::WebContentPage&, WebView::CanonicalTraversable&,
                                                    Gfx::IntSize) {
    return {};
}
#endif
