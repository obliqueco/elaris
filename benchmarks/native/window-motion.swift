// SPDX-License-Identifier: GPL-3.0-only
// swiftc -parse-as-library -O benchmarks/native/window-motion.swift -o /tmp/window-motion
// /tmp/window-motion PID seconds [wheel|burst|paced|paced-warm] > motion.csv
import AppKit
import ScreenCaptureKit

final class Motion: NSObject, SCStreamOutput {
  private var previous: [UInt32] = []

  func stream(
    _ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer,
    of type: SCStreamOutputType
  ) {
    guard let buffer = sample.imageBuffer else { return }
    CVPixelBufferLockBaseAddress(buffer, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(buffer) else { return }
    let width = CVPixelBufferGetWidth(buffer)
    let height = CVPixelBufferGetHeight(buffer)
    let pitch = CVPixelBufferGetBytesPerRow(buffer)
    // The alternating rows of scroll.html move through this strip.
    let column = (height / 4..<height * 3 / 4).map {
      base.load(fromByteOffset: $0 * pitch + (width * 3 / 4) * 4, as: UInt32.self)
    }
    if column != previous {
      print(sample.presentationTimeStamp.seconds)
      previous = column
    }
  }
}

enum CaptureError: Error { case lostTarget }

@main
struct Capture {
  static func main() async throws {
    _ = NSApplication.shared
    let args = CommandLine.arguments
    guard (3...4).contains(args.count), let pid = Int32(args[1]), pid > 0,
      let seconds = UInt64(args[2]), seconds > 0, seconds <= UInt64.max / 120
    else { fatalError("Expected PID and seconds") }
    let content = try await SCShareableContent.excludingDesktopWindows(
      true, onScreenWindowsOnly: true)
    let windows = content.windows.filter { $0.owningApplication?.processID == pid }
    guard let window = windows.max(by: { $0.frame.width < $1.frame.width })
    else { fatalError("No visible window for PID") }
    let config = SCStreamConfiguration()
    config.width = Int(window.frame.width)
    config.height = Int(window.frame.height)
    config.pixelFormat = kCVPixelFormatType_32BGRA
    config.minimumFrameInterval = .zero
    config.showsCursor = false
    let stream = SCStream(
      filter: SCContentFilter(desktopIndependentWindow: window),
      configuration: config, delegate: nil)
    let output = Motion()
    try stream.addStreamOutput(
      output, type: .screen, sampleHandlerQueue: DispatchQueue(label: "motion"))
    try await stream.startCapture()
    if args.count == 4 {
      let burst = args[3] == "burst"
      let warm = args[3] == "paced-warm"
      let paced = warm || args[3] == "paced"
      guard paced || burst || args[3] == "wheel" else { fatalError("Unknown input mode") }
      let interval = Duration.milliseconds(burst ? 15 : 190)
      let rate: UInt64 = paced ? 120 : burst ? 60 : 5
      let delta: Int32 = paced ? -2 : burst ? -4 : -32
      let point = CGPoint(x: window.frame.midX, y: window.frame.midY)

      // Keep two samples per 60 Hz refresh without accumulating guard and scheduling costs.
      let clock = ContinuousClock()
      var start = clock.now
      for index in (warm ? 0 : 1)...seconds * rate {
        if paced {
          let offset = Duration.seconds(Double(index) / Double(rate))
          try await clock.sleep(until: start + offset, tolerance: .zero)
        } else {
          try await Task.sleep(for: interval)
        }
        guard
          let event = CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel,
            wheelCount: 1, wheel1: delta, wheel2: 0, wheel3: 0)
        else { fatalError("Cannot create wheel event") }
        event.location = point
        event.setIntegerValueField(
          .mouseEventWindowUnderMousePointer, value: Int64(window.windowID))
        event.setIntegerValueField(
          .mouseEventWindowUnderMousePointerThatCanHandleThisEvent, value: Int64(window.windowID))
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
          NSWindow.windowNumber(
            at: NSPoint(x: point.x, y: CGFloat(CGDisplayPixelsHigh(CGMainDisplayID())) - point.y),
            belowWindowWithWindowNumber: 0) == Int(window.windowID)
        else { throw CaptureError.lostTarget }
        if index == 0 {
          // Pay first-post setup before starting the measured deadlines.
          event.post(tap: .cgSessionEventTap)
          try await Task.sleep(for: .milliseconds(350))
          start = clock.now
          continue
        }
        print("wheel", CMClockGetTime(CMClockGetHostTimeClock()).seconds)
        event.post(tap: .cgSessionEventTap)
      }
      try await Task.sleep(for: interval)
    } else {
      try await Task.sleep(for: .seconds(seconds))
    }
    try await stream.stopCapture()
  }
}
