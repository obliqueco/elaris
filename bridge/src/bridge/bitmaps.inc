static uint8_t straight_channel(uint8_t channel, uint8_t alpha, bool premultiplied) {
    if (alpha == 0) {
        return 0;
    }
    if (!premultiplied || alpha == 255) {
        return channel;
    }
    return static_cast<uint8_t>(std::min(255, ((channel * 255) + (alpha / 2)) / alpha));
}

// The bitmap's pixels as straight-alpha RGBA8 rows.
static std::vector<uint8_t> straight_rgba(Gfx::Bitmap const& bitmap, SnapshotCrop crop) {
    auto const [left, source_width, source_height, width, height] = crop;
    if (width <= 0 || height <= 0 || source_width <= 0 || source_height <= 0 || left < 0 ||
        source_width > bitmap.width() - left || source_height > bitmap.height()) {
        return {};
    }
    auto const premultiplied = bitmap.alpha_type() == Gfx::AlphaType::Premultiplied;
    auto const format = bitmap.format();
    auto const opaque = format == Gfx::BitmapFormat::BGRx8888 || format == Gfx::BitmapFormat::RGBx8888;
    auto const bgra = format == Gfx::BitmapFormat::BGRA8888 || format == Gfx::BitmapFormat::BGRx8888;
    auto const columns = sample_columns(crop);
    auto const* offsets = columns.data();
    std::vector<uint8_t> rgba(static_cast<size_t>(width) * static_cast<size_t>(height) * 4);
    auto* out = rgba.data();
    for (int y = 0; y < height; ++y) {
        auto const* row = bitmap.scanline(sample_center(y, source_height, height)) + left;
        for (int x = 0; x < width; ++x) {
            auto pixel = row[width == source_width ? x : offsets[x]];
            auto color = bgra ? Gfx::Color::from_bgra(pixel) : Gfx::Color::from_rgba(pixel);
            uint8_t alpha = opaque ? 255 : color.alpha();
            *out++ = straight_channel(color.red(), alpha, premultiplied);
            *out++ = straight_channel(color.green(), alpha, premultiplied);
            *out++ = straight_channel(color.blue(), alpha, premultiplied);
            *out++ = alpha;
        }
    }
    return rgba;
}

// Raises an event carrying `bitmap`'s pixels, or none when it has none.
static void emit_bitmap_to(ElarisLadybird& bridge, uint64_t view_id, ElarisLadybirdEventKind kind,
                           Gfx::Bitmap const* bitmap, uint64_t request, char const* label, int value,
                           char const* selection) {
    if (!bridge.callback)
        return;
    ElarisLadybirdEvent event{};
    event.kind = kind;
    event.view_id = view_id;
    event.request_id = request;
    event.text = label;
    event.value = value;
    event.selection = selection;
    std::vector<uint8_t> rgba;
    auto width = bitmap ? bitmap->width() : 0;
    auto height = bitmap ? bitmap->height() : 0;
    SnapshotCrop crop{0, width, height, width, height};
    if (kind == ELARIS_LADYBIRD_SNAPSHOT && width > 0 && height > 0) {
        crop = snapshot_crop(width, height);
        auto color = snapshot_edge_color(width, height, [&](int x, int y) {
            auto pixel = bitmap->get_pixel(x, y);
            auto premultiplied = bitmap->alpha_type() == Gfx::AlphaType::Premultiplied;
            return std::array<uint8_t, 3>{straight_channel(pixel.red(), pixel.alpha(), premultiplied),
                                          straight_channel(pixel.green(), pixel.alpha(), premultiplied),
                                          straight_channel(pixel.blue(), pixel.alpha(), premultiplied)};
        });
        event.value = (1 << 24) | (int32_t{color[0]} << 16) | (int32_t{color[1]} << 8) | color[2];
        width = crop.width;
        height = crop.height;
    }
    if (bitmap)
        rgba = straight_rgba(*bitmap, crop);
    if (!rgba.empty()) {
        event.favicon_rgba = rgba.data();
        event.favicon_width = width;
        event.favicon_height = height;
        event.favicon_stride = width * 4;
    }
    bridge.callback(bridge.context, &event);
}

static void emit_bitmap(ElarisLadybirdView const* view, ElarisLadybirdEventKind kind, Gfx::Bitmap const* bitmap,
                        uint64_t request = 0, char const* label = "", int value = 0, char const* selection = nullptr) {
    emit_bitmap_to(*view->bridge, view->id, kind, bitmap, request, label, value, selection);
}

static void emit_favicon(ElarisLadybirdView const* view, Optional<Gfx::Bitmap const&> favicon) {
    emit_bitmap(view, ELARIS_LADYBIRD_FAVICON, favicon.has_value() ? &*favicon : nullptr);
}
