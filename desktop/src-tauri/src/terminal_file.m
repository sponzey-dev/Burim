#import <AppKit/AppKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

// Only local file URLs reach Launch Services. Never interpret an OSC 8 label as a URL.
static NSURL *fileURL(const char *path) {
    return [NSURL fileURLWithPath:[NSString stringWithUTF8String:path] isDirectory:NO];
}

enum FileKind { Reveal, Editor, Document, Inspect };

int burim_terminal_file_kind(const char *path) {
    @autoreleasepool {
        NSURL *url = fileURL(path);
        UTType *type = nil;
        NSNumber *alias = nil;
        if (![url getResourceValue:&alias forKey:NSURLIsAliasFileKey error:nil] || alias.boolValue ||
            ![url getResourceValue:&type forKey:NSURLContentTypeKey error:nil]) return Reveal;

        NSString *ext = url.pathExtension.lowercaseString;
        if ([@[@"app", @"pkg", @"mpkg", @"command", @"terminal", @"tool", @"workflow",
               @"scpt", @"scptd", @"shortcut", @"webloc", @"inetloc", @"url", @"mobileconfig"]
              containsObject:ext] ||
            [type conformsToType:UTTypeApplication] || [type conformsToType:UTTypeExecutable] ||
            [type conformsToType:UTTypeBundle] || [type conformsToType:UTTypeURL] ||
            [type conformsToType:UTTypeURLBookmarkData]) return Reveal;

        if ([type conformsToType:UTTypeDiskImage] || [type conformsToType:UTTypeImage] ||
            [type conformsToType:UTTypePDF] || [type conformsToType:UTTypeAudiovisualContent] ||
            [type conformsToType:UTTypeArchive] || [type conformsToType:UTTypeRTF]) return Document;
        if ([type conformsToType:UTTypeText] || [type conformsToType:UTTypeSourceCode]) return Editor;
        return Inspect;
    }
}

int burim_open_terminal_document(const char *path) {
    @autoreleasepool {
        NSURL *url = fileURL(path);
        NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
        // Avoid the system application picker for unassociated files.
        NSURL *app = [workspace URLForApplicationToOpenURL:url];
        return app && ![app isEqual:NSBundle.mainBundle.bundleURL] && [workspace openURL:url];
    }
}

// A user's .html association may be a text editor. Ask Launch Services for
// the HTTPS handler instead. The probe URL is never opened.
int burim_open_html_page(const char *path) {
    @autoreleasepool {
        NSURL *browser = [NSWorkspace.sharedWorkspace
            URLForApplicationToOpenURL:[NSURL URLWithString:@"https://example.org/"]];
        if (!browser.isFileURL || [browser isEqual:NSBundle.mainBundle.bundleURL]) return 0;
        NSTask *task = [[NSTask alloc] init];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
        task.arguments = @[@"-a", browser.path, fileURL(path).path];
        if (![task launchAndReturnError:nil]) return 0;
        [task waitUntilExit];
        return task.terminationStatus == 0;
    }
}
