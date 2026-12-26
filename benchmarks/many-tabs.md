# Many real tabs

How much memory and CPU Elaris uses with a window full of real developer sites, before and after
four changes:

- **Hidden frames are evicted by default.** The UI used to keep a full-size copy of the last frame
  of every hidden tab. It now keeps the two most recently hidden ones and shrinks the rest to a
  small fallback. Switching back shows the page's current frame from Ladybird straight away.
- **The frame copy is vectorized.** When frames arrive as shared bitmaps, the engine thread copies
  each one into the UI's buffer and swaps its color channels. That loop ran one pixel at a time.
  It now copies several pixels per instruction.
- **Audible tabs behind another tab are hidden from Ladybird,** like every other tab off screen.
  Elaris used to keep them visible so their video kept advancing, and Ladybird drew and read back
  every frame, 60 times a second for a video nobody could see. Hidden, Ladybird stops drawing the
  video, the sound plays on, and the picture picks up at the current time when the tab comes back.
  This is what Ladybird does for a video scrolled out of view, and what other browsers do for a
  background tab.
- **Hybrid NVIDIA laptops show GPU frames.** Elaris turned GPU frames off whenever the NVIDIA
  driver was loaded, even when the desktop ran on the laptop's other GPU. Ladybird then painted on
  the NVIDIA GPU and read every frame back into a shared bitmap. It now checks the desktop's own
  GPU. Ladybird paints there and the frames go straight to the screen.

## Method

[`many-tabs.py`](scripts/many-tabs.py) runs the whole benchmark on Linux under Hyprland:

1. It writes a saved session of the sites in [`many-tabs-sites.txt`](data/many-tabs-sites.txt) into a
   fresh profile with `setup.started` present so first-run setup skips straight to the session.
2. It starts Elaris hidden on the `special:agent` workspace. Before each shortcut and graceful
   close it checks the process start tick, then Hyprland verifies the stable window ID, PID and
   hidden workspace in the same call that sends the command. For the run, the window gets Hyprland's `render_unfocused`
   rule and `misc:render_unfocused_fps` is raised to 60, so a hidden window still draws at 60 Hz.
   Both are put back at the end.
3. It loads the tabs one at a time, 8 seconds each. The last tab, a 60 fps YouTube video, stays
   unloaded until the video phase.
4. It switches back to tab 1, which has been hidden the longest, and screenshots the window 0.2
   seconds later, to show what switching back draws at once.
5. It measures each phase in turn:

   | Phase | What happens | Length |
   |---|---|---|
   | settle | Nothing, right after loading | 180 s |
   | idle | Nothing | 60 s |
   | switch | Next tab once a second, cycling through all loaded tabs | 60 s |
   | first frame | Next tab ten times, timing how long each page takes to appear | 15 s |
   | scroll | Page Down and Page Up four times a second on a long GitHub pull request diff | 30 s |
   | sidebar | Toggle the sidebar once a second | 20 s |
   | video | The YouTube tab plays Big Buck Bunny at 60 fps, after 20 s to start | 30 s |
   | video behind | Tab 1 on screen while the video keeps playing, then back to the video | 30 s |

CPU is read from `/proc` tick counts once a second, so it is real use during the phase. 100% is
one full core. Memory is RSS and PSS from `smaps_rollup` at the end of each phase. PSS divides
shared pages between the processes that map them, so the total does not double count them.

First frame screenshots the window as fast as `grim` allows for 1.5 seconds after each switch, then
once more a second later as the page. The time is that of the first screenshot that matches the
page, so it is only as fine as one screenshot, about 50 ms at this window size. A switch with no
match within 1.5 seconds counts as a timeout, not a time. The time is to the picture the window
settles on, not proof that the picture is the page. Each switch's page is saved as
`switch-N.ppm`, the same capture the times are matched against, to check that.

The video phases check that the video plays by comparing two screenshots a second apart. Back on
the video tab after the video behind phase, they also check that it shows a later frame than when
it left. The results go in `summary.json` as `playing` and `advanced`, and the run exits with an
error when one fails. Whether the sound is on is not checked.

The run stops itself if available memory falls under 2 GB. With all 52 sites it stopped at 30
loaded tabs on the test machine, so the comparison uses 24 tabs: 23 loaded sites plus the video
tab. That gives about 66 processes: the UI, 25 renderers, 22 network processes, one GPU process
and media helpers.

Run it on an otherwise idle machine. A build or test run alongside it pushes renderer pages into
swap, which lowers their RSS by gigabytes and slows tab switches, and the comparison is then
meaningless.

