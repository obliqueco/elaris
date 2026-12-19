// SPDX-License-Identifier: GPL-3.0-only

#include "resize_macos.h"
#include <elaris_ladybird.h>

#import <QuartzCore/QuartzCore.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <map>
#include <mutex>

// Same optional Core Animation phases as Ladybird's WebContentViewMac.
enum class ResizePhase : unsigned { PreLayout, PreCommit, PostCommit };
@interface CATransaction (ElarisResize)
+ (void)addCommitHandler:(void (^)(void))block forPhase:(ResizePhase)phase;
@end

namespace {
using Clock = std::chrono::steady_clock;
using namespace std::chrono_literals;

// Match WebContentViewMac's end-of-drag detection and release deadline.
constexpr int quiet_frames = 4;
constexpr auto release_timeout = 50ms;

struct Resize {
    uint64_t view;
    int width;
    int height;
    std::function<void(uint64_t)> release;
    bool held { false };
    bool committed { false };
};

// One transaction can contain several split panes. Share the wait budget across
// all of them, and release every held frame before waiting for acknowledgments.
std::mutex lock;
std::condition_variable changed;
std::map<uint64_t, Resize> pending;
bool lagging;
Clock::time_point last_resize;

void before_commit(Clock::duration interval) {
    std::unique_lock guard(lock);
    lagging = !changed.wait_for(guard, interval, [] {
        return std::all_of(pending.begin(), pending.end(), [](auto const& item) { return item.second.held; });
    });
}

void after_commit() {
    std::unique_lock guard(lock);
    // Discard unclaimed requests first. A late engine resize then runs normally.
    std::erase_if(pending, [](auto const& item) { return !item.second.release; });
    for (auto& [token, resize] : pending) {
        guard.unlock();
        resize.release(token);
        guard.lock();
    }
    if (!changed.wait_for(guard, release_timeout, [] {
            return std::all_of(pending.begin(), pending.end(), [](auto const& item) { return item.second.committed; });
        }))
        lagging = true;
    pending.clear();
}
}

extern "C" void elaris_ladybird_schedule_resize(uint64_t view, int32_t width, int32_t height, double hz) {
    if (![NSThread isMainThread] || ![CATransaction respondsToSelector:@selector(addCommitHandler:forPhase:)])
        return;

    auto interval = std::chrono::duration_cast<Clock::duration>(
        std::chrono::duration<double>(1.0 / (std::isfinite(hz) && hz >= 1 ? hz : 60.0)));
    auto now = Clock::now();
    if (now - last_resize >= interval * quiet_frames)
        lagging = false;
    last_resize = now;
    if (lagging)
        return;

    static uint64_t next_token = 1;
    std::unique_lock guard(lock);
    for (auto& [token, resize] : pending) {
        if (resize.view != view)
            continue;
        if (!resize.release) {
            resize.width = width;
            resize.height = height;
        }
        return;
    }
    bool first = pending.empty();
    pending.emplace(next_token++, Resize { view, width, height, {} });
    guard.unlock();
    if (first) {
        [CATransaction addCommitHandler:^{ before_commit(interval); } forPhase:ResizePhase::PreCommit];
        [CATransaction addCommitHandler:^{ after_commit(); } forPhase:ResizePhase::PostCommit];
    }
}

namespace Elaris {
uint64_t claim_resize(uint64_t view, int width, int height, std::function<void(uint64_t)> release) {
    std::lock_guard guard(lock);
    for (auto& [token, resize] : pending) {
        if (resize.view == view && resize.width == width && resize.height == height && !resize.release) {
            resize.release = std::move(release);
            return token;
        }
    }
    return 0;
}

void resize_frame_held(uint64_t token) {
    std::lock_guard guard(lock);
    if (auto it = pending.find(token); it != pending.end()) {
        it->second.held = true;
        changed.notify_one();
    }
}

void resize_committed(uint64_t token) {
    std::lock_guard guard(lock);
    if (auto it = pending.find(token); it != pending.end()) {
        it->second.committed = true;
        changed.notify_one();
    }
}
}
