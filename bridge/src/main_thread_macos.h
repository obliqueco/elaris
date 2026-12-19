// SPDX-License-Identifier: GPL-3.0-only

#pragma once

#import <Foundation/Foundation.h>

namespace Elaris {

// AppKit work belongs to the main thread, but the engine thread that calls into the bridge must never wait on it
// without a limit: at exit the main thread joins the engine thread, so an unbounded wait there is a deadlock, and a
// busy main thread would freeze the engine just as well.

// How long a caller waits for the main thread's answer before carrying on without it.
static constexpr int64_t main_thread_wait_milliseconds = 250;

// Runs `work` on the main thread without waiting for it. Work already there runs in place.
inline void run_on_main(void (^work)(void)) {
    if ([NSThread isMainThread])
        work();
    else
        dispatch_async(dispatch_get_main_queue(), work);
}

// Runs `work` on the main thread and waits up to `main_thread_wait_milliseconds` for it, reporting whether it ran
// in that time. A late `work` still runs, so it may only touch what outlives this call: `__block` variables live on
// the heap, and anything else it uses must be owned by the main thread's own queue.
inline bool run_on_main_bounded(void (^work)(void)) {
    if ([NSThread isMainThread]) {
        work();
        return true;
    }
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        work();
        dispatch_semaphore_signal(done);
    });
    auto limit = dispatch_time(DISPATCH_TIME_NOW, main_thread_wait_milliseconds * NSEC_PER_MSEC);
    return dispatch_semaphore_wait(done, limit) == 0;
}

} // namespace Elaris
