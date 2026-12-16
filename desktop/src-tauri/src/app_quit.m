#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <stdbool.h>

static bool (*requestQuit)(void);

static NSApplicationTerminateReply shouldTerminate(__unused id delegate, __unused SEL selector,
                                                    __unused NSApplication *app) {
    return requestQuit() ? NSTerminateCancel : NSTerminateNow;
}

void burim_install_app_quit_handler(bool (*callback)(void)) {
    requestQuit = callback;
    // Tao supplies the remaining delegate methods, including applicationWillTerminate:.
    class_addMethod(object_getClass(NSApp.delegate), @selector(applicationShouldTerminate:),
                    (IMP)shouldTerminate, "Q@:@");
}
