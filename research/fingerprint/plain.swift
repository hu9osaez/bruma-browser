// A window with a WKWebView and nothing else, to see what Bruma changes. plain <address>
import AppKit
import WebKit
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 800), styleMask: [.titled], backing: .buffered, defer: false)
let configuration = WKWebViewConfiguration()
configuration.websiteDataStore = .nonPersistent()
let page = WKWebView(frame: window.contentView!.bounds, configuration: configuration)
window.contentView!.addSubview(page)
window.orderFront(nil)
page.load(URLRequest(url: URL(string: CommandLine.arguments[1])!))
app.run()
