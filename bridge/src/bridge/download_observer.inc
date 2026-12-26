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

static bool download_path_is_available(AK::LexicalPath const& path) {
    if (FileSystem::exists(path.string()))
        return false;
    if (s_application->host) {
        for (auto const& entry : s_application->host->sessions) {
            for (auto const& download : entry.second->file_downloader().downloads()) {
                if (WebView::FileDownloader::status_is_active(download.status) &&
                    download.destination.string() == path.string())
                    return false;
            }
        }
    }
    for (auto const& download : WebView::Application::the().file_downloader().downloads()) {
        if (WebView::FileDownloader::status_is_active(download.status) &&
            download.destination.string() == path.string())
            return false;
    }
    return true;
}

static ErrorOr<AK::LexicalPath> unique_download_path(AK::ByteString const& directory, AK::String const& file) {
    if (!FileSystem::is_directory(directory))
        return Error::from_errno(ENOENT);

    auto destination = AK::LexicalPath::join(directory, file);
    if (download_path_is_available(destination))
        return destination;

    auto filename_bytes = file.to_byte_string();
    for (u64 index = 1;; ++index) {
        auto candidate_filename = Web::numbered_download_filename(filename_bytes, index);
        auto candidate = AK::LexicalPath::join(directory, candidate_filename.view());
        if (download_path_is_available(candidate))
            return candidate;
    }
}

ErrorOr<AK::LexicalPath> ElarisApplication::default_path_for_downloaded_file(AK::ByteString const& file) const {
    if (!s_download_directory_override.has_value())
        return WebView::Application::default_path_for_downloaded_file(file);
    return unique_download_path(*s_download_directory_override, Web::sanitize_suggested_download_filename(file));
}

// Where a session other than the engine's own saves what nobody chose a path for. An empty directory is the platform
// Downloads directory, never the engine's override, which belongs to another profile.
static void save_downloads_in(WebView::BrowsingSession& session, AK::ByteString directory) {
    session.choose_download_path = [directory =
                                        AK::move(directory)](AK::ByteString const& file) -> ErrorOr<AK::LexicalPath> {
        if (directory.is_empty())
            return WebView::Application::the().WebView::Application::default_path_for_downloaded_file(file);
        return unique_download_path(directory, Web::sanitize_suggested_download_filename(file));
    };
}

Core::EventLoop& ElarisApplication::create_platform_event_loop() {
    if (s_event_loop)
        return *s_event_loop;
    return Core::EventLoop::initialize_for_current_thread();
}
