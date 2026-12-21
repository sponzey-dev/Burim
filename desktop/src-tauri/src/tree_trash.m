#import <Foundation/Foundation.h>

int burim_tree_trash(const char *path) {
    @autoreleasepool {
        NSString *name = [NSString stringWithUTF8String:path];
        if (!name) return 0;
        NSURL *url = [NSURL fileURLWithPath:name];
        return [[NSFileManager defaultManager] trashItemAtURL:url resultingItemURL:nil error:nil] ? 1 : 0;
    }
}
