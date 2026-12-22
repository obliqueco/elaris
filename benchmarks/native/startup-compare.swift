import CoreGraphics
import Foundation

struct Target {
    let label: String
    let executable: URL
}

struct Result {
    let target: String
    let run: Int
    let metrics: [String: Double]
}

func fail(_ message: String) -> Never {
    fputs("startup comparison: \(message)\n", stderr)
    exit(1)
}

guard CommandLine.arguments.count == 7
        || (CommandLine.arguments.count == 9 && CommandLine.arguments[7] == "--profile-template"),
      let refreshHz = Double(CommandLine.arguments[2]), refreshHz > 0,
      let repetitions = Int(CommandLine.arguments[6]), repetitions > 0 else {
    fail("usage: startup-compare <debug|release> <refresh-hz> <fresh|warm> <main-executable> <performance-executable> <runs> [--profile-template <data-directory>]")
}

let build = CommandLine.arguments[1]
guard build == "debug" || build == "release" else {
    fail("build must be debug or release")
}
let profileMode = CommandLine.arguments[3]
guard profileMode == "fresh" || profileMode == "warm" else {
    fail("profile mode must be fresh or warm")
}
let profileTemplate = CommandLine.arguments.count == 9
    ? URL(fileURLWithPath: CommandLine.arguments[8], isDirectory: true)
    : nil

let targets = [
    Target(label: "main", executable: URL(fileURLWithPath: CommandLine.arguments[4])),
    Target(label: "performance", executable: URL(fileURLWithPath: CommandLine.arguments[5])),
]

func modelIdentifier() -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/sysctl")
    process.arguments = ["-n", "hw.model"]
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = FileHandle.nullDevice
    do {
        try process.run()
        process.waitUntilExit()
        return String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? "unknown"
    } catch {
        return "unknown"
    }
}

func hasVisibleWindow(pid: pid_t) -> Bool {
    guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID)
        as? [[String: Any]] else {
        return false
    }
    return windows.contains { window in
        (window[kCGWindowOwnerPID as String] as? pid_t) == pid
            && (window[kCGWindowLayer as String] as? Int) == 0
            && (window[kCGWindowAlpha as String] as? Double ?? 0) > 0
    }
}

func startupTrace(at url: URL) -> [String: Double] {
    guard let contents = try? String(contentsOf: url, encoding: .utf8) else {
        return [:]
    }
    var metrics: [String: Double] = [:]
    for line in contents.split(whereSeparator: \.isNewline).dropFirst() {
        let columns = line.split(separator: ",", omittingEmptySubsequences: false)
        guard columns.count == 3, let start = Double(columns[1]) else { continue }
        if let duration = Double(columns[2]) {
            metrics["\(columns[0])_duration_ms"] = duration
        } else {
            metrics["\(columns[0])_ms"] = start
        }
    }
    return metrics
}

func launch(
    _ target: Target,
    run: Int,
    root: URL,
    removeProfile: Bool,
    profileTemplate: URL?
) -> Result {
    guard FileManager.default.isExecutableFile(atPath: target.executable.path) else {
        fail("not an executable file: \(target.executable.path)")
    }
    let home = root.appendingPathComponent("home", isDirectory: true)
    let data = root.appendingPathComponent("data", isDirectory: true)
    let ladybird = root.appendingPathComponent("ladybird", isDirectory: true)
    let downloads = root.appendingPathComponent("downloads", isDirectory: true)
    let trace = root.appendingPathComponent("startup.csv")
    do {
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: ladybird, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: downloads, withIntermediateDirectories: true)
        if let profileTemplate, !FileManager.default.fileExists(atPath: data.path) {
            try FileManager.default.copyItem(at: profileTemplate, to: data)
        } else {
            try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        }
        try? FileManager.default.removeItem(at: trace)
    } catch {
        fail("could not create isolated profile: \(error)")
    }

    let process = Process()
    process.executableURL = target.executable
    var environment = ProcessInfo.processInfo.environment
    environment["HOME"] = home.path
    environment["ELARIS_DATA_DIR"] = data.path
    environment["ELARIS_LADYBIRD_PROFILE_DIR"] = ladybird.path
    environment["ELARIS_DOWNLOAD_DIR"] = downloads.path
    environment["ELARIS_STARTUP_PERF"] = "1"
    environment["ELARIS_STARTUP_PERF_FILE"] = trace.path
    process.environment = environment

    let started = DispatchTime.now().uptimeNanoseconds
    do {
        try process.run()
    } catch {
        fail("could not launch \(target.label): \(error)")
    }

    let visibleDeadline = Date().addingTimeInterval(60)
    while Date() < visibleDeadline && process.isRunning && !hasVisibleWindow(pid: process.processIdentifier) {
        usleep(10_000)
    }
    guard process.isRunning, hasVisibleWindow(pid: process.processIdentifier) else {
        process.terminate()
        process.waitUntilExit()
        fail("timed out waiting for \(target.label)'s first visible window")
    }
    let visibleMs = Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000_000

    let settleSeconds = Double(ProcessInfo.processInfo.environment["ELARIS_STARTUP_SETTLE_SECONDS"] ?? "5") ?? 5
    Thread.sleep(forTimeInterval: max(0, settleSeconds))
    process.terminate()
    let closeDeadline = Date().addingTimeInterval(15)
    while process.isRunning && Date() < closeDeadline {
        usleep(20_000)
    }
    if process.isRunning {
        kill(process.processIdentifier, SIGKILL)
    }
    process.waitUntilExit()

    var metrics = startupTrace(at: trace)
    metrics["first_visible_window_ms"] = visibleMs
    if removeProfile {
        try? FileManager.default.removeItem(at: root)
    }
    return Result(target: target.label, run: run, metrics: metrics)
}

