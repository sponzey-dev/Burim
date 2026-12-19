#import <AppKit/AppKit.h>
#include <stdbool.h>

bool burim_editor_undo_boundary(void *nativeView) {
    NSView *view = (__bridge NSView *)nativeView;
    NSUndoManager *undo = view.undoManager ?: view.window.firstResponder.undoManager ?: view.window.undoManager;
    if (!undo || !undo.isUndoRegistrationEnabled || undo.isUndoing || undo.isRedoing) {
        return false;
    }
    NSInteger level = undo.groupingLevel;
    if (!undo.groupsByEvent || level > 1) {
        return false;
    }
    if (level == 1) {
        // Keep AppKit's event group open for the next WebKit undo registration.
        [undo endUndoGrouping];
        [undo beginUndoGrouping];
    }
    return true;
}
