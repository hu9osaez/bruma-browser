// host EXT_DIR http://127.0.0.1:PORT/ — standalone control for the synthetic fixture.
import AppKit
import WebKit

@MainActor final class Tab: NSObject, WKWebExtensionTab {
  let view: WKWebView
  weak var owner: Host?
  init(_ view: WKWebView) { self.view = view }
  func webView(for c: WKWebExtensionContext) -> WKWebView? { view }
  func window(for c: WKWebExtensionContext) -> (any WKWebExtensionWindow)? { owner }
  func url(for c: WKWebExtensionContext) -> URL? { view.url }
}

@MainActor final class Host: NSObject, WKWebExtensionWindow, WKWebExtensionControllerDelegate {
  let tab: Tab
  init(_ view: WKWebView) {
    tab = Tab(view)
    super.init()
    tab.owner = self
  }
  func tabs(for c: WKWebExtensionContext) -> [any WKWebExtensionTab] { [tab] }
  func activeTab(for c: WKWebExtensionContext) -> (any WKWebExtensionTab)? { tab }
  func webExtensionController(_ c: WKWebExtensionController, openWindowsFor x: WKWebExtensionContext) -> [any WKWebExtensionWindow] { [self] }
  func webExtensionController(_ c: WKWebExtensionController, focusedWindowFor x: WKWebExtensionContext) -> (any WKWebExtensionWindow)? { self }
}

struct ProbeError: LocalizedError {
  let message: String
  var errorDescription: String? { message }
}

@MainActor func collect(_ view: WKWebView, in window: NSWindow, from url: URL) async throws -> Any {
  window.contentView = view
  window.makeKeyAndOrderFront(nil)
  view.load(URLRequest(url: url))
  // Evaluating JavaScript can affect user activation. Wait for the fixture's native title signal.
  let deadline = ContinuousClock.now + .seconds(15)
  while view.title != "finished" {
    guard ContinuousClock.now < deadline else { throw ProbeError(message: "Timed out at \(url)") }
    try await Task.sleep(for: .milliseconds(50))
  }
  guard let json = try await view.evaluateJavaScript("document.documentElement.dataset.result") as? String else {
    throw ProbeError(message: "Missing result at \(url)")
  }
  return try JSONSerialization.jsonObject(with: Data(json.utf8))
}

@MainActor func run() async {
  var output: [String: Any] = [:]
  do {
    let args = CommandLine.arguments
    let withhold = args.count == 4 && args[3] == "--withhold-write"
    guard args.count == 3 || withhold, let page = URL(string: args[2]), page.scheme == "http",
          page.host == "127.0.0.1", page.port != nil else {
      throw ProbeError(message: "Usage: host EXT_DIR http://127.0.0.1:PORT/ [--withhold-write]")
    }
    let ext = try await WKWebExtension(resourceBaseURL: URL(fileURLWithPath: args[1], isDirectory: true))
    output["manifest_errors"] = ext.errors.map { $0.localizedDescription }
    output["requested"] = ext.requestedPermissions.map(\.rawValue).sorted()
    output["optional"] = ext.optionalPermissions.map(\.rawValue).sorted()
    let context = WKWebExtensionContext(for: ext)
    context.hasAccessToPrivateData = true  // WebKit treats nonpersistent tabs as private.
    for permission in ext.requestedPermissions {
      guard permission.rawValue == "clipboardWrite" else { throw ProbeError(message: "Unexpected permission") }
      context.setPermissionStatus(withhold ? .deniedExplicitly : .grantedExplicitly, for: permission)
    }
    for pattern in ext.allRequestedMatchPatterns where pattern.host == page.host && pattern.scheme == page.scheme {
      context.setPermissionStatus(.grantedExplicitly, for: pattern)
    }

    let config = WKWebExtensionController.Configuration.nonPersistent()
    config.defaultWebsiteDataStore = .nonPersistent()
    let web = WKWebViewConfiguration()
    web.websiteDataStore = config.defaultWebsiteDataStore
    // Keep the extension's preferences separate from those of the ordinary tab.
    let own = WKWebViewConfiguration()
    own.websiteDataStore = web.websiteDataStore
    config.webViewConfiguration = own
    let controller = WKWebExtensionController(configuration: config)
    web.webExtensionController = controller
    let frame = NSRect(x: 100, y: 100, width: 800, height: 600)
    let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
    let host = Host(WKWebView(frame: frame, configuration: web))
    controller.delegate = host
    try controller.load(context)
    defer {
      output["context_errors"] = context.errors.map { $0.localizedDescription }
      withExtendedLifetime(host) {}
    }
    controller.didOpenWindow(host)
    controller.didOpenTab(host.tab)
    controller.didFocusWindow(host)
    try await context.loadBackgroundContent()
    output["granted"] = [
      "clipboardWrite": context.hasPermission(.init(rawValue: "clipboardWrite")),
      "clipboardRead": context.hasPermission(.init(rawValue: "clipboardRead")),
    ]
    output["page"] = try await collect(host.tab.view, in: window, from: page)
    guard let popup = context.webViewConfiguration else { throw ProbeError(message: "No extension configuration") }
    output["popup"] = try await collect(WKWebView(frame: frame, configuration: popup), in: window,
                                        from: context.baseURL.appending(path: "popup.html"))
  } catch {
    output["error"] = error.localizedDescription
  }
  let data = try! JSONSerialization.data(withJSONObject: output, options: [.sortedKeys])
  print(String(decoding: data, as: UTF8.self))
  exit(output["error"] == nil ? 0 : 1)
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
Task { @MainActor in await run() }
app.run()
