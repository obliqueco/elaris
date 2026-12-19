// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include <cstdint>
#include <functional>

namespace Elaris {
// The engine claims only the resize matching the main thread's pending transaction.
// The release callback runs on the main thread and must post back to the view owner.
uint64_t claim_resize(uint64_t view, int width, int height, std::function<void(uint64_t)> release);
void resize_frame_held(uint64_t token);
void resize_committed(uint64_t token);
} // namespace Elaris