Both builds ran on the same machine, one after the other: an AMD Ryzen 9 6900HX laptop with 15 GB
of RAM, an AMD 680M that runs the desktop and an RTX 3080 with NVIDIA's driver, a 2558x1408
window, Hyprland 0.57. Before the hybrid change, frames on this machine came as shared bitmaps,
which is the path the frame copy change is on. Since then they come as GPU frames, which skip the
shared-bitmap copy entirely, so only compare runs that took the same path.

```sh
python3 benchmarks/scripts/many-tabs.py --binary target/release/elaris \
  --library-path "$LADYBIRD_LIBS" --out /tmp/many-tabs-run --tabs 24 --memory-saver balanced
```

`--library-path` is the `LD_LIBRARY_PATH` the engine needs, including the directory of the
matching `libelaris_ladybird.so`. `--out` must not exist yet. Results go to `summary.json` and
`samples.csv` in it, with screenshots of each timed switch and of the loaded, returned and video
states.

The harness requires Python 3.9+ and Linux 5.3+ with pidfd support. Hyprland runs `launch.sh`
from the output directory. It records the browser PID and process start tick in `pid` before
`exec`. After requesting a window close, the harness uses pidfds to stop any remaining browser
or helper whose start tick still matches.

## Hidden-tab GPU retention on Linux

Use the same Hyprland setup and a Ladybird build with Vulkan DMA-BUF support. Start with
two tabs to isolate one hide, then repeat with ten to check scaling. Use a fresh output
directory each time. Keep the build, GPU, presentation path, window size and scale fixed.

```sh
uv run --no-project python benchmarks/scripts/many-tabs.py --gpu-retention --tabs 2 \
  --binary target/release/elaris --library-path "$LADYBIRD_LIBS" --out /tmp/retention-2
jq -c '[.phase, .seconds, .hidden_tabs, .tree_pss_kib, .dmabuf_bytes, .unavailable]' \
  /tmp/retention-2/gpu-retention.jsonl
```

This mode turns Memory Saver off and restores copies of [the local idle page](pages/idle.html)
with empty titles and a distinct URL fragment per tab. The baseline has one loaded page and
the other tabs deferred. It visits each tab for `--load-wait` seconds (default 8), returns
to tab 1, waits one second, then
samples `hidden`. Before each close it checks that the expected last tab is active and the
remaining URLs are in order. It samples `closed` with only the original tab 1 left.
Each phase samples at 0, 5, 15 and 30 seconds, recording actual elapsed time. Only the last
tab visited was just hidden. Each sample requires the expected `Idle` titles and tab 1 active.
GPU runs set `ELARIS_LOG=off,engine=info` and abort if Elaris reports a page crash,
an out-of-memory kill, or an engine stop or restart. Titles
establish navigation, not GPU presentation.

Each JSON line covers the browser and its current descendants. Check `unavailable` first:
missing permissions, exited helpers and unsupported counters can leave partial maps. Incomplete
tree PSS and missing or incomplete DMA-BUF totals are `null`. Compare repeated runs at matching
times and look for new inodes in `hidden` that persist across samples and disappear in `closed`.

- `tree_pss_kib` sums proportional memory from `smaps_rollup` in KiB.
- `dmabuf_by_inode` maps each open DMA-BUF to its size and holder PIDs, once across descriptors
  and processes. `dmabuf_bytes` sums those sizes. Buffers held only by the compositor or by
  driver imports without an open DMA-BUF descriptor are outside this count.
