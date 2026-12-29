// swift render.swift [drawing.svg out.png size]…: each drawing as a square picture in sRGB.
import AppKit

let given = Array(CommandLine.arguments.dropFirst())
for start in stride(from: 0, to: given.count, by: 3) {
    let size = Int(given[start + 2])!
    let bits = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8, samplesPerPixel: 4,
                                hasAlpha: true, isPlanar: false, colorSpaceName: .calibratedRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        .retagging(with: .sRGB)!
    let context = NSGraphicsContext(bitmapImageRep: bits)!
    context.imageInterpolation = .high
    NSGraphicsContext.current = context
    NSImage(contentsOfFile: given[start])!.draw(in: NSRect(x: 0, y: 0, width: size, height: size))
    try! bits.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: given[start + 1]))
}
