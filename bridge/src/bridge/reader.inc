// SPDX-License-Identifier: GPL-3.0-only

static void cancel_reader(ElarisLadybirdView* handle) {
    auto request = AK::move(handle->reader);
    if (!request)
        return;
    request->timeout->stop();
}

// No answer means the page was busy, went away or can't be read now, and says nothing about what it holds.
static void finish_reader(ElarisLadybirdView* handle, Optional<std::string> answer = {}) {
    if (!handle->reader)
        return;
    auto id = handle->reader->id;
    cancel_reader(handle);
    bool answered = answer.has_value();
    emit(handle, ELARIS_LADYBIRD_READER, answered ? AK::move(*answer) : std::string{}, answered, id);
}

extern "C" int32_t elaris_ladybird_request_reader(ElarisLadybirdView* handle, uint64_t request_id) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("reader view requires a view on the initialization thread");
    cancel_reader(handle);
    if (!request_id)
        return succeed();
    handle->reader = std::make_unique<ReaderRequest>();
    handle->reader->id = request_id;
    handle->reader->timeout = Core::Timer::create_single_shot(AK::Duration::from_seconds(5), [handle, request_id] {
        if (handle->reader && handle->reader->id == request_id)
            finish_reader(handle);
    });
    handle->reader->timeout->start();
    auto& view = *handle->view;
    if (view.has_devtools_client() || view.is_node_picker_active() || handle->element_pick_wait ||
        !view.has_traversable() || !view.traversable().display_page() ||
        !view.traversable().active_document().creation_url().scheme().is_one_of("http"sv, "https"sv)) {
        finish_reader(handle);
        return succeed();
    }
    // WebContent answers this URL request with the reader projection.
    view.resolve_dom_node_url(
        {}, "elaris:reader"_string,
        [handle, request_id, weak = std::weak_ptr(handle->snapshot_generation),
         generation = *handle->snapshot_generation,
         document = view.traversable().active_document().id()](ErrorOr<String> result) {
            if (weak.expired() || !handle->reader || handle->reader->id != request_id)
                return;
            auto& view = *handle->view;
            if (result.is_error() || generation != *handle->snapshot_generation || !view.has_traversable() ||
                !view.traversable().display_page() || view.traversable().active_document().id() != document) {
                finish_reader(handle);
                return;
            }
            // The page process is not trusted to keep to its limits.
            auto json = result.release_value();
            auto bytes = json.bytes_as_string_view();
            if (bytes.is_empty() || bytes.length() > 4 * MiB) {
                finish_reader(handle, std::string{});
                return;
            }
            finish_reader(handle, std::string{bytes.characters_without_null_termination(), bytes.length()});
        });
    return succeed();
}