func percentile(_ values: [Double], _ fraction: Double) -> Double? {
    guard !values.isEmpty else { return nil }
    let sorted = values.sorted()
    let rank = max(1, Int(ceil(fraction * Double(sorted.count))))
    return sorted[rank - 1]
}

func median(_ values: [Double]) -> Double? {
    guard !values.isEmpty else { return nil }
    let sorted = values.sorted()
    let middle = sorted.count / 2
    if sorted.count.isMultiple(of: 2) {
        return (sorted[middle - 1] + sorted[middle]) / 2
    }
    return sorted[middle]
}

let workload = profileMode == "fresh"
    ? "fresh isolated Elaris and Ladybird profiles"
    : "isolated persistent profile, seeded by one unmeasured launch"
let workloadDescription = profileTemplate.map { _ in "\(workload) from a cloned Elaris profile template" } ?? workload
fputs("# model=\(modelIdentifier()), os=\(ProcessInfo.processInfo.operatingSystemVersionString), build=\(build), refresh_hz=\(refreshHz), workload=\(workloadDescription), runs=\(repetitions)\n", stderr)
print("browser,run,first_visible_window_ms,first_ui_frame_drawn_ms,first_interactive_ui_poll_ms,first_usable_webview_frame_ms,application_state_construction_ms,storage_initialization_ms,database_open_and_migrations_ms")

var results: [Result] = []
var profiles: [String: URL] = [:]
if profileMode == "warm" {
    for target in targets {
        let profile = FileManager.default.temporaryDirectory
            .appendingPathComponent("elaris-startup-\(target.label)-\(UUID().uuidString)", isDirectory: true)
        profiles[target.label] = profile
        _ = launch(target, run: 0, root: profile, removeProfile: false, profileTemplate: profileTemplate)
    }
}
for run in 1...repetitions {
    let order: [Target] = run.isMultiple(of: 2) ? Array(targets.reversed()) : targets
    for target in order {
        let profile = profiles[target.label] ?? FileManager.default.temporaryDirectory
            .appendingPathComponent("elaris-startup-\(UUID().uuidString)", isDirectory: true)
        let result = launch(
            target,
            run: run,
            root: profile,
            removeProfile: profileMode == "fresh",
            profileTemplate: profileTemplate
        )
        result.metrics["first_visible_window_ms"].map { visibleMs in
            print("\(result.target),\(run),\(String(format: "%.3f", visibleMs)),\(result.metrics["first_ui_frame_drawn_ms"].map { String(format: "%.3f", $0) } ?? ""),\(result.metrics["first_interactive_ui_poll_ms"].map { String(format: "%.3f", $0) } ?? ""),\(result.metrics["first_usable_webview_frame_ms"].map { String(format: "%.3f", $0) } ?? ""),\(result.metrics["application_state_construction_duration_ms"].map { String(format: "%.3f", $0) } ?? ""),\(result.metrics["storage_initialization_duration_ms"].map { String(format: "%.3f", $0) } ?? ""),\(result.metrics["database_open_and_migrations_duration_ms"].map { String(format: "%.3f", $0) } ?? "")")
        }
        results.append(result)
    }
}

let metricNames = [
    "first_visible_window_ms",
    "first_ui_frame_drawn_ms",
    "first_interactive_ui_poll_ms",
    "first_usable_webview_frame_ms",
    "application_state_construction_duration_ms",
    "storage_initialization_duration_ms",
    "database_open_and_migrations_duration_ms",
]
print("\nbrowser,metric,median,p95,samples")
for target in targets {
    let phaseMetrics = results
        .filter { $0.target == target.label }
        .flatMap { $0.metrics.keys }
        .filter { $0.hasSuffix("_duration_ms") || $0.hasSuffix("_ms") }
        .reduce(into: Set<String>()) { $0.insert($1) }
    for metric in metricNames + phaseMetrics.sorted().filter({ !metricNames.contains($0) }) {
        let values = results
            .filter { $0.target == target.label }
            .compactMap { $0.metrics[metric] }
        guard let median = median(values), let p95 = percentile(values, 0.95) else { continue }
        print("\(target.label),\(metric),\(String(format: "%.3f", median)),\(String(format: "%.3f", p95)),\(values.count)")
    }
}
for profile in profiles.values {
    try? FileManager.default.removeItem(at: profile)
}
