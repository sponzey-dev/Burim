#import <AppKit/AppKit.h>

void burim_main_window_appearance(void *nativeWindow) {
    NSWindow *window = (__bridge NSWindow *)nativeWindow;
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
}
