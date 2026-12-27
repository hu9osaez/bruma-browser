// The operator seeds this value in a disposable login with clipboard sharing off.
import AppKit

let args = CommandLine.arguments
guard ProcessInfo.processInfo.environment["DISPOSABLE_GUI"] == "no-clipboard-sharing",
      (3...4).contains(args.count), args[1] == "isolated",
      let id = UUID(uuidString: args[2]) else { exit(2) }
let board = NSPasteboard.general
let sentinel = "clipboard-fixture-only"
let count = board.changeCount
let text = board.string(forType: .string)
guard count == board.changeCount else { exit(1) }
if args.count == 3 {
    guard text == sentinel else { exit(1) }
    print(count)
} else {
    guard let before = Int(args[3]) else { exit(2) }
    let marker = "after-" + id.uuidString
    if text == marker && count != before { print("written") }
    else if text == sentinel && count == before { print("unchanged") }
    else { print("other") }
}
