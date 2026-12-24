// One window with one WKWebView: the Swift control arm of the language comparison.
import AppKit
import WebKit
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let frame = NSRect(x: 40, y: 60, width: 1280, height: 800)
let win = NSWindow(contentRect: frame, styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
win.title = "Swift"
let cfg = WKWebViewConfiguration()
cfg.websiteDataStore = .nonPersistent()
let view = WKWebView(frame: frame, configuration: cfg)
win.contentView = view
view.load(URLRequest(url: URL(string: CommandLine.arguments[1])!))
win.makeKeyAndOrderFront(nil)
app.run()
