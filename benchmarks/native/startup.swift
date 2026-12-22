import AppKit
import CoreGraphics
import Foundation

struct Target {
    let label: String
    let bundlePath: String
    let processName: String
}

func fail(_ message: String) -> Never {
    fputs("startup benchmark: \(message)\n", stderr)
    exit(1)
}

guard (CommandLine.arguments.count == 4
       || (CommandLine.arguments.count == 6 && CommandLine.arguments[4] == "--reuse-elaris-profile")),
      let repetitions = Int(CommandLine.arguments[3]), repetitions > 0 else {
    fail("usage: startup <elaris.app> <ladybird.app> <repetitions> [--reuse-elaris-profile <directory>]")
}

let reusedElarisProfile = CommandLine.arguments.count == 6
    ? URL(fileURLWithPath: CommandLine.arguments[5], isDirectory: true)
    : nil

let targets = [
    Target(label: "Elaris", bundlePath: CommandLine.arguments[1], processName: "elaris"),
    Target(label: "Ladybird", bundlePath: CommandLine.arguments[2], processName: "ladybird"),
]

func visibleWindowPIDs(named processName: String) -> Set<pid_t> {
    guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else {
        return []
    }
    return Set(windows.compactMap { window in
        guard (window[kCGWindowOwnerName as String] as? String)?.localizedCaseInsensitiveCompare(processName) == .orderedSame,
              (window[kCGWindowLayer as String] as? Int) == 0,
              (window[kCGWindowAlpha as String] as? Double ?? 0) > 0,
              let pid = window[kCGWindowOwnerPID as String] as? pid_t else { return nil }
        return pid
    })
}

func measure(_ target: Target, run: Int, reusedElarisProfile: URL?) -> Double {
    let baseline = visibleWindowPIDs(named: target.processName)
    let profile: URL
    let keepsProfile: Bool
    if target.label == "Elaris", let reusedElarisProfile {
        profile = reusedElarisProfile
        keepsProfile = true
    } else {
        profile = FileManager.default.temporaryDirectory.appendingPathComponent("elaris-startup-\(UUID().uuidString)", isDirectory: true)
        keepsProfile = false
    }
    do {
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
    } catch {
        fail("cannot create isolated profile: \(error)")
    }

    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    var arguments = ["-n", "-a", target.bundlePath, "--env", "HOME=\(profile.path)"]
    if target.label == "Elaris" {
        arguments += ["--env", "ELARIS_DATA_DIR=\(profile.path)", "--env", "ELARIS_LADYBIRD_PROFILE_DIR=\(profile.path)/ladybird"]
    }
    process.arguments = arguments

    let start = DispatchTime.now().uptimeNanoseconds
    do {
        try process.run()
    } catch {
        fail("could not launch \(target.label): \(error)")
    }

    let deadline = Date().addingTimeInterval(60)
    var appPID: pid_t?
    while Date() < deadline {
        let newPIDs = visibleWindowPIDs(named: target.processName).subtracting(baseline)
        if let pid = newPIDs.first {
            appPID = pid
            break
        }
        usleep(10_000)
    }
    let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000_000
    guard let appPID else {
        fail("timed out waiting for \(target.label)'s first visible window")
    }
    print("\(target.label),\(run),\(String(format: "%.3f", elapsed))")

    _ = kill(appPID, SIGTERM)
    let closeDeadline = Date().addingTimeInterval(10)
    while Date() < closeDeadline && kill(appPID, 0) == 0 {
        usleep(20_000)
    }
    if !keepsProfile {
        try? FileManager.default.removeItem(at: profile)
    }
    return elapsed
}

print("browser,run,seconds")
for run in 1...repetitions {
    for target in targets {
        _ = measure(target, run: run, reusedElarisProfile: reusedElarisProfile)
        usleep(500_000)
    }
}
