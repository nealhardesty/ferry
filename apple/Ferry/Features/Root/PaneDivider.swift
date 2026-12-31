import SwiftUI
import UIKit

/// What a person does with the panes, wherever it is asked for: moved with
/// an animation, and said to VoiceOver when it cannot be heard otherwise.
@MainActor
struct PaneMoves {
    let deck: PaneDeck

    private func move(_ work: () -> Void) {
        if UIAccessibility.isReduceMotionEnabled { work() } else { withAnimation(.snappy(duration: 0.3), work) }
    }

    func showTwo(from pane: BrowsePane? = nil, then show: ((BrowsePane) -> Void)? = nil) {
        let from = pane ?? deck.inUse
        let open = { [deck] in
            move { _ = deck.openOther(from: from, then: show) }
        }
        // Something is asked for in a pane that has unsaved text open.
        if deck.hasTwo, show != nil, let other = deck.other(than: from) { other.leave(open) } else { open() }
    }

    /// Closes a pane, once what is open in it may go.
    func close(_ id: PaneID) {
        guard deck.hasTwo else { return }
        deck[id].leave { move { deck.close(id) } }
    }

    /// Shows one pane, the one in use, and closes the other.
    func showOne() { close(deck.active.other) }

    func oneOrTwo() { if deck.hasTwo { showOne() } else { showTwo() } }
    func other() { move { deck.useOther() } }
    func swap() { move { deck.swap() } }
    func enlarge(_ on: Bool) { move { deck.enlarge(on) } }
    func bringBack() { move { deck.bringBack() } }
    func choose(_ split: PaneSplit) { move { deck.choose(split) } }

    func even() {
        let way = deck.plan.arrangement
        move { deck.setShare(0.5, of: way, done: true) }
    }

    /// The menu of the divider, and of the row of a pane that waits.
    func menu() -> UIMenu {
        let side = deck.plan.arrangement == .side
        func action(_ title: String, _ symbol: String, on: Bool = false, _ work: @escaping () -> Void) -> UIAction {
            UIAction(title: title, image: UIImage(systemName: symbol), state: on ? .on : .off) { _ in work() }
        }
        let moves = [
            action(
                String(localized: "Swap Panes"), side ? "arrow.left.arrow.right" : "arrow.up.arrow.down", swap),
            deck.enlarged
                ? action(String(localized: "Show Both Panes"), "rectangle.split.2x1", bringBack)
                : action(String(localized: "Enlarge This Pane"), "arrow.up.left.and.arrow.down.right") {
                    enlarge(true)
                },
        ]
        let ways: [(PaneSplit, String, String)] = [
            (.automatic, String(localized: "Arrange Automatically"), "sparkles.rectangle.stack"),
            (.side, String(localized: "Side by Side"), "rectangle.split.2x1"),
            (.stacked, String(localized: "One Above the Other"), "rectangle.split.1x2"),
        ]
        let arrange = ways.map { split, title, symbol in
            action(title, symbol, on: deck.split == split) { choose(split) }
        }
        return UIMenu(children: [
            UIMenu(options: .displayInline, children: moves),
            UIMenu(options: .displayInline, children: arrange),
            UIMenu(
                options: .displayInline,
                children: [action(String(localized: "Show One Pane"), "rectangle", showOne)]),
        ])
    }
}

/// Between the panes (SPEC §16.1): dragged, it gives one more room; tapped
/// twice it makes them even; tapped once it opens a menu.
struct PaneDivider: UIViewRepresentable {
    @Environment(PaneDeck.self) private var deck
    let plan: WindowPlan

    func makeUIView(context: Context) -> DividerControl { DividerControl(deck: deck) }

    func updateUIView(_ view: DividerControl, context: Context) { view.stand(as: plan) }
}

final class DividerControl: UIView {
    private let deck: PaneDeck
    private var plan = WindowPlan(WindowPlan.Given(size: .zero))
    /// Between the finger and the divider's middle, while it is dragged.
    private var held: CGFloat = 0
    private let line = UIView()
    private let grip = UIView()
    /// Holds the menu, which the system opens at it.
    private let button = UIButton(type: .custom)

    private var isSide: Bool { plan.arrangement == .side }

