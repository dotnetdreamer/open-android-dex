// What the icon says by itself: a card under it. Our logo, one line that says
// it, one that explains it. For a copy that Quit waits for also how far it is,
// told the way Finder tells it, and the two ways out.
//
// It is made when it is needed and thrown away when it is gone: most of the time
// this program is only the icon.

import AppKit

final class Hint: NSObject {
  /// How far a copy is. No `part`: nobody knows yet.
  struct Copying: Equatable {
    var title: String, part: Double?, detail: String
  }

  private var panel: Panel?
  private var card: Card?
  private var going: Timer?
  private var clicks: Any?

  /// `holds`: until `close`, or for five minutes. Otherwise it goes with the next click anywhere, or after a while.
  func show(on icon: NSStatusItem, _ title: String, _ note: String, holds: Bool = false) {
    put(Card(title: title, note: note), on: icon, holds: holds, seconds: holds ? 300 : 20)
  }

  func show(on icon: NSStatusItem, _ c: Copying, note: String, buttons: [(String, () -> Void)]) {
    let card = Card(title: c.title, note: note, progress: true, buttons: buttons.map { b in
      Push(b.0) { [weak self] in
        self?.close()
        b.1()
      }
    })
    card.set(c)
    put(card, on: icon, holds: false, seconds: 12)
  }

  /// The copy went on. Nothing when the card has gone: it does not come back by itself.
  func set(_ c: Copying) {
    card?.set(c)
    panel?.fit()
  }

  /// The copy is through, and there is nothing to choose any more. Says whether anybody can see that.
  func done(_ title: String, _ note: String) -> Bool {
    guard let card else { return false }
    card.done(title, note)
    panel?.fit()
    return true
  }

  func close() {
    going?.invalidate()
    if let clicks { NSEvent.removeMonitor(clicks) }
    panel?.fade()
    (panel, card, going, clicks) = (nil, nil, nil, nil)
  }

  private func put(_ card: Card, on icon: NSStatusItem, holds: Bool, seconds: Double) {
    close()
    (self.card, panel) = (card, Panel(card, under: icon.button?.window))
    stay(seconds)
    // This program is never the one in front, so macOS does not close it for us.
    if !holds { clicks = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in self?.close() } }
  }

  /// It goes by itself, but not from under the pointer.
  private func stay(_ seconds: Double) {
    going?.invalidate()
    going = .scheduledTimer(withTimeInterval: seconds, repeats: false) { [weak self] _ in
      guard let self else { return }
      if let panel, panel.frame.contains(NSEvent.mouseLocation) { stay(3) } else { close() }
    }
  }
}

/// What a card lies on. Not macOS' own bubble (NSPopover), because that hangs on
/// the icon: with an app in full screen the menu bar is above the screen's edge
/// and the icon with it, and the bubble came up half cut off and went from one
/// side of the screen to the other.
private final class Panel: NSPanel {
  private let card: Card

