// The floor: a window of the app's size with a WKWebView that shows an empty dark page.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

int main(int argc, char **argv) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSRect r = NSMakeRect(0, 0, argc > 1 ? atoi(argv[1]) : 1440, argc > 2 ? atoi(argv[2]) : 900);
        NSWindow *w = [[NSWindow alloc] initWithContentRect:r styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        WKWebView *v = [[WKWebView alloc] initWithFrame:r];
        [w setContentView:v];
        [v loadHTMLString:@"<body style='background:#0e1013'>" baseURL:nil];
        [w makeKeyAndOrderFront:nil];
        [app activateIgnoringOtherApps:YES];
        [app run];
    }
    return 0;
}
