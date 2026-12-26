#include "../src/snapshot.h"

#include <cstdlib>
#include <iostream>

int main() {
    auto require = [](bool condition) {
        if (!condition) {
            std::cerr << "snapshot regression failed\n";
            std::exit(1);
        }
    };
    auto short_frame = snapshot_crop(1920, 50);
    require(short_frame.width == 80 && short_frame.height == 45);
    require(short_frame.left == 920 && short_frame.source_width == 80 && short_frame.source_height == 45);
    auto tall_frame = snapshot_crop(1920, 2000);
    require(tall_frame.width == 320 && tall_frame.height == 180);
    require(tall_frame.source_width == 1920 && tall_frame.source_height == 1080);
    for (auto crop : {
             short_frame,
             tall_frame,
             snapshot_crop(1, 1),
             snapshot_crop(1365, 723),
             SnapshotCrop{0, 512, 256, 512, 256},
             SnapshotCrop{1, 771, 302, 513, 276},
         }) {
        auto columns = sample_columns(crop);
        require(columns.empty() == (crop.width == crop.source_width));
        for (int column = 0; column < crop.width; ++column) {
            auto x = columns.empty() ? column : columns.at(column);
            require(x == ((2 * column) + 1) * crop.source_width / (2 * crop.width));
        }
        for (int row = 0; row < crop.height; ++row) {
            auto y = sample_center(row, crop.source_height, crop.height);
            require(y == ((2 * row) + 1) * crop.source_height / (2 * crop.height));
        }
    }
    for (auto size : {std::array{1, 1}, std::array{15, 8}, std::array{1920, 1}, std::array{1, 1080}}) {
        auto small = snapshot_crop(size[0], size[1]);
        require(small.source_width > 0 && small.source_width <= size[0]);
        require(small.source_height > 0 && small.source_height <= size[1]);
        require(small.width == 16 && small.height == 9);
        require(small.left >= 0 && small.left + small.source_width <= size[0]);
    }
    auto color = snapshot_edge_color(1920, 2000, [&](int x, int y) {
        require(x == 1919 || y == 1999);
        return std::array<uint8_t, 3>{10, 20, 30};
    });
    require(color == std::array<uint8_t, 3>{10, 20, 30});
    using Rgb = std::array<uint8_t, 3>;
    auto const low = Rgb{0, 255, 254};
    auto const high = Rgb{1, 0, 0};
    auto tied = snapshot_edge_color(128, 128, [&](int x, int) { return x == 127 ? high : low; });
    require(tied == low);
    auto majority = snapshot_edge_color(128, 128, [&](int x, int) { return x == 127 || x == 0 ? high : low; });
    require(majority == high);
    auto distinct = snapshot_edge_color(
        128, 128, [](int x, int y) { return Rgb{255, static_cast<uint8_t>(x), static_cast<uint8_t>(y)}; });
    require(distinct == Rgb{255, 0, 127});
}
