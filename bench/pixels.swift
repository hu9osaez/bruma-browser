// pixels windows <pid>: number, width and height of each window of a process, from front to back
// pixels pair <before.png> <after.png> <out.png>: both side by side, and how many pixels are not the same, in percent
import AppKit

let words = CommandLine.arguments
func picture(_ path: String) -> NSBitmapImageRep? {
  guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)), let read = NSBitmapImageRep(data: data) else { return nil }
  let made = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: read.pixelsWide, pixelsHigh: read.pixelsHigh, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: read.pixelsWide * 4, bitsPerPixel: 32)!
  NSGraphicsContext.saveGraphicsState()
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: made)
  read.draw(in: NSRect(x: 0, y: 0, width: read.pixelsWide, height: read.pixelsHigh))
  NSGraphicsContext.restoreGraphicsState()
  return made
}
switch words[1] {
case "windows":
  let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
  for one in all where one[kCGWindowOwnerPID as String] as? Int == Int(words[2]) {
    guard let at = one[kCGWindowBounds as String] as? [String: Double], let id = one[kCGWindowNumber as String] as? Int else { continue }
    print(id, Int(at["Width"] ?? 0), Int(at["Height"] ?? 0))
  }
case "pair":
  guard let old = picture(words[2]), let new = picture(words[3]) else { print("sin par"); exit(1) }
  let wide = max(old.pixelsWide, new.pixelsWide), high = max(old.pixelsHigh, new.pixelsHigh), gap = 24
  // The smoothing of a letter moves a little between two ways to draw it. A border or a color that is not the same is more than this.
  let same = 48
  var different = 0
  for y in 0..<min(old.pixelsHigh, new.pixelsHigh) {
    let a = old.bitmapData! + y * old.bytesPerRow, b = new.bitmapData! + y * new.bytesPerRow
    for x in 0..<min(old.pixelsWide, new.pixelsWide) where (0..<4).contains(where: { abs(Int(a[x * 4 + $0]) - Int(b[x * 4 + $0])) > same }) { different += 1 }
  }
  different += wide * high - min(old.pixelsWide, new.pixelsWide) * min(old.pixelsHigh, new.pixelsHigh)
  let half = NSSize(width: Double(wide) / 2, height: Double(high) / 2)
  let both = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: wide + gap, pixelsHigh: Int(half.height), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: both)
  NSColor.systemPink.setFill(); NSRect(x: 0, y: 0, width: wide + gap, height: high).fill()
  for (one, x) in [(old, 0.0), (new, half.width + Double(gap))] {
    let size = NSSize(width: Double(one.pixelsWide) / 2, height: Double(one.pixelsHigh) / 2)
    one.draw(in: NSRect(x: x, y: half.height - size.height, width: size.width, height: size.height))
  }
  try! both.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: words[4]))
  print(String(format: "%.2f", Double(different) * 100 / Double(wide * high)), "\(old.pixelsWide)x\(old.pixelsHigh)", "\(new.pixelsWide)x\(new.pixelsHigh)")
default: exit(2)
}
