#!/bin/sh
# Owner-run macOS comparison. This launches windows; run it on an isolated desktop.
# Set ELARIS_INSTRUMENTS_TEMPLATE to one of App Launch, Activity Monitor, Time Profiler,
# Allocations, Metal System Trace, or Animation Hitches for a matching Instruments trace.
# The Elaris JSON capture includes frame interval p95/p99 and GPU diagnostics; the untargeted
# run also saves `/usr/bin/time -l` CPU time and peak resident memory for each sample.
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$repo_root"

duration=${ELARIS_BENCH_SECONDS:-30}
repeats=${ELARIS_BENCH_REPEATS:-3}
results=${ELARIS_BENCH_RESULTS:-target/native-swiftui-benchmark}
deployment=${MACOSX_DEPLOYMENT_TARGET:-14.4}
mkdir -p "$results"

for mode in baseline swiftui; do
    target_dir="$repo_root/target/native-swiftui-$mode"
    features=default-ui,frame-profile
    if [ "$mode" = swiftui ]; then features="$features,native-swiftui"; fi
    MACOSX_DEPLOYMENT_TARGET="$deployment" CARGO_TARGET_DIR="$target_dir" cargo build --locked -p elaris-ui --example native_swiftui --release --no-default-features --features "$features"
    app="$target_dir/release/examples/native_swiftui"

    for count in 1 5 10 25 50; do
        run=1
        while [ "$run" -le "$repeats" ]; do
            name="$mode-$count-controls-run-$run"
            printf 'Starting %s (%ss); see the window for native interaction sampling.\n' "$name" "$duration"
            if [ -n "${ELARIS_INSTRUMENTS_TEMPLATE:-}" ]; then
                RUNE_PERF_CAPTURE="$results/$name.elaris.json" xcrun xctrace record \
                    --template "$ELARIS_INSTRUMENTS_TEMPLATE" --time-limit "${duration}s" \
                    --output "$results/$name.trace" --launch -- "$app" \
                    --benchmark-controls "$count" --duration-seconds "$duration"
            else
                printf '== %s ==\n' "$name" >>"$results/$name.time.txt"
                RUNE_PERF_CAPTURE="$results/$name.elaris.json" /usr/bin/time -l "$app" \
                    --benchmark-controls "$count" --duration-seconds "$duration" 2>>"$results/$name.time.txt"
            fi
            run=$((run + 1))
        done
    done
done

printf '\nElaris frame captures and /usr/bin/time summaries are in %s\n' "$results"
printf 'Use Instruments App Launch, Time Profiler, Allocations, Metal System Trace, and Animation Hitches on matching runs.\n'