  init(_ card: Card, under icon: NSWindow?) {
    self.card = card
    super.init(contentRect: NSRect(origin: .zero, size: card.fittingSize), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    let round = 16.0
    let back = NSVisualEffectView(frame: NSRect(origin: .zero, size: card.fittingSize))
    (back.material, back.blendingMode, back.state) = (.popover, .behindWindow, .active)
    // The shape of the window and of its shadow: a picture of a corner, stretched in the middle.
    back.maskImage = NSImage(size: NSSize(width: round * 2 + 1, height: round * 2 + 1), flipped: false) { r in
      NSBezierPath(roundedRect: r, xRadius: round, yRadius: round).fill()
      return true
    }
    back.maskImage?.capInsets = NSEdgeInsets(top: round, left: round, bottom: round, right: round)
    back.maskImage?.resizingMode = .stretch
    card.translatesAutoresizingMaskIntoConstraints = false
    back.addSubview(card)
    NSLayoutConstraint.activate([
      card.topAnchor.constraint(equalTo: back.topAnchor), card.leadingAnchor.constraint(equalTo: back.leadingAnchor),
      card.trailingAnchor.constraint(equalTo: back.trailingAnchor), card.bottomAnchor.constraint(equalTo: back.bottomAnchor),
    ])
    contentView = back
    (isOpaque, backgroundColor, hasShadow, level) = (false, .clear, true, .statusBar)
    (hidesOnDeactivate, isReleasedWhenClosed, becomesKeyOnlyIfNeeded) = (false, false, true)
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
    setFrameOrigin(Panel.place(card.fittingSize, icon?.frame))
    alphaValue = 0
    orderFrontRegardless()
    NSAnimationContext.runAnimationGroup { $0.duration = 0.18; animator().alphaValue = 1 }
  }

  /// Under the icon, where that can be seen. Else in the corner where macOS shows its own notices.
  static func place(_ size: NSSize, _ icon: NSRect?) -> NSPoint {
    // The menu bar is at the very top of a screen. One that is away is above it, which can be the lower end of another screen.
    if let icon, let s = NSScreen.screens.first(where: { $0.frame.contains(NSPoint(x: icon.midX, y: icon.midY)) && abs($0.frame.maxY - icon.maxY) < 8 }) {
      let x = min(max(icon.midX - size.width / 2, s.frame.minX + 8), s.frame.maxX - size.width - 8)
      return NSPoint(x: x.rounded(), y: icon.minY - 6 - size.height)
    }
    let v = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? .zero
    return NSPoint(x: v.maxX - size.width - 14, y: v.maxY - size.height - 14)
  }

  /// Another line of words, or one less: its upper edge stays where it is.
  func fit() {
    let size = card.fittingSize
    if frame.size != size { setFrame(NSRect(x: frame.minX, y: frame.maxY - size.height, width: size.width, height: size.height), display: true) }
  }

  func fade() {
    NSAnimationContext.runAnimationGroup({ $0.duration = 0.15; animator().alphaValue = 0 }, completionHandler: { self.orderOut(nil) })
  }
}

/// The logo in the margin, and all words from one edge on. Its width is fixed, its height is what the words need.
final class Card: NSView {
  static let width: CGFloat = 340, margin: CGFloat = 18, logo: CGFloat = 44, gap: CGFloat = 12

  private let title = Card.words(.systemFont(ofSize: 13, weight: .semibold), .labelColor)
  private let bar = Line()
  // Figures of one width, or the line trembles while it counts.
  private let detail = Card.words(.monospacedDigitSystemFont(ofSize: 11, weight: .regular), .secondaryLabelColor)
  private let note = Card.words(.systemFont(ofSize: 12), .secondaryLabelColor)
  private let buttons: [NSButton]

  init(title: String, note: String, progress: Bool = false, buttons: [NSButton] = []) {
    self.buttons = buttons
    super.init(frame: .zero)
    self.title.stringValue = title
    self.note.stringValue = note

    let picture = NSImageView(image: NSWorkspace.shared.icon(forFile: app.path))
    picture.imageScaling = .scaleProportionallyUpOrDown
    picture.setAccessibilityElement(false)

    let lines: [NSView] = progress ? [self.title, bar, detail, self.note] : [self.title, self.note]
    let text = NSStackView(views: lines)
    (text.orientation, text.alignment, text.spacing) = (.vertical, .leading, 3)
    if progress {
      text.setCustomSpacing(8, after: self.title)
      text.setCustomSpacing(6, after: bar)
      text.setCustomSpacing(10, after: detail)
    }

    let row = NSStackView(views: buttons)
    row.spacing = 8

    for v in [picture, text, row] as [NSView] {
      v.translatesAutoresizingMaskIntoConstraints = false
      addSubview(v)
    }
    let last = buttons.isEmpty ? text : row
    NSLayoutConstraint.activate(
      [
        widthAnchor.constraint(equalToConstant: Card.width),
        // The picture has air of its own around the logo: moved into the margin by that much, it is the logo that stands on the edge.
        picture.leadingAnchor.constraint(equalTo: leadingAnchor, constant: Card.margin - 4),
        picture.topAnchor.constraint(equalTo: topAnchor, constant: Card.margin - 5),
        picture.widthAnchor.constraint(equalToConstant: Card.logo),
        picture.heightAnchor.constraint(equalToConstant: Card.logo),
        text.leadingAnchor.constraint(equalTo: picture.trailingAnchor, constant: Card.gap - 4),
        text.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -Card.margin),
        text.topAnchor.constraint(equalTo: topAnchor, constant: Card.margin - 2),
        bottomAnchor.constraint(greaterThanOrEqualTo: picture.bottomAnchor, constant: Card.margin - 5),
        last.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -Card.margin + 1),
      ] + lines.map { $0.widthAnchor.constraint(equalTo: text.widthAnchor) }
        + (buttons.isEmpty ? [] : [
          row.topAnchor.constraint(equalTo: text.bottomAnchor, constant: 14),
          row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -Card.margin),
        ]))
  }
  required init?(coder _: NSCoder) { nil }

  func set(_ c: Hint.Copying) {
    title.stringValue = c.title
    // Never an empty line: Finder says it like this too.
    detail.stringValue = c.detail.isEmpty ? "Estimating time remaining…" : c.detail
    bar.part = c.part
  }

  func done(_ title: String, _ note: String) {
    set(.init(title: title, part: 1, detail: detail.stringValue))
    self.note.stringValue = note
    buttons.forEach { $0.isEnabled = false }
  }

  /// Words that wrap within the card.
  private static func words(_ font: NSFont, _ colour: NSColor) -> NSTextField {
    let t = NSTextField(wrappingLabelWithString: "")
    (t.font, t.textColor, t.isSelectable) = (font, colour, false)
    t.preferredMaxLayoutWidth = width - margin * 2 - logo - gap + 8
    t.setContentCompressionResistancePriority(.required, for: .vertical)
    return t
  }
}

