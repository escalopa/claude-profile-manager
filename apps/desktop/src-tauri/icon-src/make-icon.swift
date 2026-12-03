// Draws the app icon: three round pixel buddies in profile colors, one per
// "profile", on a dark tile. Original artwork (not Claude's logo or mascot).
// Regenerate with:
//   swift src-tauri/icon-src/make-icon.swift src-tauri/app-icon.png
//   npx tauri icon src-tauri/app-icon.png -o src-tauri/icons
import AppKit

let size = 1024
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "app-icon.png"

func color(_ v: UInt32) -> CGColor {
    CGColor(red: CGFloat((v >> 16) & 0xff) / 255, green: CGFloat((v >> 8) & 0xff) / 255,
            blue: CGFloat(v & 0xff) / 255, alpha: 1)
}

// The buddy, top row first. X = body, W = eye white, P = pupil.
let buddy = [
    "......XX....",
    ".....X......",
    "....XXXX....",
    "..XXXXXXXX..",
    ".XXXXXXXXXX.",
    ".XXXXXXXXXX.",
    "XXWWXXXXWWXX",
    "XXWPXXXXWPXX",
    "XXXXXXXXXXXX",
    "XXXXXPPXXXXX",
    ".XXXXXXXXXX.",
    "..XXXXXXXX..",
    "..XX....XX..",
]

let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
// Flip so y grows downward like the pattern rows.
ctx.translateBy(x: 0, y: CGFloat(size))
ctx.scaleBy(x: 1, y: -1)

// Tile on Apple's icon grid: 824 px with a 100 px margin.
ctx.addPath(CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824),
                   cornerWidth: 185, cornerHeight: 185, transform: nil))
ctx.setFillColor(color(0x1f2430))
ctx.fillPath()

func draw(at x: Double, _ y: Double, cell: Double, body: UInt32) {
    for (r, row) in buddy.enumerated() {
        for (c, ch) in row.enumerated() {
            let fill: UInt32
            switch ch {
            case "X": fill = body
            case "W": fill = 0xf5f1ea
            case "P": fill = 0x1f2430
            default: continue
            }
            ctx.setFillColor(color(fill))
            // +0.5 overlap hides hairline seams between cells.
            ctx.fill(CGRect(x: x + Double(c) * cell, y: y + Double(r) * cell, width: cell + 0.5, height: cell + 0.5))
        }
    }
}

// Two smaller buddies behind, one in front (colors from src/app.css).
draw(at: 150, 196, cell: 22, body: 0x2aa198) // teal
draw(at: 610, 196, cell: 22, body: 0x8e5cc9) // purple
draw(at: 284, 372, cell: 38, body: 0xe07b39) // orange

let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
