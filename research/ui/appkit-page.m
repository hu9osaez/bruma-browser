#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>
int main(void) { @autoreleasepool {
  [NSApplication sharedApplication]; NSApp.activationPolicy = NSApplicationActivationPolicyRegular;
  NSWindow *w = [[NSWindow alloc] initWithContentRect:({ NSRect r = NSMakeRect(0, 0, 1280, 860); for (NSScreen *s in NSScreen.screens) if (s.backingScaleFactor > 1) r.origin = NSMakePoint(s.frame.origin.x + 60, s.frame.origin.y + 60); r; }) styleMask:15 backing:NSBackingStoreBuffered defer:NO];
  NSStackView *tabs = [NSStackView new]; tabs.orientation = NSUserInterfaceLayoutOrientationVertical; tabs.alignment = NSLayoutAttributeLeading;
  for (int i = 0; i < 30; i++) { NSButton *b = [NSButton buttonWithTitle:[NSString stringWithFormat:@"Pestaña %d de un sitio cualquiera", i] target:nil action:nil]; b.bordered = NO; [tabs addArrangedSubview:b]; }
  NSStackView *row = [NSStackView stackViewWithViews:@[tabs, [NSTextField textFieldWithString:@"https://es.wikipedia.org/wiki/Niebla"]]]; row.alignment = NSLayoutAttributeTop;
  WKWebView *page = [WKWebView new]; [page loadHTMLString:@"<body contenteditable>hola<p>texto" baseURL:nil]; row = [NSStackView stackViewWithViews:@[tabs, page]]; [page.widthAnchor constraintEqualToConstant:1040].active = YES; [page.heightAnchor constraintEqualToConstant:800].active = YES;
  w.contentView = row; [w makeKeyAndOrderFront:nil]; for (NSScreen *s in NSScreen.screens) if (s.backingScaleFactor > 1) [w setFrameOrigin:NSMakePoint(s.frame.origin.x + 60, s.frame.origin.y + 40)]; [NSApp run]; } }
