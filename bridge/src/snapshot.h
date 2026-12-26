#pragma once

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <vector>

struct SnapshotCrop {
    int left;
    int source_width;
    int source_height;
    int width;
    int height;
};

inline SnapshotCrop snapshot_crop(int width, int height) {
    auto crop = std::min(width / 16, height / 9);
    if (crop == 0 && width > 0 && height > 0) {
        auto source_width = static_cast<int>(std::min<int64_t>(width, std::max<int64_t>(1, int64_t{height} * 16 / 9)));
        auto source_height = static_cast<int>(std::min<int64_t>(height, std::max<int64_t>(1, int64_t{width} * 9 / 16)));
        return {(width - source_width) / 2, source_width, source_height, 16, 9};
    }
    auto units = std::min(crop, 20);
    return {(width - crop * 16) / 2, crop * 16, crop * 9, units * 16, units * 9};
}

inline int sample_center(int at, int source, int output) {
    if (source == output) {
        return at;
    }
    return static_cast<int>(((int64_t{2} * at) + 1) * source / (int64_t{2} * output));
}

inline std::vector<int> sample_columns(SnapshotCrop crop) {
    if (crop.width == crop.source_width) {
        return {};
    }
    std::vector<int> columns(crop.width);
    for (int x = 0; x < crop.width; ++x) {
        columns[x] = sample_center(x, crop.source_width, crop.width);
    }
    return columns;
}

template <typename Pixel> std::array<uint8_t, 3> snapshot_edge_color(int width, int height, Pixel pixel) {
    auto rgb = [&](int x, int y) {
        auto const [red, green, blue] = pixel(x, y);
        return (uint32_t{red} << 16U) | (uint32_t{green} << 8U) | blue;
    };
    constexpr int samples = 64;
    std::array<uint32_t, 2 * samples> colors;
    size_t next = 0;
    for (int i = 0; i < samples; ++i) {
        colors[next++] = rgb(width - 1, static_cast<int>(int64_t{i} * height / samples));
        colors[next++] = rgb(static_cast<int>(int64_t{i} * width / samples), height - 1);
    }
    auto best = *std::min_element(colors.begin(), colors.end());
    auto most = std::count(colors.begin(), colors.end(), best);
    if (most < samples) {
        std::sort(colors.begin(), colors.end());
        int count = 1;
        for (size_t i = 1; i < colors.size(); ++i) {
            count = colors[i] == colors[i - 1] ? count + 1 : 1;
            if (count > most) {
                best = colors[i];
                most = count;
            }
        }
    }
    return {static_cast<uint8_t>(best >> 16U), static_cast<uint8_t>(best >> 8U), static_cast<uint8_t>(best)};
}
