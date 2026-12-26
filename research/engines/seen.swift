// seen <pid>...: how much of the largest window of these processes nothing covers, from 0 to 1.
// A covered browser works less, so a reading only counts with the window in sight.
import AppKit
let pids = Set(CommandLine.arguments.dropFirst().compactMap { Int($0) })
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
func rect(_ w: [String: Any]) -> CGRect { CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)! }
let own = list.enumerated().filter { pids.contains($1["kCGWindowOwnerPID"] as! Int) && ($1["kCGWindowLayer"] as! Int) == 0 }
guard let (i, w) = own.max(by: { rect($0.1).width * rect($0.1).height < rect($1.1).width * rect($1.1).height }) else { print("{\"seen\":0}"); exit(0) }
let r = rect(w), above = list[..<i].filter { ($0["kCGWindowAlpha"] as! Double) > 0.5 && !pids.contains($0["kCGWindowOwnerPID"] as! Int) }.map(rect)
var free = 0, all = 0
for y in stride(from: r.minY + 5, to: r.maxY, by: 20) { for x in stride(from: r.minX + 5, to: r.maxX, by: 20) {
  all += 1; if !above.contains(where: { $0.contains(CGPoint(x: x, y: y)) }) { free += 1 } } }
let screen = NSScreen.screens.first { s in let f = s.frame, top = NSScreen.screens[0].frame.height; return CGRect(x: f.minX, y: top - f.maxY, width: f.width, height: f.height).contains(CGPoint(x: r.midX, y: r.midY)) }
print("{\"seen\":\(Double(free) / Double(max(all, 1))),\"x\":\(r.minX),\"y\":\(r.minY),\"w\":\(r.width),\"h\":\(r.height),\"scale\":\(screen?.backingScaleFactor ?? 0)}")
