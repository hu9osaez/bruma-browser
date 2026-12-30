// Minimal WebKit embedder used only for measurements. Reads one command per line on stdin.
//   rules <id> <rules.json>   compile a content rule list and use it in every later tab
//   html <base-url> <file>    show local HTML as if it came from base-url (reuses one tab)
//   open <url> | activate <i> | discard <i> | restore <i> | js <i> <code> | quit
import AppKit
import WebKit
import Network

setbuf(stdout, nil)
final class Tab: NSObject, WKNavigationDelegate {
  var view: WKWebView?; var saved: Any?; var url: URL; var done: (() -> Void)?
  init(_ u: URL) { url = u }
  func webView(_ w: WKWebView, didFinish n: WKNavigation!) { done?(); done = nil }
  func webView(_ w: WKWebView, didFail n: WKNavigation!, withError e: Error) { fail(e) }
  func webView(_ w: WKWebView, didFailProvisionalNavigation n: WKNavigation!, withError e: Error) { fail(e) }
  // One answer for each command. A navigation is cancelled when another one takes its place, and that one answers.
  func fail(_ e: Error) { if done != nil && (e as NSError).code != NSURLErrorCancelled { print("error \(e.localizedDescription)"); done = nil } }
}
let env = ProcessInfo.processInfo.environment
let store = WKWebsiteDataStore.nonPersistent()
if let p = env["PROXY"] { store.proxyConfigurations = [ProxyConfiguration(httpCONNECTProxy: .hostPort(host: "127.0.0.1", port: .init(p)!))] }
let ruleStore = WKContentRuleListStore(url: FileManager.default.temporaryDirectory.appending(path: "bruma-rules-\(getpid())"))!
var lists: [WKContentRuleList] = []
var page: Tab?
var tabs: [Tab] = []
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let win = NSWindow(contentRect: NSRect(x: 40, y: 60, width: 1280, height: 800),
                   styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
win.title = "Bruma bench"; win.contentView = NSView()

final class Bar: NSObject, NSToolbarDelegate {
  static let ids = ["back","fwd","addr","reload"].map { NSToolbarItem.Identifier($0) }
  func toolbarDefaultItemIdentifiers(_ t: NSToolbar) -> [NSToolbarItem.Identifier] { Bar.ids }
  func toolbarAllowedItemIdentifiers(_ t: NSToolbar) -> [NSToolbarItem.Identifier] { Bar.ids }
  func toolbar(_ t: NSToolbar, itemForItemIdentifier i: NSToolbarItem.Identifier, willBeInsertedIntoToolbar f: Bool) -> NSToolbarItem? {
    let it = NSToolbarItem(itemIdentifier: i)
    if i.rawValue == "addr" { let f = NSTextField(string: "https://example.com"); f.widthAnchor.constraint(greaterThanOrEqualToConstant: 500).isActive = true; it.view = f }
    else { it.image = NSImage(systemSymbolName: ["back":"chevron.left","fwd":"chevron.right","reload":"arrow.clockwise"][i.rawValue]!, accessibilityDescription: nil); it.isBordered = true }
    return it }
}
let barDelegate = Bar()
func dress(_ w: NSWindow) { let t = NSToolbar(identifier: "b"); t.delegate = barDelegate; t.displayMode = .iconOnly; w.toolbar = t; w.toolbarStyle = .unified }
let native = env["NATIVE"] != nil
var wins: [NSWindow] = []
func fresh() -> NSWindow {
  let w = NSWindow(contentRect: NSRect(x: 40, y: 60, width: 1280, height: 800), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
  w.isReleasedWhenClosed = false; w.tabbingMode = .preferred; w.contentView = NSView(); dress(w); return w }

func make() -> WKWebView {
  let c = WKWebViewConfiguration(); c.websiteDataStore = store; lists.forEach(c.userContentController.add)
  switch env["INACTIVE"] { case "suspend": c.preferences.inactiveSchedulingPolicy = .suspend
  case "none": c.preferences.inactiveSchedulingPolicy = .none
  case "throttle": c.preferences.inactiveSchedulingPolicy = .throttle
  default: break }
  return WKWebView(frame: win.contentView!.bounds, configuration: c)
}
func show(_ t: Tab) {
  // The page of `html` is not a tab, so it shows in the first window as it does without NATIVE.
  if native, let i = tabs.firstIndex(where: { $0 === t }) {
    if i >= wins.count { if i == 0 { dress(win); win.tabbingMode = .preferred; wins.append(win) } else { let w = fresh(); w.title = "Tab \(i)"; wins.last!.addTabbedWindow(w, ordered: .above); wins.append(w) } }
    if let v = t.view, v.superview == nil { let c = wins[i].contentView!; v.frame = c.bounds; v.autoresizingMask = [.width, .height]; c.addSubview(v) }
    wins[i].makeKeyAndOrderFront(nil); return }
  if win.toolbar == nil { dress(win) }
  win.contentView!.subviews.forEach { $0.removeFromSuperview() }
  if let v = t.view { v.frame = win.contentView!.bounds; v.autoresizingMask = [.width, .height]; win.contentView!.addSubview(v) }
}
func run(_ line: String) {
  let p = line.split(separator: " ", maxSplits: 2).map(String.init)
  let t0 = DispatchTime.now().uptimeNanoseconds
  let ok = { print("ok \(Double(DispatchTime.now().uptimeNanoseconds - t0) / 1e6)") }
  switch p.first {
  case "open":
    let t = Tab(URL(string: p[1])!); t.view = make(); t.view!.navigationDelegate = t; t.done = ok
    tabs.append(t); show(t); t.view!.load(URLRequest(url: t.url))
  case "rules":
    ruleStore.compileContentRuleList(forIdentifier: p[1], encodedContentRuleList: try! String(contentsOfFile: p[2], encoding: .utf8)) { l, e in
      if let l { lists.append(l); ok() } else { print("error \(e!)") } }
  case "html":
    let t = page ?? Tab(URL(string: "about:blank")!); page = t; if t.view == nil { t.view = make(); t.view!.navigationDelegate = t; show(t) }
    if t.done != nil { print("error replaced"); t.done = nil } // One answer for each command.
    t.done = ok; t.view!.loadHTMLString(try! String(contentsOfFile: p[2], encoding: .utf8), baseURL: URL(string: p[1])!)
  case "activate": show(tabs[Int(p[1])!]); ok()
  case "discard":
    let t = tabs[Int(p[1])!]; t.saved = t.view?.interactionState; t.view?.removeFromSuperview(); t.view = nil; ok()
  case "restore":
    let t = tabs[Int(p[1])!]; t.view = make(); t.view!.navigationDelegate = t; t.done = ok; show(t); t.view!.interactionState = t.saved
  case "js":
    tabs[Int(p[1])!].view!.evaluateJavaScript(p[2]) { r, e in print("js \(r ?? e?.localizedDescription ?? "null")") }
  case "tabs": print("ok \(win.tabbedWindows?.count ?? 0) front \(wins.firstIndex { $0.tabGroup?.selectedWindow === $0 } ?? -1)")
  case "quit": exit(0)
  default: print("error unknown") }
}
Thread.detachNewThread { while let l = readLine() { DispatchQueue.main.async { run(l) } }; exit(0) }
win.makeKeyAndOrderFront(nil); app.activate(ignoringOtherApps: true)
print("ready"); app.run()