- `drm_clients` reports [DRM fdinfo](https://docs.kernel.org/gpu/drm-usage-stats.html) bytes
  by region and client, keyed by PCI address and client ID (global ID without an address).
  Use `pids` and `roles` to locate the holders. Compare resident, total and shared counters
  separately. Clients can share buffers, and these figures can overlap DMA-BUF and PSS.

These are process-tree observations. Confirm the rendering path and buffer ownership before
attributing a change to hidden page frames. Run the sampler tests without a desktop with
`uv run --no-project python -m unittest discover -s benchmarks/scripts -p test_gpu_retention.py`.

## Results

Memory Saver balanced, the default. Before is the tip of the stack this branch is on; after adds
all three changes.

The video behind rows here were measured while Elaris still kept audible tabs visible and only
skipped their frame copies. Hiding them cuts that phase much further; see the next section.

These runs used `many-tabs.py` as of commit 403a5c57. Later fixes changed how the first frame is
timed, how CPU is averaged for processes and threads that come and go during a phase, and how the
median of an even count is taken. A rerun may move the first-frame and CPU numbers slightly. The
memory numbers are measured the same way.

| Phase | CPU before | CPU after | RSS before | RSS after | PSS before | PSS after |
|---|---|---|---|---|---|---|
| settle | 9.1% | 9.7% | 10292 MB | 10856 MB | 6361 MB | 6971 MB |
| idle | 8.7% | 8.5% | 10099 MB | 10858 MB | 6167 MB | 6971 MB |
| switch | 56.9% | 61.3% | 10687 MB | 11278 MB | 6646 MB | 7272 MB |
| scroll | 11.7% | 11.8% | 10462 MB | 10853 MB | 6525 MB | 6972 MB |
| sidebar | 24.0% | 26.6% | 10504 MB | 10869 MB | 6580 MB | 6999 MB |
| video | 114.7% | 102.4% | 11047 MB | 11584 MB | 7087 MB | 7539 MB |
| video behind | 95.2% | 72.9% | 10908 MB | 11529 MB | 6952 MB | 7478 MB |

The UI process alone, where all three changes land:

| Phase | CPU before | CPU after | RSS before | RSS after | PSS before | PSS after |
|---|---|---|---|---|---|---|
| idle | 0.3% | 0.2% | 716 MB | 467 MB | 517 MB | 270 MB |
| switch | 9.1% | 9.5% | 856 MB | 613 MB | 603 MB | 360 MB |
| scroll | 1.3% | 1.4% | 734 MB | 476 MB | 535 MB | 278 MB |
| sidebar | 6.6% | 6.9% | 749 MB | 478 MB | 557 MB | 286 MB |
| video | 35.1% | 20.9% | 791 MB | 519 MB | 585 MB | 314 MB |
| video behind | 20.2% | 1.1% | 740 MB | 486 MB | 534 MB | 279 MB |

The engine thread, which copies frames:

| Phase | Before | After |
|---|---|---|
| video | 21.8% | 8.9% |
| video behind | 20.2% | 0.9% |

First frame after a switch, ten switches each:

| | Median | Slowest |
|---|---|---|
| Before | 225 ms | 237 ms |
| After | 224 ms | 235 ms |

### Each change on its own

**Frame copy.** One tab playing the same video for 30 seconds, the same Elaris binary, only the
bridge library swapped. Two runs each:

| Bridge | `elaris-engine` thread CPU | UI thread CPU |
|---|---|---|
| Before | 16.5%, 16.9% | 10.0%, 10.2% |
| After | 9.9%, 9.9% | 10.4%, 12.2% |

A standalone copy of the loop takes 2.4 ms per 2558x1408 frame before and 1.1 ms after, with
byte-identical output for both pixel formats.

**Audible tabs behind another tab.** Three tabs, the same bridge, 20 s phases. The build that
kept them visible and skipped their frame copies, against two runs of the build that hides them.
Whole-browser CPU:

| Phase | Kept visible | Hidden, run 1 | Hidden, run 2 |
|---|---|---|---|
| video | 84.7% | 92.4% | 77.8% |
| video behind | 36.5% | 8.4% | 5.5% |

In the kept-visible run the GPU process alone took 24.6% behind another tab; two earlier runs of
that build put the whole phase at 52.6% and 55.7%. Hidden, the GPU process drops under 0.3%, and
what is left is the page's renderer and the media helpers. The video phase is the same build path
in both, so its spread is run-to-run noise.

`pactl list sink-inputs` showed the sound playing, not corked, through the whole video behind
phase in every run. Switching back showed the video moving, at a later frame than when it left.

**GPU frames on a hybrid NVIDIA laptop.** Three tabs, Ladybird 2026.49.2, 20 s video phases, one
run each for the first two. The same build with the old check against the new one, then a later
build with the GPU buffer cache, lazy history and change-driven previews, averaged over two runs.
Whole-browser CPU, and the first frame after a switch:

| Phase | Shared bitmaps | GPU frames | Later build |
|---|---|---|---|
| video | 76.8% | 25.4% | 22.8% |
| video behind | 6.5% | 5.5% | 5.0% |
| idle | 2.1% | 2.2% | 1.9% |
| switch | 8.7% | 11.5% | 10.7% |
| first frame | 201 ms | 90 ms | 97 ms |

During video the GPU process went from 37.7% to 10.0% of a core and the UI process from 22.6% to
2.8%, then 1.0% in the later build. RSS during video went from 2331 MB to 2095 MB, then
2040 MB. Refreshing a visible tab's preview once a second had doubled idle CPU in the page
process, to 4.0%; capturing after page changes with a 10 s fallback brought it back. Per-process DRM stats showed the GPU process working on the AMD GPU, with 4 MB on the
NVIDIA one. Screenshots matched the shared-bitmap run.
Both runs logged a WebGL canvas falling back to CPU painting inside Ladybird, so that is not from
this change.

**Hidden-frame eviction.** An earlier pair of runs had only the first two changes, with Memory
Saver off. The UI process went from 725 MB to 478 MB RSS at idle, and from 527 MB to 280 MB PSS.
The whole browser went from 10903 MB to 10335 MB RSS.

## Reading the numbers

- **The UI process drops about 250 MB of RSS** with 22 hidden tabs, a third of its size. That
  matches 20 hidden frames of about 13 MB each. The saving grows with tab count and window size.
- **Video costs less CPU in the UI process,** 35% to 21% of a core, because the engine thread
  copies each 60 fps frame in half the time.
- **A video playing behind another tab costs about what its sound does.** Hiding the tab from
  Ladybird stops it drawing and reading back frames nobody sees, which took 37% to 56% of a core
  in the 3-tab runs and 5% to 8% after.
- **Switching stays as fast.** The first frame after a switch took a median 225 ms before and
  224 ms after. Every switch back drew the page at full resolution, not the small fallback.
- **Renderers dominate, and their memory moves between runs.** About 7 GB of the 11 GB RSS is
  Ladybird's renderers. The after run happened to start a 26th renderer and used about 1 GB more in
  them; real sites serve different pages and ads each time. That is why the whole-browser rows
  above show more memory after. No change here touches the renderers.
- **Idle, switching, scrolling and the sidebar cost about the same CPU.** Their CPU is in the
  renderers and the GPU process. The UI process and engine thread are within 0.5% of a core in
  every one of these phases.
- **Memory Saver made no difference in these runs.** Its balanced limit unloads a tab after 30
  minutes hidden, and no tab was hidden that long.

## What did not help or was left out

- **Reusing frame buffers** instead of allocating one per frame. glibc already hands back the same
  freed block, so the engine thread took no page faults before or after, and its CPU did not
  change.
- **Dropping the UI's view of hidden tabs' shared bitmaps.** After eviction, about 300 MB of the
  UI's 470 MB RSS is one shared bitmap per tab, about 12 MB each. Ladybird's compositor maps the
  same memory, so the UI letting go of its view frees nothing. The compositor already cuts a tab
  hidden for 10 seconds down to this one bitmap, which holds the frame shown at once on switch
  back. Freeing that last one needs a Ladybird change and would make switching back repaint.
- **The rest of the UI process.** Of its 480 MB RSS at idle, the shared bitmaps are 297 MB, the
  three full frames it keeps on purpose (the tab on screen and the two most recently hidden) one
  43 MB block, its own code 34 MB, the rest of its heap about 30 MB, and shared libraries the rest. Nothing there is
  30 MB that could go without slowing a switch.
- **Copying only the part of a frame that changed.** Ladybird reports the changed rectangle with
  every frame, but it tracks changes in tiles of 1024x512 device pixels, so on most pages any
  change marks at least a whole tile. Only video reports its own area: 46% of the window in the
  median frame. A trial branch copied only that area on the engine thread, reusing the previous
  frame's buffer, and checked every partial copy against a full one. Over three alternating
  3-tab video runs the UI process went from 21.8% to 19.6% of a core, and in the 24-tab run it
  stayed at 20.4%. That is too little for the extra state, so it was left out. Uploading only the
  changed area to the UI's image atlas would add a little more, but needs a change to the UI
  framework.
- **The spare renderer.** Ladybird keeps one empty renderer started so the next tab opens fast. It
  is one of the 26 renderers, at most about 55 MB PSS. Elaris cannot turn it off without a
  Ladybird change, and doing so would slow opening tabs.
- **Cheaper fallbacks on eviction.** Sampling the small fallback takes about 1.5 ms per evicted
  frame, under 0.2% of a core at one switch a second. Not worth the code.
- **Fewer network processes.** The 22 per-site network processes take about 780 MB RSS, 250 MB
  PSS. Ladybird can cap them, but the per-site processes isolate sites from each other. Not
  changed.
- **Shorter Memory Saver limits.** Balanced sleeps a tab after 30 minutes hidden, 5 minutes once
  less than 20% of memory is available, and 1 minute under 10%. These runs stayed above 20%, so
  nothing slept. A
  sleeping tab frees its renderer: a median 164 MB PSS (260 MB RSS), from 54 to 515 MB across the
  26 renderers, plus its network process (about 10 MB PSS) when no other tab uses the site. A
  shorter Balanced limit, such as Maximum's 10 minutes, would free that much per tab sooner, but
  more pages would reload when you come back to them. That is a product call, so the default is
  unchanged.
- **Idle CPU.** About 6.7% of the 8.6% at idle is renderers running the pages' own scripts and
  timers. Elaris cannot cut that without unloading or freezing pages.
- **Frame pacing** was not measured. The pacing counters (`ELARIS_PERF`) are only in development
  builds, and these runs used release builds.
