#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>

typedef void (*BurimNotificationEvent)(int kind, const char *value);
static BurimNotificationEvent sendEvent;
static UNUserNotificationCenter *center;
static NSSet<NSString *> *liveIDs;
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
    } else if (authorized(settings) && (settings.alertSetting == UNNotificationSettingEnabled ||
                                        settings.notificationCenterSetting == UNNotificationSettingEnabled)) {
        sendEvent(1, "notifications.permission_allowed");
    } else {
        sendEvent(1, "notifications.permission_denied");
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
        NSSet *next = [NSSet setWithArray:state[@"live"]];
        NSMutableSet *removed = [liveIDs mutableCopy];
        [removed minusSet:next];
        liveIDs = next;
        if (!center) return;
        if (removed.count) {
            [center removePendingNotificationRequestsWithIdentifiers:removed.allObjects];
            [center removeDeliveredNotificationsWithIdentifiers:removed.allObjects];
        }
        NSUInteger currentRevision = revision;
        NSInteger count = [state[@"waiting"] integerValue];
        if (count == 0) NSApp.dockTile.badgeLabel = nil;
        BOOL wasInBackground = inBackground(window);
        [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (currentRevision == revision) {
                    NSApp.dockTile.badgeLabel = count > 0 && authorized(settings) &&
                        settings.badgeSetting == UNNotificationSettingEnabled
                        ? [NSString stringWithFormat:@"%ld", (long)count] : nil;
                }
                if (!wasInBackground || !inBackground(window) || !authorized(settings)) return;
                for (NSDictionary *event in state[@"new_events"]) {
                    NSString *identifier = event[@"id"];
                    if (![liveIDs containsObject:identifier]) continue;
                    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
                    content.title = event[@"title"];
                    content.body = event[@"body"];
                    [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:identifier
                        content:content trigger:nil] withCompletionHandler:^(NSError *error) {
                        if (error) NSLog(@"Burim could not post a notification (code %ld)", (long)error.code);
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if (![liveIDs containsObject:identifier]) {
                                [center removeDeliveredNotificationsWithIdentifiers:@[identifier]];
                            }
                        });
                    }];
                }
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
