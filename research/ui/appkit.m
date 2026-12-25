#import <Cocoa/Cocoa.h>
int main(void) { @autoreleasepool {
  [NSApplication sharedApplication]; NSApp.activationPolicy = NSApplicationActivationPolicyRegular;
  NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(200, 100, 1280, 860) styleMask:15 backing:NSBackingStoreBuffered defer:NO];
  NSStackView *tabs = [NSStackView new]; tabs.orientation = NSUserInterfaceLayoutOrientationVertical; tabs.alignment = NSLayoutAttributeLeading;
  for (int i = 0; i < 30; i++) { NSButton *b = [NSButton buttonWithTitle:[NSString stringWithFormat:@"Pestaña %d de un sitio cualquiera", i] target:nil action:nil]; b.bordered = NO; [tabs addArrangedSubview:b]; }
  NSStackView *row = [NSStackView stackViewWithViews:@[tabs, [NSTextField textFieldWithString:@"https://es.wikipedia.org/wiki/Niebla"]]]; row.alignment = NSLayoutAttributeTop;
  w.contentView = row; [w makeKeyAndOrderFront:nil]; [NSApp run]; } }
