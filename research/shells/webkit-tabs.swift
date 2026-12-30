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
// AT="x,y" puts the window there and leaves the keyboard with whoever has it.
let at = env["AT"]?.split(separator: ",").compactMap { Double($0) }
app.setActivationPolicy(at == nil ? .regular : .accessory)
// With KEY=1 its page thinks that it has the keyboard, and nobody loses it.
final class Window: NSWindow { override var isKeyWindow: Bool { env["KEY"] != nil || super.isKeyWindow } }
let win = Window(contentRect: NSRect(x: 40, y: 60, width: 1280, height: 800),
                   styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
win.title = "Bruma bench"; win.contentView = NSView()

func make() -> WKWebView {
  let c = WKWebViewConfiguration(); c.websiteDataStore = store; lists.forEach(c.userContentController.add)
  switch env["INACTIVE"] { case "suspend": c.preferences.inactiveSchedulingPolicy = .suspend
  case "none": c.preferences.inactiveSchedulingPolicy = .none
  case "throttle": c.preferences.inactiveSchedulingPolicy = .throttle
  default: break }
  if env["SLOW_TIMERS"] != nil {
    let set = NSSelectorFromString("_setHiddenPageDOMTimerThrottlingAutoIncreases:")
    typealias Setter = @convention(c) (AnyObject, Selector, Bool) -> Void
    unsafeBitCast(c.preferences.method(for: set), to: Setter.self)(c.preferences, set, true) }
  let view = WKWebView(frame: win.contentView!.bounds, configuration: c)
  // As a hidden Bruma does: its pages count as seen, also out of the screen.
  if at != nil {
    let seen = NSSelectorFromString("_setWindowOcclusionDetectionEnabled:")
    typealias Setter = @convention(c) (AnyObject, Selector, Bool) -> Void
    unsafeBitCast(view.method(for: seen), to: Setter.self)(view, seen, false) }
  return view
}
func show(_ t: Tab) {
  win.contentView!.subviews.forEach { $0.removeFromSuperview() }
  if let v = t.view { v.frame = win.contentView!.bounds; v.autoresizingMask = [.width, .height]; win.contentView!.addSubview(v); win.makeFirstResponder(v) }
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
  case "quit": exit(0)
  default: print("error unknown") }
}
Thread.detachNewThread { while let l = readLine() { DispatchQueue.main.async { run(l) } }; exit(0) }
if let at { win.setFrameOrigin(NSPoint(x: at[0], y: at[1])); win.orderFrontRegardless() } else { win.makeKeyAndOrderFront(nil); app.activate(ignoringOtherApps: true) }
print("ready"); app.run()
