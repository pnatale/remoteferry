import AVKit
import SwiftUI
import UIKit

/// The remote screen: video, local pointer, touch gestures, mouse/trackpad,
/// keyboards and Picture in Picture.
struct RemoteScreen: UIViewRepresentable {
    @ObservedObject var session: RemoteSession
    @Binding var keyboard: Bool
    var zoomResetToken: Int

    func makeUIView(context: Context) -> RemoteScreenView {
        RemoteScreenView(session: session)
    }

    func updateUIView(_ view: RemoteScreenView, context: Context) {
        view.onKeyboardChange = { visible in
            if keyboard != visible { DispatchQueue.main.async { keyboard = visible } }
        }
        view.setKeyboard(keyboard)
        if view.zoomResetToken != zoomResetToken {
            view.zoomResetToken = zoomResetToken
            view.resetZoom()
        }
        view.setNeedsLayout()
    }
}

final class RemoteScreenView: UIView, UIGestureRecognizerDelegate, UIPointerInteractionDelegate {
    let session: RemoteSession
    var onKeyboardChange: ((Bool) -> Void)?
    var zoomResetToken = 0

    private let cursor = CursorView()
    private let keyInput = KeyInputView()
    private var pip: AVPictureInPictureController?
    private let pipDelegate = PiPDelegate()
    private var accessory: UIHostingController<SpecialKeysBar>?

    private var zoom: CGFloat = 1
    private var offset = CGPoint.zero
    private var content = CGRect.zero

    private var scrollRemainder = CGPoint.zero
    private var lastTap: TimeInterval = 0
    private var dragging = false

    private var trackpad: Bool { Prefs.touchMode != "direct" }

    init(session: RemoteSession) {
        self.session = session
        super.init(frame: .zero)
        backgroundColor = .black
        clipsToBounds = true
        isMultipleTouchEnabled = true
        layer.addSublayer(session.decoder.layer)
        addSubview(cursor)
        addSubview(keyInput)
        keyInput.owner = self
        keyInput.frame = CGRect(x: -10, y: -10, width: 1, height: 1)

        let bar = UIHostingController(rootView: SpecialKeysBar(session: session, compact: true))
        bar.view.backgroundColor = .clear
        bar.sizingOptions = [.intrinsicContentSize]
        bar.view.frame = CGRect(x: 0, y: 0, width: 400, height: 112)
        bar.view.autoresizingMask = .flexibleWidth
        accessory = bar
        keyInput.accessory = bar.view

        setupGestures()
        addInteraction(UIPointerInteraction(delegate: self))
        setupPiP()
    }

    required init?(coder: NSCoder) { fatalError() }

    // MARK: - Layout

    override func layoutSubviews() {
        super.layoutSubviews()
        layoutContent()
    }

