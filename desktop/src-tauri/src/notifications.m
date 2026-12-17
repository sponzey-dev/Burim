#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>

typedef void (*BurimNotificationEvent)(int kind, const char *value);
static BurimNotificationEvent sendEvent;
static UNUserNotificationCenter *center;
static NSSet<NSString *> *offeredIDs;
static NSMutableSet<NSString *> *handledIDs;
static NSMutableDictionary<NSString *, NSDictionary *> *pendingEvents;
static __weak NSWindow *mainWindow;
static NSInteger waitingCount;
static NSUInteger revision;
static BOOL askingPermission;

@interface BurimNotificationDelegate : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation BurimNotificationDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter *)source
        didReceiveNotificationResponse:(UNNotificationResponse *)response
        withCompletionHandler:(void (^)(void))complete {
    if ([response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier]) {
        NSString *identifier = response.notification.request.identifier;
        dispatch_async(dispatch_get_main_queue(), ^{
            sendEvent(0, identifier.UTF8String);
        });
    }
    complete();
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)source
        willPresentNotification:(UNNotification *)notification
        withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
    complete(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList);
}
@end

void burim_notifications_init(BurimNotificationEvent event) {
    sendEvent = event;
    if (![NSBundle.mainBundle.bundleURL.pathExtension isEqualToString:@"app"]) return;
    static BurimNotificationDelegate *delegate;
    center = UNUserNotificationCenter.currentNotificationCenter;
    delegate = [BurimNotificationDelegate new];
    center.delegate = delegate;
    offeredIDs = [NSSet set];
    handledIDs = [NSMutableSet set];
    pendingEvents = [NSMutableDictionary dictionary];
}

static BOOL authorized(UNNotificationSettings *settings) {
    return settings.authorizationStatus == UNAuthorizationStatusAuthorized ||
           settings.authorizationStatus == UNAuthorizationStatusProvisional;
}

static BOOL inBackground(NSWindow *window) {
    return NSApp.hidden || !NSApp.active || window.miniaturized;
}

static void reportSettings(UNNotificationSettings *settings) {
    if (settings.authorizationStatus == UNAuthorizationStatusNotDetermined) {
        sendEvent(1, "notifications.permission_prompt");
    } else if (authorized(settings) && settings.alertSetting == UNNotificationSettingEnabled &&
               settings.alertStyle != UNAlertStyleNone) {
        sendEvent(1, "notifications.permission_allowed");
    } else if (authorized(settings) && settings.notificationCenterSetting == UNNotificationSettingEnabled) {
        sendEvent(1, "notifications.permission_center_only");
    } else {
        sendEvent(1, "notifications.permission_denied");
    }
}

static void applySettings(UNNotificationSettings *settings) {
    BOOL hasPermission = authorized(settings);
    NSApp.dockTile.badgeLabel = waitingCount > 0 && hasPermission &&
        settings.badgeSetting == UNNotificationSettingEnabled
        ? [NSString stringWithFormat:@"%ld", (long)waitingCount] : nil;
    if (!hasPermission) return;

    NSDictionary *events = [pendingEvents copy];
    [pendingEvents removeAllObjects];
    for (NSString *identifier in events) {
        NSDictionary *event = events[identifier];
        if ([event[@"kind"] isEqualToString:@"done"] && !inBackground(mainWindow)) continue;
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = event[@"title"];
        content.body = event[@"body"];
        [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:identifier
            content:content trigger:nil] withCompletionHandler:^(NSError *error) {
            if (error) NSLog(@"Burim could not post a notification (code %ld)", (long)error.code);
            dispatch_async(dispatch_get_main_queue(), ^{
                if (![offeredIDs containsObject:identifier]) {
                    [center removeDeliveredNotificationsWithIdentifiers:@[identifier]];
                }
            });
        }];
    }
}

void burim_notifications_permission(BOOL request) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!center) {
            sendEvent(1, "notifications.permission_unavailable");
            return;
        }
        [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
            dispatch_async(dispatch_get_main_queue(), ^{
                reportSettings(settings);
                applySettings(settings);
                if (!request || askingPermission || !NSApp.active ||
                    settings.authorizationStatus != UNAuthorizationStatusNotDetermined) return;
                askingPermission = YES;
                [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionBadge
                    completionHandler:^(BOOL granted, NSError *error) {
                        dispatch_async(dispatch_get_main_queue(), ^{
                            askingPermission = NO;
                            if (!granted && error) sendEvent(1, "notifications.permission_unavailable");
                            else burim_notifications_permission(NO);
                        });
                    }];
            });
        }];
    });
}

void burim_notifications_publish(void *nativeWindow, const char *snapshot) {
    NSWindow *window = (__bridge NSWindow *)nativeWindow;
    NSData *bytes = [NSData dataWithBytes:snapshot length:strlen(snapshot)];
    dispatch_async(dispatch_get_main_queue(), ^{
        NSDictionary *state = [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL];
        if (!state || [state[@"revision"] unsignedIntegerValue] <= revision) return;
        revision = [state[@"revision"] unsignedIntegerValue];
        mainWindow = window;
        waitingCount = [state[@"waiting"] integerValue];
        if (!center) return;
        NSSet *live = [NSSet setWithArray:state[@"live"]];
        [handledIDs intersectSet:live];
        NSMutableSet *next = [NSMutableSet set];
        BOOL background = inBackground(window);
        for (NSDictionary *event in state[@"events"]) {
            NSString *identifier = event[@"id"];
            if (![live containsObject:identifier]) continue;
            [next addObject:identifier];
            if ([handledIDs containsObject:identifier]) continue;
            [handledIDs addObject:identifier];
            if ([event[@"kind"] isEqualToString:@"blocked"] || background) {
                pendingEvents[identifier] = event;
            }
        }
        NSMutableSet *removed = [offeredIDs mutableCopy];
        [removed minusSet:next];
        offeredIDs = next;
        if (removed.count) {
            [pendingEvents removeObjectsForKeys:removed.allObjects];
            [center removePendingNotificationRequestsWithIdentifiers:removed.allObjects];
            [center removeDeliveredNotificationsWithIdentifiers:removed.allObjects];
        }
        if (waitingCount == 0) NSApp.dockTile.badgeLabel = nil;
        [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
            dispatch_async(dispatch_get_main_queue(), ^{
                applySettings(settings);
            });
        }];
    });
}

void burim_notifications_restore(void *nativeWindow) {
    NSWindow *window = (__bridge NSWindow *)nativeWindow;
    dispatch_async(dispatch_get_main_queue(), ^{
        [NSApp unhide:nil];
        [window deminiaturize:nil];
        [window makeKeyAndOrderFront:nil];
        [NSApp activate];
    });
}
