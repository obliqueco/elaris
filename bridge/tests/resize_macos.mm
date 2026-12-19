// SPDX-License-Identifier: GPL-3.0-only

#include "../src/resize_macos.h"
#include <elaris_ladybird.h>
#import <QuartzCore/QuartzCore.h>
#include <chrono>
#include <thread>

static void commit() {
    [CATransaction commit];
    [CATransaction flush];
}

int main() {
    @autoreleasepool {
        if (![CATransaction respondsToSelector:NSSelectorFromString(@"addCommitHandler:forPhase:")])
            return 77;

        int released = 0;
        auto release = [&](uint64_t token) {
            ++released;
            Elaris::resize_committed(token);
        };
        [CATransaction begin];
        elaris_ladybird_schedule_resize(1, 320, 240, 60);
        elaris_ladybird_schedule_resize(1, 400, 240, 60);
        elaris_ladybird_schedule_resize(2, 320, 240, 60);
        if (Elaris::claim_resize(1, 320, 240, release))
            return 1;
        auto first = Elaris::claim_resize(1, 400, 240, release);
        auto second = Elaris::claim_resize(2, 320, 240, release);
        if (!first || !second || first == second || released)
            return 2;
        std::thread engine([=] {
            Elaris::resize_frame_held(first);
            Elaris::resize_frame_held(second);
        });
        commit();
        engine.join();
        if (released != 2)
            return 3;

        // A missing frame must still be released. Late notifications cannot
        // satisfy a newer transaction, and the next drag step skips the wait.
        [CATransaction begin];
        elaris_ladybird_schedule_resize(1, 500, 240, 60);
        auto late = Elaris::claim_resize(1, 500, 240, release);
        commit();
        Elaris::resize_frame_held(late);
        if (!late || released != 3)
            return 4;
        [CATransaction begin];
        elaris_ladybird_schedule_resize(1, 600, 240, 60);
        if (Elaris::claim_resize(1, 600, 240, release))
            return 5;
        commit();

        std::this_thread::sleep_for(std::chrono::milliseconds(80));
        [CATransaction begin];
        elaris_ladybird_schedule_resize(1, 700, 240, 60);
        auto resumed = Elaris::claim_resize(1, 700, 240, release);
        if (!resumed)
            return 6;
        Elaris::resize_frame_held(resumed);
        commit();
        if (released != 4)
            return 7;

        // A view closed before it claims its resize cannot hold a future frame.
        [CATransaction begin];
        elaris_ladybird_schedule_resize(2, 800, 240, 60);
        commit();
        if (Elaris::claim_resize(2, 800, 240, release))
            return 8;

        // If the owner goes away after claiming the request, post-commit
        // must return even though no release acknowledgment will arrive.
        std::this_thread::sleep_for(std::chrono::milliseconds(80));
        [CATransaction begin];
        elaris_ladybird_schedule_resize(2, 900, 240, 60);
        auto closing = Elaris::claim_resize(2, 900, 240, [&](uint64_t) { ++released; });
        Elaris::resize_frame_held(closing);
        commit();
        return released == 5 ? 0 : 9;
    }
}
