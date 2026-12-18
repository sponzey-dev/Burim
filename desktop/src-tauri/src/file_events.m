#include <CoreServices/CoreServices.h>
#include <dispatch/dispatch.h>

// The stream retains the Rust context until its last reference is released.
extern void burim_workspace_file_events(const void *, size_t, const char *const *, const uint32_t *);

static void fileChanges(__unused ConstFSEventStreamRef stream, void *info, size_t count,
                        void *paths, const FSEventStreamEventFlags *flags,
                        __unused const FSEventStreamEventId *ids) {
    burim_workspace_file_events(info, count, paths, flags);
}

FSEventStreamRef burim_start_file_events(const char *path, void *info,
                                        CFAllocatorRetainCallBack retain,
                                        CFAllocatorReleaseCallBack release) {
    CFStringRef root = CFStringCreateWithCString(kCFAllocatorDefault, path, kCFStringEncodingUTF8);
    if (!root) return NULL;
    const void *values[] = {root};
    CFArrayRef paths = CFArrayCreate(kCFAllocatorDefault, values, 1, &kCFTypeArrayCallBacks);
    CFRelease(root);
    if (!paths) return NULL;
    FSEventStreamContext context = {0, info, retain, release, NULL};
    FSEventStreamRef stream = FSEventStreamCreate(kCFAllocatorDefault, fileChanges, &context, paths,
        kFSEventStreamEventIdSinceNow, 0.15,
        kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagWatchRoot);
    CFRelease(paths);
    if (!stream) return NULL;
    FSEventStreamSetDispatchQueue(stream, dispatch_get_global_queue(QOS_CLASS_UTILITY, 0));
    if (FSEventStreamStart(stream)) return stream;
    FSEventStreamInvalidate(stream);
    FSEventStreamRelease(stream);
    return NULL;
}

void burim_stop_file_events(FSEventStreamRef stream) {
    FSEventStreamStop(stream);
    FSEventStreamInvalidate(stream);
    FSEventStreamRelease(stream);
}
