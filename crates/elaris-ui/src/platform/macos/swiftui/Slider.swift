import SwiftUI

@available(macOS 12.0, *)
struct ElarisSlider: View {
    @ObservedObject var model: ElarisModel
    let continuous: Bool
    @State private var draft: Double?
    @Environment(\.layoutDirection) private var direction

    private var range: ClosedRange<Double> { model.properties.range }
    private var step: Double { model.properties.step }

    private func clamped(_ value: Double) -> Double {
        min(max(value, range.lowerBound), range.upperBound)
    }

    private var value: Binding<Double> {
        if continuous { return model.number }
        return Binding(get: { clamped(draft ?? model.value) }, set: { next in
            if draft != nil {
                draft = next
            } else {
                model.number.wrappedValue = next
            }
        })
    }

    private func editing(_ active: Bool) {
        if active {
            if !continuous { draft = model.value }
        } else if let final = draft {
            draft = nil
            model.number.wrappedValue = clamped(final)
        }
    }

    @ViewBuilder
    private var slider: some View {
        let control = Slider(value: value, in: range) {
            Text(model.accessibleName)
        } onEditingChanged: { editing($0) }
        .labelsHidden()
        if continuous {
            control
        } else {
            control.accessibilityValue(Text(value.wrappedValue, format: .number.precision(.fractionLength(0...1))))
        }
    }

    var body: some View {
        #if compiler(>=5.9)
        if #available(macOS 14.0, *), step > 0 {
            slider
                .focusable(interactions: .activate)
                .onKeyPress(phases: [.down, .repeat], action: keyPress)
                .accessibilityAdjustableAction { change in
                    switch change {
                    case .increment: adjust(step)
                    case .decrement: adjust(-step)
                    @unknown default: break
                    }
                }
        } else {
            slider
        }
        #else
        slider
        #endif
    }

    private func adjust(_ delta: Double) {
        value.wrappedValue = clamped(value.wrappedValue + delta)
    }

    #if compiler(>=5.9)
    @available(macOS 14.0, *)
    private func keyPress(_ press: KeyPress) -> KeyPress.Result {
        guard press.modifiers.isDisjoint(with: [.command, .control, .option]) else { return .ignored }
        let delta = step * (press.modifiers.contains(.shift) ? 10 : 1)
        switch press.key {
        case .leftArrow: adjust(direction == .rightToLeft ? delta : -delta)
        case .rightArrow: adjust(direction == .rightToLeft ? -delta : delta)
        case .upArrow: adjust(delta)
        case .downArrow: adjust(-delta)
        case .pageUp: adjust(10 * step)
        case .pageDown: adjust(-10 * step)
        case .home: value.wrappedValue = range.lowerBound
        case .end: value.wrappedValue = range.upperBound
        default: return .ignored
        }
        return .handled
    }
    #endif
}
