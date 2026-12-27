// The operator seeds this value in a disposable login with clipboard sharing off.
import AppKit

let args = CommandLine.arguments
guard ProcessInfo.processInfo.environment["DISPOSABLE_GUI"] == "no-clipboard-sharing",
      (3...4).contains(args.count), ["isolated", "isolated-html"].contains(args[1]),
      let id = UUID(uuidString: args[2]) else { exit(2) }
let board = NSPasteboard.general
let sentinel = "clipboard-fixture-only"
let count = board.changeCount
let text = board.string(forType: .string)
let checkHTML = args[1] == "isolated-html" && args.count == 4
let html = checkHTML ? board.string(forType: .html) : nil
guard count == board.changeCount else { exit(1) }
if args.count == 3 {
    guard text == sentinel else { exit(1) }
    print(count)
} else {
    guard let before = Int(args[3]) else { exit(2) }
    let marker = "after-" + id.uuidString
    let spacer = "<div style=\"height: 20px;\"></div>"
    let fragment = "<design-fragment>" + spacer + "<div style=\"padding: 14px;\"><b>" + marker + "</b></div></design-fragment>"
    let matches = checkHTML ? html?.contains(fragment) == true : text == marker
    if matches && count != before { print("written") }
    else if text == sentinel && count == before { print("unchanged") }
    else { print("other") }
}