/// How far it is, in the colour this Mac is set to. The system's own bar turns
/// grey in a window that is not the one in front, and this card never is.
private final class Line: NSView {
  /// None: nobody knows yet, and something runs along it instead.
  var part: Double? { didSet { run() } }
  private var runs: Timer?

  override init(frame: NSRect) {
    super.init(frame: frame)
    setAccessibilityElement(true)
    setAccessibilityRole(.progressIndicator)
  }
  required init?(coder _: NSCoder) { nil }

  override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: 6) }
  override func viewDidMoveToWindow() { run() }

  private func run() {
    setAccessibilityValue(part.map { NSNumber(value: $0) })
    needsDisplay = true
    let should = part == nil && window != nil && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    guard should != (runs != nil) else { return }
    runs?.invalidate()
    runs = should ? .scheduledTimer(withTimeInterval: 1 / 30, repeats: true) { [weak self] _ in self?.needsDisplay = true } : nil
  }

  override func draw(_: NSRect) {
    let round = bounds.height / 2
    let all = NSBezierPath(roundedRect: bounds, xRadius: round, yRadius: round)
    NSColor.quaternaryLabelColor.setFill()
    all.fill()
    var f = bounds
    if let part {
      // Never less than a dot: it has begun.
      f.size.width = max(bounds.height, bounds.width * min(1, part))
    } else if runs != nil {
      let t = Date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.5) / 1.5
      (f.size.width, f.origin.x) = (bounds.width * 0.3, bounds.width * (1.3 * t - 0.3))
    } else { return }
    all.addClip()
    NSColor.controlAccentColor.setFill()
    NSBezierPath(roundedRect: f, xRadius: round, yRadius: round).fill()
  }
}

/// A button that takes the first click, though this program is not the one in front.
private final class Push: NSButton {
  private var act: () -> Void = {}
  convenience init(_ title: String, _ act: @escaping () -> Void) {
    self.init(title: title, target: nil, action: nil)
    (self.act, target, action) = (act, self, #selector(pushed))
  }
  @objc private func pushed() { act() }
  override func acceptsFirstMouse(for _: NSEvent?) -> Bool { true }
}

/// How long a copy still takes, from how fast it was so far.
struct Pace {
  private var first: (at: Date, bytes: Int64)?

  /// Nothing before it has an idea.
  mutating func left(_ done: Int64, _ all: Int64) -> String? {
    guard let f = first, done >= f.bytes else {
      first = (Date(), done)
      return nil
    }
    let took = -f.at.timeIntervalSinceNow
    guard took > 2, done > f.bytes, all > done else { return nil }
    return Pace.words(Double(all - done) * took / Double(done - f.bytes))
  }

  static func words(_ seconds: Double) -> String {
    switch seconds {
    case ..<10: return "a few seconds left"
    case ..<55: return "about \(Int((seconds / 10).rounded(.up)) * 10) seconds left"
    case ..<90: return "about a minute left"
    case ..<5400: return "about \(Int((seconds / 60).rounded())) minutes left"
    default: return "about \(Int((seconds / 3600).rounded(.up))) hours left"
    }
  }
}
