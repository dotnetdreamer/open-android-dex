// The icon and the phones in the menu: shapes of one colour, which macOS makes
// light or dark by itself.

import AppKit

enum Drawing {
  /// The app's mark as the menu bar has its icons: the phone, and the computer behind it (icons/draw.py has the same two at 16 pixels).
  /// With `part` of something on its way, a bar under it.
  static func mark(part: Double? = nil) -> NSImage {
    template(NSSize(width: 20, height: 18)) {
      NSColor.black.set()
      // Room for the bar: all of it moves up, and gives a little of its height.
      let up: CGFloat = part == nil ? 0 : 2.4, less: CGFloat = part == nil ? 0 : 1.6
      // The computer: its screen and what it stands on. Its upper left corner stays in sight above the phone, or nobody sees a screen in it.
      stroked(NSRect(x: 4, y: 4.9 + up, width: 15.2, height: 11.2 - less), 2.2, 1.4)
      NSBezierPath(roundedRect: NSRect(x: 9.8, y: 2 + up, width: 7.4, height: 1.4), xRadius: 0.7, yRadius: 0.7).fill()
      // The gap around the phone, and the phone.
      cut(NSRect(x: -0.2, y: -0.2 + up, width: 8.8, height: 12.4 - less), 2.9)
      NSColor.black.set()
      NSBezierPath(roundedRect: NSRect(x: 1.2, y: 1.2 + up, width: 6, height: 9.6 - less), xRadius: 1.6, yRadius: 1.6).fill()
      if let part { bar(NSRect(x: 1.6, y: 0.4, width: 16.8, height: 2), part) }
    }
  }

  /// A phone that is its own battery gauge.
  static func phone(battery: Int?, there: Bool) -> NSImage {
    template(NSSize(width: 16, height: 26)) {
      NSColor.black.withAlphaComponent(there ? 1 : 0.35).set()
      let body = NSRect(x: 2, y: 2, width: 12, height: 22)
      stroked(body, 3, 1.4)
      let inside = body.insetBy(dx: 2.2, dy: 2.2)
      NSColor.black.withAlphaComponent(there ? 0.18 : 0.08).set()
      NSBezierPath(roundedRect: inside, xRadius: 1.2, yRadius: 1.2).fill()
      guard let battery, there else { return }
      NSColor.black.withAlphaComponent(0.85).set()
      NSGraphicsContext.saveGraphicsState()
      NSBezierPath(roundedRect: inside, xRadius: 1.2, yRadius: 1.2).addClip()
      NSRect(x: inside.minX, y: inside.minY, width: inside.width, height: inside.height * CGFloat(battery) / 100).fill()
      NSGraphicsContext.restoreGraphicsState()
    }
  }

  private static func template(_ size: NSSize, _ draw: @escaping () -> Void) -> NSImage {
    let i = NSImage(size: size, flipped: false) { _ in
      draw()
      return true
    }
    i.isTemplate = true
    return i
  }

  private static func stroked(_ r: NSRect, _ radius: CGFloat, _ line: CGFloat) {
    let p = NSBezierPath(roundedRect: r.insetBy(dx: line / 2, dy: line / 2), xRadius: radius, yRadius: radius)
    p.lineWidth = line
    p.stroke()
  }

  private static func cut(_ r: NSRect, _ radius: CGFloat) {
    NSGraphicsContext.current?.compositingOperation = .clear
    NSBezierPath(roundedRect: r, xRadius: radius, yRadius: radius).fill()
    NSGraphicsContext.current?.compositingOperation = .sourceOver
  }

  private static func bar(_ r: NSRect, _ part: Double) {
    NSColor.black.withAlphaComponent(0.3).set()
    NSBezierPath(roundedRect: r, xRadius: 1, yRadius: 1).fill()
    NSColor.black.set()
    let full = NSRect(x: r.minX, y: r.minY, width: max(2, r.width * CGFloat(min(max(part, 0), 1))), height: r.height)
    NSBezierPath(roundedRect: full, xRadius: 1, yRadius: 1).fill()
  }
}
