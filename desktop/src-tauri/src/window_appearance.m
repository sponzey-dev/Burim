#import <AppKit/AppKit.h>

void burim_main_window_appearance(void *nativeWindow) {
    NSWindow *window = (__bridge NSWindow *)nativeWindow;
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
}

@interface BurimUsage : NSTitlebarAccessoryViewController <NSPopoverDelegate>
@property(nonatomic,strong) NSButton *button;
@property(nonatomic,strong) NSPopover *popup;
@property(nonatomic,strong) NSTextField *details;
@property(nonatomic,copy) NSString *summary;
@property(nonatomic,weak) NSWindow *host;
@property(nonatomic,strong) id escapeMonitor;
@property(nonatomic) void (*refreshUsage)(void);
@end

@implementation BurimUsage
- (void)resize {
    NSButton *button = self.button;
    CGFloat ideal = ceil([self.summary sizeWithAttributes:@{NSFontAttributeName:button.font}].width) + 42;
    BOOL compact = ideal > self.host.frame.size.width * .36;
    button.title = compact ? @"" : self.summary;
    button.imagePosition = compact ? NSImageOnly : NSImageLeading;
    self.view.frame = NSMakeRect(0, 0, compact ? 38 : ideal, 22);
    button.frame = NSMakeRect(0, 0, self.view.frame.size.width - 8, 22);
}
- (void)toggle:(id)sender {
    if (self.popup.shown) {
        [self.popup performClose:sender];
        return;
    }
    self.refreshUsage();
    [self.popup showRelativeToRect:self.button.bounds ofView:self.button preferredEdge:NSRectEdgeMinY];
    if (!self.popup.shown || self.escapeMonitor) return;
    // The editor or terminal can still be first responder while this
    // read-only popover is visible. Don't send its dismissal to the PTY.
    __weak BurimUsage *weakSelf = self;
    self.escapeMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
        handler:^NSEvent *(NSEvent *event) {
            BurimUsage *bar = weakSelf;
            if (bar.popup.shown && event.keyCode == 53 && !event.isARepeat &&
                (event.window == bar.host || event.window == bar.details.window)) {
                dispatch_async(dispatch_get_main_queue(), ^{ [bar.popup close]; });
                return nil;
            }
            return event;
        }];
}
- (void)popoverDidClose:(NSNotification *)notification {
    if (self.escapeMonitor) [NSEvent removeMonitor:self.escapeMonitor];
    self.escapeMonitor = nil;
}
- (void)dealloc {
    if (_escapeMonitor) [NSEvent removeMonitor:_escapeMonitor];
}
- (void)attach:(NSWindow *)window {
    self.host = window;
    self.layoutAttribute = NSLayoutAttributeRight;
    self.view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 38, 22)];
    NSButton *button = [NSButton buttonWithTitle:@"" target:self action:@selector(toggle:)];
    button.bordered = NO;
    button.font = [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightMedium];
    button.image = [NSImage imageWithSystemSymbolName:@"gauge.with.dots.needle.50percent" accessibilityDescription:nil];
    button.contentTintColor = [NSColor colorWithRed:.56 green:.87 blue:.79 alpha:1];
    button.imageScaling = NSImageScaleProportionallyDown;
    self.button = button;
    [self.view addSubview:button];
    self.popup = [NSPopover new];
    self.popup.animates = NO;
    self.popup.delegate = self;
    self.popup.behavior = NSPopoverBehaviorTransient;
    self.popup.contentViewController = [NSViewController new];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,344,100)];
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.drawsBackground = NO;
    self.details = [NSTextField wrappingLabelWithString:@""];
    self.details.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    NSView *content = [[NSView alloc] initWithFrame:scroll.bounds];
    [content addSubview:self.details];
    scroll.documentView = content;
    self.popup.contentViewController.view = scroll;
    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(windowResized:) name:NSWindowDidResizeNotification object:window];
}
- (void)windowResized:(NSNotification *)notification { [self resize]; }
- (void)update:(NSArray<NSString *> *)values {
    self.summary = values[0];
    self.button.toolTip = values[1];
    [self.button setAccessibilityLabel:values[1]];
    self.details.stringValue = values[1];
    CGFloat height = ceil([self.details sizeThatFits:NSMakeSize(312, CGFLOAT_MAX)].height);
    self.details.frame = NSMakeRect(16,14,312,height);
    self.details.superview.frame = NSMakeRect(0,0,344,height + 28);
    self.popup.contentSize = NSMakeSize(344,MIN(height + 28,300));
    [self resize];
}
@end

void burim_usage(void *nativeWindow, const char *json, void (*refresh)(void)) {
    NSWindow *window = (__bridge NSWindow *)nativeWindow;
    NSArray *values = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:json length:strlen(json)] options:0 error:nil];
    if (values.count != 2) return;
    BurimUsage *bar = nil;
    for (NSTitlebarAccessoryViewController *item in window.titlebarAccessoryViewControllers) {
        if ([item isKindOfClass:BurimUsage.class]) { bar = (BurimUsage *)item; break; }
    }
    if (![values[0] length]) {
        [bar.popup close];
        [bar removeFromParentViewController];
        return;
    }
    if (!bar) {
        bar = [BurimUsage new];
        bar.refreshUsage = refresh;
        [bar attach:window];
        [bar update:values];
        [window addTitlebarAccessoryViewController:bar];
    } else {
        [bar update:values];
    }
}
