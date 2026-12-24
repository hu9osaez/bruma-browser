// probe <extension-dir> <page-url> [seconds before opening the page]: load a Chrome extension with WKWebExtension, grant everything it asks for,
// and report what WebKit says about it, whether its popup renders, and what it does to a page.
import AppKit
import WebKit
setbuf(stdout, nil)
@MainActor final class BTab: NSObject, WKWebExtensionTab {
  let w: WKWebView; weak var win: BWin?
  init(_ w: WKWebView) { self.w = w }
  func webView(for c: WKWebExtensionContext) -> WKWebView? { w }
  func window(for c: WKWebExtensionContext) -> (any WKWebExtensionWindow)? { win }
  func url(for c: WKWebExtensionContext) -> URL? { w.url }
}
@MainActor final class BWin: NSObject, WKWebExtensionWindow {
  var all: [BTab] = []
  func tabs(for c: WKWebExtensionContext) -> [any WKWebExtensionTab] { all }
  func activeTab(for c: WKWebExtensionContext) -> (any WKWebExtensionTab)? { all.first }
}
@MainActor final class Host: NSObject, WKWebExtensionControllerDelegate {
  let win = BWin()
  func webExtensionController(_ c: WKWebExtensionController, openWindowsFor x: WKWebExtensionContext) -> [any WKWebExtensionWindow] { [win] }
  func webExtensionController(_ c: WKWebExtensionController, focusedWindowFor x: WKWebExtensionContext) -> (any WKWebExtensionWindow)? { win }
}
@MainActor func js(_ w: WKWebView, _ s: String) async -> String {
  do { return "\(try await w.callAsyncJavaScript(s, contentWorld: .page) ?? "null")" } catch { return "ERR \((error as NSError).userInfo["WKJavaScriptExceptionMessage"] ?? error.localizedDescription)" }
}
@MainActor func main() async {
  let dir = URL(fileURLWithPath: CommandLine.arguments[1]), page = URL(string: CommandLine.arguments[2])!, wait = Double(CommandLine.arguments.dropFirst(3).first ?? "4")!
  let frame = NSRect(x: 900, y: 40, width: 900, height: 600)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  func put(_ w: WKWebView) { window.contentView = w; window.orderFront(nil) }
  var out: [String: Any] = ["dir": dir.lastPathComponent]
  do {
    let ext = try await WKWebExtension(resourceBaseURL: dir)
    out["name"] = ext.displayName ?? "?"; out["mv"] = ext.manifestVersion
    out["manifest_errors"] = ext.errors.map { $0.localizedDescription }
    let ctx = WKWebExtensionContext(for: ext); ctx.isInspectable = true; ctx.hasAccessToPrivateData = true  // non-persistent views count as private
    for p in ext.requestedPermissions.union(ext.optionalPermissions) { ctx.setPermissionStatus(.grantedExplicitly, for: p) }
    for p in ext.allRequestedMatchPatterns.union(ext.optionalPermissionMatchPatterns) { ctx.setPermissionStatus(.grantedExplicitly, for: p) }
    let conf = WKWebExtensionController.Configuration.nonPersistent()
    let ua = ProcessInfo.processInfo.environment["UA"]  // appended to WebKit's user agent, e.g. "Version/26.6 Safari/605.1.15"
    if let ua { let v = WKWebViewConfiguration(); v.applicationNameForUserAgent = ua; conf.webViewConfiguration = v }
    let ctl = WKWebExtensionController(configuration: conf), host = Host(); ctl.delegate = host
    try ctl.load(ctx)
    if ext.hasBackgroundContent {
      out["background"] = await withCheckedContinuation { (k: CheckedContinuation<String, Never>) in
        var open = true; let end = { (s: String) in if open { open = false; k.resume(returning: s) } }
        ctx.loadBackgroundContent { e in DispatchQueue.main.async { end(e.map { "FAILED: \($0.localizedDescription)" } ?? "ok") } }
        DispatchQueue.main.asyncAfter(deadline: .now() + 15) { end("no answer in 15 s") }
      }
    } else { out["background"] = "none" }
    let c = WKWebViewConfiguration(); c.websiteDataStore = .nonPersistent(); c.webExtensionController = ctl; if let ua { c.applicationNameForUserAgent = ua }
    let w = WKWebView(frame: frame, configuration: c), tab = BTab(w); tab.win = host.win; host.win.all = [tab]
    ctl.didOpenWindow(host.win); ctl.didOpenTab(tab); ctl.didFocusWindow(host.win); put(w)
    try await Task.sleep(for: .seconds(wait))
    out["access"] = "\(ctx.hasAccess(to: page)) injected=\(ctx.hasInjectedContent(for: page))"
    w.load(URLRequest(url: page)); try await Task.sleep(for: .seconds(5))
    out["page"] = await js(w, "return JSON.stringify(window.probe?await window.probe():document.title)")
    let man = try JSONSerialization.jsonObject(with: Data(contentsOf: dir.appending(path: "manifest.json"))) as! [String: Any]
    let act = (man["action"] ?? man["browser_action"]) as? [String: Any]
    if let popup = act?["default_popup"] as? String, let pc = ctx.webViewConfiguration {
      pc.userContentController.addUserScript(WKUserScript(source: "window.__e=[];addEventListener('error',e=>__e.push(String(e.message||e.target?.src)),true);addEventListener('unhandledrejection',e=>__e.push('rejected: '+String(e.reason?.message||e.reason)))", injectionTime: .atDocumentStart, forMainFrameOnly: true))
      let pw = WKWebView(frame: frame, configuration: pc); put(pw)
      pw.load(URLRequest(url: URL(string: popup, relativeTo: ctx.baseURL)!)); try await Task.sleep(for: .seconds(9))
      out["popup"] = await js(pw, "return document.body.innerText.replace(/\\s+/g,' ').trim().slice(0,140)")
      out["popup_errors"] = await js(pw, "return JSON.stringify(window.__e.slice(0,4))")
      out["sw_error"] = await js(pw, "return String((await chrome.storage.local.get('brumaError')).brumaError||'none').slice(0,300)")
      out["api"] = await js(pw, """
        const o={};const seen=k=>{try{return chrome[k]}catch{return undefined}};
        for(const k of new Set([...Object.keys(chrome),...Object.getOwnPropertyNames(Object.getPrototypeOf(chrome))])){const v=seen(k);if(v&&typeof v==='object'){const n=new Set();for(let p=v;p&&p!==Object.prototype;p=Object.getPrototypeOf(p))Object.getOwnPropertyNames(p).forEach(x=>x!=='constructor'&&n.add(x));o[k]=[...n]}}
        return JSON.stringify(o)
        """)
    }
    out["context_errors"] = ctx.errors.map { $0.localizedDescription }
  } catch { out["load"] = "FAILED: \(error.localizedDescription)" }
  print(String(data: try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys]), encoding: .utf8)!)
  exit(0)
}
let app = NSApplication.shared; app.setActivationPolicy(.accessory)
Task { @MainActor in await main() }
app.run()
