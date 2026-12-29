#!/usr/bin/env swift
// Render the native macOS SF Symbols used by the Decodex workspace toolbar.
import AppKit

let output = URL(fileURLWithPath: CommandLine.arguments.dropFirst().first ?? "assets/workspace-symbols", isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
let light = CommandLine.arguments.contains("--light")
let symbols = [
    "keyboard": "keyboard",
    "ask-side-chat": "questionmark.bubble",
    "bookmark": "bookmark",
    "bookmark-selected": "bookmark.fill",
    "navigation-pin": "pin",
    "navigation-assistant": "sparkles",
    "navigation-folder": "folder",
    "navigation-chats": "bubble.left.and.bubble.right",
    "navigation-projects": "folder.fill",
    "navigation-sort": "arrow.up.arrow.down",
    "chevron-left": "chevron.left",
    "activity-work": "waveform.path",
    "activity-performance": "chart.xyaxis.line",
    "activity-goal": "scope",
    "activity-search": "magnifyingglass",
    "new-chat": "square.and.pencil",
    "activity-edit": "pencil",
    "activity-command": "terminal",
    "activity-handoff": "arrow.turn.up.right",
    "team-members": "person.2.fill",
    "team-parent": "arrow.turn.up.left",
    "document": "doc.text",
    "copy": "rectangle.portrait.on.rectangle.portrait",
    "link": "link",
    "power-on": "power",
    "power-off": "power",
    "lock": "lock.fill",
    "shield": "shield",
    "shield-check": "checkmark.shield",
    "shield-slash": "shield.slash",
    "shield-lock": "lock.shield",
    "eye": "eye",
    "eye-slash": "eye.slash",
    "account-switch": "arrow.left.arrow.right",
    "fork": "arrow.triangle.branch",
    "account-sign-in": "person.crop.circle.badge.plus",
    "reset-cards": "arrow.clockwise",
    "account-warning": "exclamationmark.circle",
    "account-warning-amber": "exclamationmark.circle",
    "account-reorder": "line.3.horizontal",
    "arrange": "square.grid.2x2",
    "fit": "viewfinder",
    "all-work": "square.stack.3d.up",
    "account-logout": "rectangle.portrait.and.arrow.right",
    "confirm": "checkmark",
    "sidebar": "sidebar.left",
    "graph": "rectangle.topthird.inset.filled",
    "timeline": "clock",
    "agents": "sidebar.right",
    "expand": "arrow.up.left.and.arrow.down.right",
    "restore": "arrow.down.right.and.arrow.up.left",
    "archive": "archivebox",
    "unarchive": "tray.and.arrow.up",
    "trash": "trash",
    "settings": "gearshape",
    "close": "xmark",
    "plus": "plus",
    "minus": "minus",
    "back": "arrow.left",
    "forward": "arrow.right",
    "send": "paperplane",
    "stop-response": "stop.fill",
    "fast": "bolt.fill",
    "ultrafast": "bolt.fill",
    "microphone": "mic",
    "waveform": "waveform.mid",
    "bell": "bell",
    "bell-quiet": "bell.slash",
    "bell-quiet-on": "bell.slash.fill",
    "arrow-down": "arrow.down",
    "bell-attention": "bell",
    "bell-info": "bell",
    "bell-error": "bell",
    "chevron-down": "chevron.down",
]
for (name, symbolName) in symbols {
    let isSpeed = symbolName == "bolt.fill"
    let weight: NSFont.Weight = isSpeed ? .semibold
        : name == "waveform" || name == "send" ? .medium : .regular
    guard let symbol = NSImage(systemSymbolName: symbolName, accessibilityDescription: nil)?
        .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 14, weight: weight)) else {
        fatalError("System symbol unavailable: \(symbolName)")
    }
    let pixels = 48
    guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
        let context = NSGraphicsContext(bitmapImageRep: bitmap) else {fatalError("Cannot allocate symbol bitmap")}
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = context
    context.cgContext.scaleBy(x: 3, y: 3)
    if name == "ultrafast" {
        let front = NSRect(x: 1, y: 1, width: 10.5, height: 14)
        symbol.draw(in: front.offsetBy(dx: 4, dy: 0), from: .zero, operation: .sourceOver, fraction: 0.8)
        // Cut a transparent seam so the overlapping bolts stay distinct on glass.
        for i in 0..<8 {
            let angle = CGFloat(i) * .pi / 4
            symbol.draw(in: front.offsetBy(dx: 0.8 * cos(angle), dy: 0.8 * sin(angle)),
                from: .zero, operation: .destinationOut, fraction: 1)
        }
        symbol.draw(in: front)
    } else if isSpeed {
        symbol.draw(in: NSRect(x: 2, y: 1, width: 12, height: 14))
    } else {
        let scale = min(14 / symbol.size.width, 14 / symbol.size.height)
        let size = NSSize(width: symbol.size.width * scale, height: symbol.size.height * scale)
        symbol.draw(in: NSRect(x: (16-size.width)/2, y: (16-size.height)/2, width: size.width, height: size.height),
            from: .zero, operation: .sourceOver, fraction: 1)
    }
    // Keep the light and dark status tints for the bundled macOS symbols.
    let lightColor: NSColor = name == "account-warning" || name == "bell-error"
            ? NSColor(srgbRed: 200.0/255, green: 50.0/255, blue: 50.0/255, alpha: 1)
        : name == "bell-attention" || name == "account-warning-amber"
            ? NSColor(srgbRed: 149.0/255, green: 96.0/255, blue: 24.0/255, alpha: 1)
        : name == "bell-info" || name == "power-on"
            ? NSColor(srgbRed: 59.0/255, green: 96.0/255, blue: 187.0/255, alpha: 1)
        : NSColor(srgbRed: 63.0/255, green: 61.0/255, blue: 71.0/255, alpha: 1)
    (light ? lightColor : name == "account-warning" || name == "bell-error" ? NSColor(srgbRed: 239.0/255, green: 68.0/255, blue: 68.0/255, alpha: 1)
        : name == "bell-attention" || name == "account-warning-amber" ? NSColor(srgbRed: 224.0/255, green: 181.0/255, blue: 111.0/255, alpha: 1)
        : name == "bell-info" || name == "power-on" ? NSColor(srgbRed: 139.0/255, green: 170.0/255, blue: 247.0/255, alpha: 1)
        : NSColor(srgbRed: 0.88, green: 0.86, blue: 0.90, alpha: 1)).setFill()
    NSRect(x: 0, y: 0, width: 16, height: 16).fill(using: .sourceAtop)
    NSGraphicsContext.restoreGraphicsState()
    // Center the visible ink, including symbols whose AppKit layout box has bearings.
    guard let bytes = bitmap.bitmapData else { fatalError("Missing bitmap storage") }
    let stride = bitmap.bytesPerRow
    let source = Array(UnsafeBufferPointer(start: bytes, count: stride * pixels))
    var left = pixels, right = -1, top = pixels, bottom = -1
    for y in 0..<pixels {
        for x in 0..<pixels where source[y * stride + x * 4 + 3] > 8 {
            left = min(left, x); right = max(right, x)
            top = min(top, y); bottom = max(bottom, y)
        }
    }
    guard right >= left else { fatalError("Empty symbol: \(symbolName)") }
    // Both speed glyphs start four points into the same slot, next to the reasoning label.
    let dx = isSpeed ? pixels / 4 - left : Int((Double(pixels - 1 - left - right) / 2).rounded())
    let dy = Int((Double(pixels - 1 - top - bottom) / 2).rounded())
    for index in 0..<(stride * pixels) { bytes[index] = 0 }
    for y in 0..<pixels {
        for x in 0..<pixels where (0..<pixels).contains(x + dx) && (0..<pixels).contains(y + dy) {
            for channel in 0..<4 {
                bytes[(y + dy) * stride + (x + dx) * 4 + channel] = source[y * stride + x * 4 + channel]
            }
        }
    }
    guard let data = bitmap.representation(using: .png, properties: [:]) else {fatalError("Cannot encode symbol")}
    try data.write(to: output.appendingPathComponent("\(name).png"))
}
