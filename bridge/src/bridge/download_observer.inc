class ElarisDownloadObserver final : public WebView::FileDownloaderObserver {
  public:
    ElarisDownloadObserver(ElarisLadybird& bridge, WebView::FileDownloader& downloader, uint64_t session_id = 0)
        : FileDownloaderObserver(downloader), m_bridge(bridge), m_session_id(session_id) {
        // Ladybird restores the resumable downloads a previous run paused; report them so the
        // host lists them, paused, for the user to resume or cancel.
        for (auto const& download : downloader.downloads())
            emit_download(download);
    }

    void download_added(WebView::FileDownloader::Download const& download) override {
        emit_download(download, true);
    }
    void download_updated(WebView::FileDownloader::Download const& download) override {
        emit_download(download);
    }

  private:
    void emit_download(WebView::FileDownloader::Download const& download, bool added = false) {
        // Value 1 marks a private window's download, which only private windows list.
        if (!m_bridge.callback)
            return;
        auto url = to_utf8(download.url);
        auto path = download.destination.string();
        auto filename = AK::ByteString{download.destination.basename()};
        auto error = download.error.has_value() ? download.error->to_byte_string() : AK::ByteString{};
        ElarisLadybirdEvent event{};
        event.kind = ELARIS_LADYBIRD_DOWNLOAD;
        event.text = url.c_str();
        event.selection = filename.characters();
        event.destination = path.characters();
        event.error = error.is_empty() ? nullptr : error.characters();
        event.request_id = m_session_id;
        event.download_id = download.id;
        event.bytes_downloaded = download.downloaded_size;
        event.has_total_bytes = download.total_size.has_value();
        event.total_bytes = download.total_size.value_or(0);
        event.download_status = static_cast<ElarisLadybirdDownloadStatus>(static_cast<int>(download.status) + 1);
        // Bit 1: a private window's download. Bit 2: it can resume. Bit 4: it waits to retry.
        // Bit 8: the transfer was just added.
        event.value = (download.is_private == WebView::IsPrivate::Yes ? 1 : 0) | (download.can_resume ? 2 : 0) |
                      (download.is_waiting_to_retry ? 4 : 0) | (added ? 8 : 0);
        m_bridge.callback(m_bridge.context, &event);
    }

    ElarisLadybird& m_bridge;
    uint64_t m_session_id;
};

static bool download_path_in_use(AK::LexicalPath const& path) {
    if (s_application->host) {
        for (auto const& entry : s_application->host->sessions) {
            if (entry.second->file_downloader().has_active_download_path(path))
                return true;
        }
    }
    return WebView::Application::the().file_downloader().has_active_download_path(path);
}

ErrorOr<AK::ByteString> ElarisApplication::default_download_directory() const {
    if (s_download_directory_override.has_value())
        return *s_download_directory_override;
    return WebView::Application::default_download_directory();
}

// Where a session other than the engine's own saves what nobody chose a path for. An empty directory is the platform
// Downloads directory, never the engine's override, which belongs to another profile.
static void save_downloads_in(WebView::BrowsingSession& session, AK::ByteString directory) {
    session.choose_download_path =
        [&session, directory = AK::move(directory)](AK::ByteString const& file) -> ErrorOr<AK::LexicalPath> {
        auto& app = WebView::Application::the();
        auto folder = directory.is_empty() ? TRY(app.WebView::Application::default_download_directory()) : directory;
        if (!FileSystem::is_directory(folder))
            return Error::from_errno(ENOENT);
        auto name = Web::sanitize_suggested_download_filename(file);
        auto path = session.file_downloader().free_destination(folder, name.bytes_as_string_view());
        if (download_path_in_use(path))
            return Error::from_errno(EEXIST);
        return path;
    };
}

Core::EventLoop& ElarisApplication::create_platform_event_loop() {
    if (s_event_loop)
        return *s_event_loop;
    return Core::EventLoop::initialize_for_current_thread();
}