    private func layoutContent() {
        let b = bounds
        let v = session.videoSize
        guard b.width > 0, b.height > 0 else { return }
        var base = b
        if v.width > 0, v.height > 0 {
            let sx = b.width / v.width, sy = b.height / v.height
            let s = session.fill ? max(sx, sy) : min(sx, sy)
            base.size = CGSize(width: v.width * s, height: v.height * s)
        }
        let size = CGSize(width: base.width * zoom, height: base.height * zoom)
        offset = clamp(offset, size: size)
        content = CGRect(x: (b.width - size.width) / 2 + offset.x, y: (b.height - size.height) / 2 + offset.y,
                         width: size.width, height: size.height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        session.decoder.layer.frame = content
        CATransaction.commit()
        cursor.isHidden = !session.showPointer || !session.receiving
        cursor.frame.origin = CGPoint(x: content.minX + session.pointer.x * content.width,
                                      y: content.minY + session.pointer.y * content.height)
    }

    /// Keep the content covering the view where it is larger than the view.
    private func clamp(_ o: CGPoint, size: CGSize) -> CGPoint {
        let maxX = max(0, (size.width - bounds.width) / 2)
        let maxY = max(0, (size.height - bounds.height) / 2)
        return CGPoint(x: min(max(o.x, -maxX), maxX), y: min(max(o.y, -maxY), maxY))
    }

    func resetZoom() {
        zoom = 1
        offset = .zero
        setNeedsLayout()
    }

    /// When zoomed (or filling), slide the view so the pointer stays visible.
    private func follow() {
        layoutContent()
        let p = CGPoint(x: content.minX + session.pointer.x * content.width,
                        y: content.minY + session.pointer.y * content.height)
        let margin: CGFloat = 40
        var d = CGPoint.zero
        if p.x < margin { d.x = margin - p.x } else if p.x > bounds.width - margin { d.x = bounds.width - margin - p.x }
        if p.y < margin { d.y = margin - p.y } else if p.y > bounds.height - margin { d.y = bounds.height - margin - p.y }
        if d != .zero {
            offset.x += d.x
            offset.y += d.y
            layoutContent()
        }
    }

    private func normalized(_ p: CGPoint) -> CGPoint? {
        guard content.width > 0, content.contains(p) else { return nil }
        return CGPoint(x: (p.x - content.minX) / content.width, y: (p.y - content.minY) / content.height)
    }

    // MARK: - Touch gestures

    private func setupGestures() {
        let touches = [NSNumber(value: UITouch.TouchType.direct.rawValue)]

        let tap = UITapGestureRecognizer(target: self, action: #selector(onTap(_:)))
        tap.allowedTouchTypes = touches
        addGestureRecognizer(tap)

        let twoTap = UITapGestureRecognizer(target: self, action: #selector(onTwoFingerTap(_:)))
        twoTap.numberOfTouchesRequired = 2
        twoTap.allowedTouchTypes = touches
        addGestureRecognizer(twoTap)
        tap.require(toFail: twoTap)

        let long = UILongPressGestureRecognizer(target: self, action: #selector(onLongPress(_:)))
        long.minimumPressDuration = 0.5
        long.allowedTouchTypes = touches
        addGestureRecognizer(long)

        let pan = UIPanGestureRecognizer(target: self, action: #selector(onPan(_:)))
        pan.maximumNumberOfTouches = 1
        pan.allowedTouchTypes = touches
        pan.delegate = self
        addGestureRecognizer(pan)

        let scroll = UIPanGestureRecognizer(target: self, action: #selector(onScroll(_:)))
        scroll.minimumNumberOfTouches = 2
        scroll.maximumNumberOfTouches = 2
        scroll.allowedTouchTypes = touches
        scroll.delegate = self
        addGestureRecognizer(scroll)

        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(onPinch(_:)))
        pinch.delegate = self
        addGestureRecognizer(pinch)

        // Mouse / trackpad on iPad: the pointer maps directly onto the screen.
        let pointerTouches = [NSNumber(value: UITouch.TouchType.indirectPointer.rawValue)]
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(onHover(_:)))
        addGestureRecognizer(hover)

        let click = UITapGestureRecognizer(target: self, action: #selector(onPointerClick(_:)))
        click.allowedTouchTypes = pointerTouches
        click.buttonMaskRequired = .primary
        addGestureRecognizer(click)

        let rightClick = UITapGestureRecognizer(target: self, action: #selector(onPointerRightClick(_:)))
        rightClick.allowedTouchTypes = pointerTouches
        rightClick.buttonMaskRequired = .secondary
        addGestureRecognizer(rightClick)

        let drag = UIPanGestureRecognizer(target: self, action: #selector(onPointerDrag(_:)))
        drag.allowedTouchTypes = pointerTouches
        drag.allowedScrollTypesMask = []
        addGestureRecognizer(drag)

        let wheel = UIPanGestureRecognizer(target: self, action: #selector(onWheel(_:)))
        wheel.allowedScrollTypesMask = .all
        wheel.maximumNumberOfTouches = 0
        addGestureRecognizer(wheel)
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        // Pinch and two-finger scroll may run together; nothing else does.
        (g is UIPinchGestureRecognizer && other is UIPanGestureRecognizer) ||
            (other is UIPinchGestureRecognizer && g is UIPanGestureRecognizer)
    }

    private func pointAt(_ g: UIGestureRecognizer) -> Bool {
        guard let p = normalized(g.location(in: self)) else { return false }
        session.move(to: p)
        return true
    }

    @objc private func onTap(_ g: UITapGestureRecognizer) {
        if !trackpad, !pointAt(g) { return }
        session.click(0)
        lastTap = CACurrentMediaTime()
        setNeedsLayout()
    }

    @objc private func onTwoFingerTap(_ g: UITapGestureRecognizer) {
        session.click(2)
    }

    @objc private func onLongPress(_ g: UILongPressGestureRecognizer) {
        guard g.state == .began else { return }
        if !trackpad, !pointAt(g) { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        session.click(2)
        setNeedsLayout()
    }

    @objc private func onPan(_ g: UIPanGestureRecognizer) {
        switch g.state {
        case .began:
            // Trackpad: tap then drag = hold the button (select, move windows).
            // Direct: dragging always holds the button.
            if trackpad {
                dragging = CACurrentMediaTime() - lastTap < 0.35
            } else {
                dragging = pointAt(g)
            }
            if dragging { session.button(0, down: true) }
        case .changed:
            if trackpad {
                let t = g.translation(in: self)
                g.setTranslation(.zero, in: self)
                let v = g.velocity(in: self)
                let speed = hypot(v.x, v.y)
                let gain = min(2.6, 1 + speed / 1400)       // gentle acceleration
                guard content.width > 0 else { return }
                session.move(to: CGPoint(x: session.pointer.x + t.x * gain / content.width,
                                         y: session.pointer.y + t.y * gain / content.height))
                follow()
            } else {
                _ = pointAt(g)
                setNeedsLayout()
            }
        default:
            if dragging { session.button(0, down: false) }
            dragging = false
        }
    }

    @objc private func onScroll(_ g: UIPanGestureRecognizer) {
        if g.state == .began { scrollRemainder = .zero }
        guard g.state == .changed else { return }
        let t = g.translation(in: self)
        g.setTranslation(.zero, in: self)
        emitWheel(dx: -t.x, dy: -t.y, step: 18)
    }

    private func emitWheel(dx: CGFloat, dy: CGFloat, step: CGFloat) {
        scrollRemainder.x += dx
        scrollRemainder.y += dy
        let nx = Int(scrollRemainder.x / step), ny = Int(scrollRemainder.y / step)
        scrollRemainder.x -= CGFloat(nx) * step
        scrollRemainder.y -= CGFloat(ny) * step
        session.wheel(dx: nx, dy: ny)
    }

    @objc private func onPinch(_ g: UIPinchGestureRecognizer) {
        guard g.state == .changed || g.state == .began else { return }
        let anchor = g.location(in: self)
        let old = zoom
        zoom = min(max(zoom * g.scale, 1), 5)
        g.scale = 1
        // Zoom around the fingers.
        let center = CGPoint(x: bounds.midX + offset.x, y: bounds.midY + offset.y)
        let k = zoom / old
        offset.x += (anchor.x - center.x) * (1 - k)
        offset.y += (anchor.y - center.y) * (1 - k)
        layoutContent()
    }

    // Mouse / trackpad (iPad)
    @objc private func onHover(_ g: UIHoverGestureRecognizer) {
        guard g.state == .changed || g.state == .began, let p = normalized(g.location(in: self)) else { return }
        session.move(to: p)
        setNeedsLayout()
    }

    @objc private func onPointerClick(_ g: UITapGestureRecognizer) {
        _ = pointAt(g)
        session.click(0)
    }

    @objc private func onPointerRightClick(_ g: UITapGestureRecognizer) {
        _ = pointAt(g)
        session.click(2)
    }

    @objc private func onPointerDrag(_ g: UIPanGestureRecognizer) {
        switch g.state {
        case .began:
            _ = pointAt(g)
            session.button(0, down: true)
        case .changed:
            _ = pointAt(g)
            setNeedsLayout()
        default:
            session.button(0, down: false)
        }
    }

    @objc private func onWheel(_ g: UIPanGestureRecognizer) {
        if g.state == .began { scrollRemainder = .zero }
        guard g.state == .changed else { return }
        let t = g.translation(in: self)
        g.setTranslation(.zero, in: self)
        emitWheel(dx: -t.x, dy: -t.y, step: 24)
    }

    // The local mouse pointer is hidden over the remote screen: the remote one is drawn.
    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        .hidden()
    }

    // MARK: - Keyboard

    /// Called from updateUIView: first-responder changes there re-enter
    /// SwiftUI's update (a cycle that hangs the app, seen when returning from
    /// the background) and, after a toolbar tap, SwiftUI takes focus back at
    /// the end of the gesture. So they always happen on the next turn.
    func setKeyboard(_ visible: Bool) {
        guard visible != keyInput.isFirstResponder else { return }
        DispatchQueue.main.async { [self] in
            if visible, !keyInput.isFirstResponder {
                _ = keyInput.becomeFirstResponder()
            } else if !visible, keyInput.isFirstResponder {
                _ = keyInput.resignFirstResponder()
            }
        }
    }

    override var canBecomeFirstResponder: Bool { true }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        // Hardware keyboards work without showing the on-screen one.
        if window != nil { DispatchQueue.main.async { if !self.keyInput.isFirstResponder { self.becomeFirstResponder() } } }
    }

    fileprivate func keyboardDidChange(_ visible: Bool) {
        onKeyboardChange?(visible)
        // Keep hardware keys coming to this view once the keyboard is closed.
        if !visible {
            DispatchQueue.main.async { [self] in
                if window != nil, !keyInput.isFirstResponder, !isFirstResponder { _ = becomeFirstResponder() }
            }
        }
    }

    /// Hardware key presses. Returns true if handled.
    fileprivate func handlePresses(_ presses: Set<UIPress>, down: Bool) -> Bool {
        var handled = false
        for press in presses {
            guard let key = press.key, let code = KeyMap.code(forHID: key.keyCode) else { continue }
            session.key(code, down: down)
            handled = true
        }
        return handled
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !handlePresses(presses, down: true) { super.pressesBegan(presses, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !handlePresses(presses, down: false) { super.pressesEnded(presses, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !handlePresses(presses, down: false) { super.pressesCancelled(presses, with: event) }
    }

    // MARK: - Picture in Picture

    private func setupPiP() {
        guard AVPictureInPictureController.isPictureInPictureSupported() else { return }
        let source = AVPictureInPictureController.ContentSource(sampleBufferDisplayLayer: session.decoder.layer,
                                                                playbackDelegate: pipDelegate)
        let controller = AVPictureInPictureController(contentSource: source)
        controller.canStartPictureInPictureAutomaticallyFromInline = Prefs.pictureInPicture
        controller.requiresLinearPlayback = true
        pip = controller
    }
}

/// Live stream: always "playing", no timeline.
final class PiPDelegate: NSObject, AVPictureInPictureSampleBufferPlaybackDelegate {
    func pictureInPictureController(_ c: AVPictureInPictureController, setPlaying playing: Bool) {}
    func pictureInPictureControllerTimeRangeForPlayback(_ c: AVPictureInPictureController) -> CMTimeRange {
        CMTimeRange(start: .negativeInfinity, duration: .positiveInfinity)
    }
    func pictureInPictureControllerIsPlaybackPaused(_ c: AVPictureInPictureController) -> Bool { false }
    func pictureInPictureController(_ c: AVPictureInPictureController, didTransitionToRenderSize size: CMVideoDimensions) {}
    func pictureInPictureController(_ c: AVPictureInPictureController, skipByInterval interval: CMTime,
                                    completion: @escaping () -> Void) { completion() }
}

/// The arrow drawn at the remote pointer position.
final class CursorView: UIView {
    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: 18, height: 24))
        isOpaque = false
        isUserInteractionEnabled = false
    }
    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ rect: CGRect) {
        let p = UIBezierPath()
        p.move(to: CGPoint(x: 1, y: 1))
        p.addLine(to: CGPoint(x: 1, y: 20))
        p.addLine(to: CGPoint(x: 6, y: 15))
        p.addLine(to: CGPoint(x: 9.5, y: 22))
        p.addLine(to: CGPoint(x: 12.5, y: 20.6))
        p.addLine(to: CGPoint(x: 9.1, y: 13.8))
        p.addLine(to: CGPoint(x: 16, y: 13.8))
        p.close()
        p.lineJoinStyle = .round
        p.lineWidth = 1.4
        UIColor.white.setFill()
        p.fill()
        UIColor.black.setStroke()
        p.stroke()
    }
}

/// Invisible text input: brings up the on-screen keyboard with the special
/// keys row above it, and turns what is typed into key presses.
final class KeyInputView: UIView, UIKeyInput {
    weak var owner: RemoteScreenView?
    var accessory: UIView?

    override var canBecomeFirstResponder: Bool { true }
    override var inputAccessoryView: UIView? { accessory }

    var autocorrectionType: UITextAutocorrectionType = .no
    var autocapitalizationType: UITextAutocapitalizationType = .none
    var spellCheckingType: UITextSpellCheckingType = .no
    var smartQuotesType: UITextSmartQuotesType = .no
    var smartDashesType: UITextSmartDashesType = .no
    var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
    var keyboardType: UIKeyboardType = .asciiCapable
    var returnKeyType: UIReturnKeyType = .default

    var hasText: Bool { true }

    func insertText(_ text: String) {
        owner?.session.type(text)
    }

    func deleteBackward() {
        owner?.session.tap("Backspace")
    }

    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { owner?.keyboardDidChange(true) }
        return ok
    }

    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok { owner?.keyboardDidChange(false) }
        return ok
    }

    // A hardware keyboard while the on-screen one is up: send real key codes.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if owner?.handlePresses(presses, down: true) != true { super.pressesBegan(presses, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if owner?.handlePresses(presses, down: false) != true { super.pressesEnded(presses, with: event) }
    }
}