    init(deck: PaneDeck) {
        self.deck = deck
        super.init(frame: .zero)
        line.backgroundColor = .secondarySystemFill
        line.isUserInteractionEnabled = false
        grip.backgroundColor = .secondaryLabel
        grip.layer.cornerRadius = 2.5
        grip.isUserInteractionEnabled = false
        button.menu = UIMenu(children: [
            UIDeferredMenuElement.uncached { [weak self] done in
                done(self.map { PaneMoves(deck: $0.deck).menu().children } ?? [])
            }
        ])
        button.showsMenuAsPrimaryAction = true
        // The taps below decide when it opens; a finger never reaches it.
        button.isUserInteractionEnabled = false
        for part in [line, grip, button] { addSubview(part) }

        let drag = UIPanGestureRecognizer(target: self, action: #selector(drag(_:)))
        drag.delegate = self
        let twice = UITapGestureRecognizer(target: self, action: #selector(even))
        twice.numberOfTapsRequired = 2
        let once = UITapGestureRecognizer(target: self, action: #selector(open))
        once.require(toFail: twice)
        for gesture in [drag, twice, once] { addGestureRecognizer(gesture) }
        addInteraction(UIPointerInteraction(delegate: self))

        isAccessibilityElement = true
        accessibilityIdentifier = "pane.divider"
        accessibilityLabel = String(localized: "Divider Between the Panes")
        accessibilityHint = String(localized: "Opens a menu. Swipe up or down to change the sizes.")
        accessibilityTraits = [.adjustable, .button]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    func stand(as plan: WindowPlan) {
        self.plan = plan
        setNeedsLayout()
    }

    /// Large at the grip, where a finger aims, and elsewhere no wider than
    /// it must be: the lower pane's buttons begin just beyond it.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard bounds.contains(point) else { return false }
        let across = isSide ? point.x - bounds.midX : point.y - bounds.midY
        let along = isSide ? point.y - bounds.midY : point.x - bounds.midX
        return abs(across) <= 12 || abs(along) <= 44
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let thin = PanePlan.divider
        line.frame =
            isSide
            ? bounds.insetBy(dx: (bounds.width - thin) / 2, dy: 0)
            : bounds.insetBy(dx: 0, dy: (bounds.height - thin) / 2)
        let size = isSide ? CGSize(width: 5, height: 44) : CGSize(width: 44, height: 5)
        grip.frame = CGRect(
            x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2, width: size.width, height: size.height)
        button.frame = grip.frame.insetBy(dx: -8, dy: -8)
    }

    @objc private func drag(_ gesture: UIPanGestureRecognizer) {
        guard let window = superview else { return }
        drag(gesture.state, at: gesture.location(in: window))
    }

    /// A finger comes down. A drag is known for one only when it has gone
    /// some way, a long way on a slow device: the divider follows from here
    /// and not from there.
    func press(at point: CGPoint) {
        held = along(point) - along(CGPoint(x: frame.midX, y: frame.midY))
    }

    /// `point`: in the window.
    func drag(_ state: UIGestureRecognizer.State, at point: CGPoint) {
        guard let divider = plan.divider else { return }
        switch state {
        case .began, .changed, .ended, .cancelled:
            // From where the divider stands in the plan: a limit may hold it.
            let slot = along(CGPoint(x: frame.midX, y: frame.midY))
            let to = (isSide ? divider.midX : divider.midY) + (along(point) - held - slot)
            let done = state == .ended || state == .cancelled
            deck.setShare(plan.share(dividerAt: to), of: plan.arrangement, done: done)
        default: break
        }
    }

    /// The plan counts from the leading edge, which is the right one where
    /// reading goes from right to left.
    private func along(_ point: CGPoint) -> CGFloat {
        guard isSide else { return point.y }
        guard effectiveUserInterfaceLayoutDirection == .rightToLeft, let superview else { return point.x }
        return superview.bounds.width - point.x
    }

    @objc private func even() { PaneMoves(deck: deck).even() }
    @objc private func open() { button.performPrimaryAction() }

    // MARK: VoiceOver, and any other way that is not a finger

    override var accessibilityValue: String? {
        get {
            let share = deck.share(of: plan.arrangement)
            return String(localized: "First pane \(Int((share * 100).rounded())) percent")
        }
        set { _ = newValue }
    }

    override func accessibilityActivate() -> Bool {
        open()
        return true
    }

    override func accessibilityIncrement() { step(0.1) }
    override func accessibilityDecrement() { step(-0.1) }

    private func step(_ by: CGFloat) {
        let share = min(max(deck.share(of: plan.arrangement) + by, 0.1), 0.9)
        deck.setShare(share, of: plan.arrangement, done: true)
    }
}

extension DividerControl: UIGestureRecognizerDelegate {
    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        // The first finger; another beside it does not move where it began.
        if gesture.numberOfTouches == 0 { press(at: touch.location(in: superview)) }
        return true
    }
}

extension DividerControl: UIPointerInteractionDelegate {
    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        UIPointerStyle(shape: .verticalBeam(length: 0), constrainedAxes: [])
    }
}

/// The pane that waits, by name, at the foot of the one that has all the
/// room: tapped, it is back.
struct WaitingPane: View {
    @Environment(PaneDeck.self) private var deck
    @Environment(BrowseServices.self) private var services

    var body: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(spacing: 8) {
                Button {
                    UIApplication.shared.sendAction(
                        #selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                    PaneMoves(deck: deck).bringBack()
                } label: {
                    Label {
                        Text(verbatim: deck.beside?.title(services) ?? "").lineLimit(1)
                    } icon: {
                        Image(systemName: "rectangle.split.2x1")
                    }
                    .font(.subheadline)
                    .frame(maxWidth: .infinity, minHeight: WindowPlan.waitingRow - 1, alignment: .leading)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .foregroundStyle(.tint)
                .accessibilityLabel(
                    deck.plan.fitsTwo
                        ? Text("Show Both Panes") : Text("Go to the Other Pane")
                )
                .accessibilityValue(Text(verbatim: deck.beside?.title(services) ?? ""))
                .accessibilityIdentifier("pane.waiting")
                Button {
                    PaneMoves(deck: deck).showOne()
                } label: {
                    Label("Close the Other Pane", systemImage: "xmark").labelStyle(.iconOnly).tapArea()
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("pane.waiting.close")
            }
            .padding(.horizontal, 16)
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            Spacer(minLength: 0)
        }
        .background(.bar)
    }
}
