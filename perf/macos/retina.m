// Makes a process believe that its windows are on a Retina screen: CI Macs have a 1x display, and
// a page there has a quarter of the pixels a MacBook draws. Loaded with DYLD_INSERT_LIBRARIES.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>

static CGFloat two(id self, SEL _cmd) { return 2.0; }

__attribute__((constructor)) static void install(void) {
    // the helper processes of WebKit do not load AppKit windows; only the app's own do
    method_setImplementation(class_getInstanceMethod([NSWindow class], @selector(backingScaleFactor)), (IMP)two);
    method_setImplementation(class_getInstanceMethod([NSScreen class], @selector(backingScaleFactor)), (IMP)two);
}
