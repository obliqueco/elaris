import AppKit
import SwiftUI

public typealias ElarisAction = @convention(c) (UnsafeMutableRawPointer?) -> Void

@available(macOS 11.0, *)
private struct ElarisButton: View {
    var title: String
    var symbol: String?
    var enabled: Bool
    var action: ElarisAction?
    var context: UnsafeMutableRawPointer?

    @ViewBuilder
    var body: some View {
        let button = Button {
            guard enabled else { return }
            action?(context)
        } label: {
            if let symbol {
                Image(systemName: symbol).accessibilityLabel(title.isEmpty ? symbol.replacingOccurrences(of: ".", with: " ") : title)
            } else {
                Text(title)
            }
        }
        .disabled(!enabled)

        if #available(macOS 26.0, *) {
            button.buttonStyle(.glass)
        } else {
            button.buttonStyle(.bordered)
        }
    }
}

private func requireMainThread() {
    precondition(Thread.isMainThread, "Elaris SwiftUI bridge must be used on the main thread")
}

@_cdecl("elaris_swiftui_button_create")
public func elarisSwiftUIButtonCreate(
    _ title: UnsafePointer<CChar>, _ symbol: UnsafePointer<CChar>?, _ enabled: Bool,
    _ action: ElarisAction?, _ context: UnsafeMutableRawPointer?
) -> UnsafeMutableRawPointer? {
    requireMainThread()
    guard #available(macOS 11.0, *) else { return nil }
    let root = ElarisButton(title: String(cString: title), symbol: symbol.map(String.init(cString:)), enabled: enabled, action: action, context: context)
    return Unmanaged.passRetained(NSHostingView(rootView: root)).toOpaque()
}

@_cdecl("elaris_swiftui_button_update")
public func elarisSwiftUIButtonUpdate(
    _ host: UnsafeMutableRawPointer, _ title: UnsafePointer<CChar>, _ symbol: UnsafePointer<CChar>?,
    _ enabled: Bool, _ action: ElarisAction?, _ context: UnsafeMutableRawPointer?
) {
    requireMainThread()
    guard #available(macOS 11.0, *) else { return }
    let view = Unmanaged<NSHostingView<ElarisButton>>.fromOpaque(host).takeUnretainedValue()
    view.rootView = ElarisButton(title: String(cString: title), symbol: symbol.map(String.init(cString:)), enabled: enabled, action: action, context: context)
}

@_cdecl("elaris_swiftui_button_preferred_size")
public func elarisSwiftUIButtonPreferredSize(_ host: UnsafeMutableRawPointer, _ width: UnsafeMutablePointer<Double>, _ height: UnsafeMutablePointer<Double>) {
    requireMainThread()
    guard #available(macOS 11.0, *) else { width.pointee = 0; height.pointee = 0; return }
    let view = Unmanaged<NSHostingView<ElarisButton>>.fromOpaque(host).takeUnretainedValue()
    let size = view.fittingSize
    width.pointee = size.width
    height.pointee = size.height
}

