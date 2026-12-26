// SPDX-License-Identifier: GPL-3.0-only

#import <Sparkle/Sparkle.h>
#ifdef ELARIS_SPARKLE_TEST_FEED
#import <AppKit/AppKit.h>
#endif

typedef bool (*Event)(int kind, const char *version, uint64_t amount);

enum {
    Checking, Found, DownloadStarted, ExpectedSize, Data, Extracting, Preparing,
    Ready, Installing, UpToDate, Failed, ResumedReady, Finished
};

@interface ElarisUpdateDriver : NSObject <SPUUserDriver, SPUUpdaterDelegate>
@property(nonatomic) Event event;
@property(nonatomic, strong) SPUUpdater *updater;
@property(nonatomic, copy) void (^offer)(SPUUserUpdateChoice);
@property(nonatomic, copy) void (^ready)(SPUUserUpdateChoice);
@property(nonatomic, copy) void (^retry)(void);
@property(nonatomic) BOOL automaticDownloads;
@property(nonatomic, copy) NSString *feedURL;
@end

@implementation ElarisUpdateDriver
- (void)showUpdatePermissionRequest:(SPUUpdatePermissionRequest *)request
                              reply:(void (^)(SUUpdatePermissionResponse *))reply {
    reply([[SUUpdatePermissionResponse alloc] initWithAutomaticUpdateChecks:NO sendSystemProfile:NO]);
}
- (void)showUserInitiatedUpdateCheckWithCancellation:(void (^)(void))cancel {
    self.event(Checking, NULL, 0);
}
- (void)showUpdateFoundWithAppcastItem:(SUAppcastItem *)item state:(SPUUserUpdateState *)state
                                reply:(void (^)(SPUUserUpdateChoice))reply {
    if (item.signingValidationStatus != SPUAppcastSigningValidationStatusSucceeded) {
        self.event(Failed, NULL, 0);
        reply(SPUUserUpdateChoiceDismiss);
        return;
    }
    if (item.informationOnlyUpdate ||
        !self.event(Found, item.displayVersionString.UTF8String, item.contentLength)) {
        reply(SPUUserUpdateChoiceDismiss);
        return;
    }
    if (state.stage == SPUUserUpdateStageInstalling) {
        self.ready = reply;
        self.event(ResumedReady, NULL, 0);
        return;
    }
    self.offer = reply;
    if (self.automaticDownloads) {
        self.offer = nil;
        self.event(DownloadStarted, NULL, 0);
        reply(SPUUserUpdateChoiceInstall);
    }
}
- (void)showUpdateReleaseNotesWithDownloadData:(SPUDownloadData *)data {}
- (void)showUpdateReleaseNotesFailedToDownloadWithError:(NSError *)error {}
- (void)showUpdateNotFoundWithError:(NSError *)error acknowledgement:(void (^)(void))ack {
    self.event(UpToDate, NULL, 0);
    ack();
}
- (void)showUpdaterError:(NSError *)error acknowledgement:(void (^)(void))ack {
    self.event(Failed, NULL, 0);
    ack();
}
- (void)showDownloadInitiatedWithCancellation:(void (^)(void))cancel {
    self.event(DownloadStarted, NULL, 0);
}
- (void)showDownloadDidReceiveExpectedContentLength:(uint64_t)length {
    self.event(ExpectedSize, NULL, length);
}
- (void)showDownloadDidReceiveDataOfLength:(uint64_t)length {
    self.event(Data, NULL, length);
}
- (void)showDownloadDidStartExtractingUpdate {
    self.event(Extracting, NULL, 0);
}
- (void)showExtractionReceivedProgress:(double)progress {
    if (progress >= 1.0) self.event(Preparing, NULL, 0);
}
- (void)showReadyToInstallAndRelaunch:(void (^)(SPUUserUpdateChoice))reply {
    self.ready = reply;
    self.event(Ready, NULL, 0);
}
- (void)showInstallingUpdateWithApplicationTerminated:(BOOL)terminated
                         retryTerminatingApplication:(void (^)(void))retry {
    self.retry = retry;
    self.event(Installing, NULL, 0);
}
- (void)showUpdateInstalledAndRelaunched:(BOOL)relaunched acknowledgement:(void (^)(void))ack {
    ack();
}
- (void)dismissUpdateInstallation {
    self.offer = nil;
    self.ready = nil;
    self.retry = nil;
}
- (void)showUpdateInFocus {}
- (BOOL)updater:(SPUUpdater *)updater mayPerformUpdateCheck:(SPUUpdateCheck)check error:(NSError **)error {
    return self.event(Checking, NULL, 0);
}
- (NSString *)feedURLStringForUpdater:(SPUUpdater *)updater {
    return self.feedURL;
}
- (BOOL)updater:(SPUUpdater *)updater shouldDownloadReleaseNotesForUpdate:(SUAppcastItem *)item {
    return NO;
}
- (void)updater:(SPUUpdater *)updater didFinishUpdateCycleForUpdateCheck:(SPUUpdateCheck)check error:(NSError *)error {
    if (error.code == SUNoUpdateError) self.event(UpToDate, NULL, 0);
    else if (error != nil) self.event(Failed, NULL, 0);
    else self.event(Finished, NULL, 0);
}
@end

static ElarisUpdateDriver *driver;

bool elaris_sparkle_start(Event event, const char *installedVersion) {
    if (!NSThread.isMainThread) return false;
    if (driver != nil) return true;
    NSBundle *bundle = NSBundle.mainBundle;
    NSString *version = [NSString stringWithUTF8String:installedVersion];
    if (![[bundle objectForInfoDictionaryKey:@"CFBundleShortVersionString"] isEqual:version]) return false;
    NSNumber *readOnly = nil;
    if (![bundle.bundleURL getResourceValue:&readOnly forKey:NSURLVolumeIsReadOnlyKey error:NULL] ||
        readOnly.boolValue) return false;
    NSString *feedString = [bundle objectForInfoDictionaryKey:@"SUFeedURL"];
    if (![feedString isKindOfClass:NSString.class]) return false;
    NSURL *feed = [NSURL URLWithString:feedString];
#ifdef ELARIS_SPARKLE_TEST_FEED
    if (![bundle.bundleIdentifier isEqualToString:@"org.elarisbrowser.Elaris.SparkleFixture"] ||
        ![feed.scheme isEqualToString:@"http"] ||
        ![feed.host isEqualToString:@"localhost"]) return false;
#else
    if (![bundle.bundleIdentifier isEqualToString:@"org.elarisbrowser.Elaris"] ||
        ![feed.scheme isEqualToString:@"https"] || feed.host.length == 0) return false;
#endif
    if (![bundle.bundlePath.pathExtension isEqualToString:@"app"] ||
        [bundle.bundlePath containsString:@"/AppTranslocation/"] ||
        ![[bundle objectForInfoDictionaryKey:@"SUFeedURL"] isKindOfClass:NSString.class] ||
        ![[bundle objectForInfoDictionaryKey:@"SUPublicEDKey"] isKindOfClass:NSString.class] ||
        ![[bundle objectForInfoDictionaryKey:@"SUVerifyUpdateBeforeExtraction"] isEqual:@YES] ||
        ![[bundle objectForInfoDictionaryKey:@"SURequireSignedFeed"] isEqual:@YES] ||
        ![[bundle objectForInfoDictionaryKey:@"SURequireFeedBundleIdentifier"] isEqual:@YES] ||
        ![[bundle objectForInfoDictionaryKey:@"SUAllowsPackageUpdates"] isEqual:@NO] ||
        ![[bundle objectForInfoDictionaryKey:@"SUSignedFeedFailureExpirationInterval"] isEqual:@0]) return false;

    ElarisUpdateDriver *candidate = [[ElarisUpdateDriver alloc] init];
    candidate.event = event;
    candidate.feedURL = feedString;
    candidate.automaticDownloads = [NSUserDefaults.standardUserDefaults objectForKey:@"ElarisAutomaticDownloads"] == nil ||
        [NSUserDefaults.standardUserDefaults boolForKey:@"ElarisAutomaticDownloads"];
    candidate.updater = [[SPUUpdater alloc] initWithHostBundle:bundle applicationBundle:bundle
                                                    userDriver:candidate delegate:candidate];
    [candidate.updater clearFeedURLFromUserDefaults];
    candidate.updater.automaticallyDownloadsUpdates = NO;
    if (![candidate.updater startUpdater:NULL]) return false;
    driver = candidate;
    return true;
}

void elaris_sparkle_check_in_background(void) {
    if (NSThread.isMainThread && !driver.updater.sessionInProgress) [driver.updater checkForUpdatesInBackground];
}

void elaris_sparkle_check(void) {
    if (NSThread.isMainThread && driver.updater.canCheckForUpdates) [driver.updater checkForUpdates];
}

void elaris_sparkle_download(void) {
    if (!NSThread.isMainThread || driver.offer == nil) return;
    void (^reply)(SPUUserUpdateChoice) = driver.offer;
    driver.offer = nil;
    reply(SPUUserUpdateChoiceInstall);
}

bool elaris_sparkle_install(void) {
    if (!NSThread.isMainThread) return false;
    if (driver.ready != nil) {
        void (^reply)(SPUUserUpdateChoice) = driver.ready;
        driver.ready = nil;
        reply(SPUUserUpdateChoiceInstall);
        return true;
    } else if (driver.retry != nil) {
        void (^retry)(void) = driver.retry;
        driver.retry = nil;
        retry();
        return true;
    }
    return false;
}

bool elaris_sparkle_preference(bool checks) {
    return NSThread.isMainThread && (checks ? driver.updater.automaticallyChecksForUpdates : driver.automaticDownloads);
}

void elaris_sparkle_toggle(bool checks) {
    if (!NSThread.isMainThread) return;
    if (checks) driver.updater.automaticallyChecksForUpdates = !driver.updater.automaticallyChecksForUpdates;
    else {
        driver.automaticDownloads = !driver.automaticDownloads;
        [NSUserDefaults.standardUserDefaults setBool:driver.automaticDownloads forKey:@"ElarisAutomaticDownloads"];
    }
}

#ifdef ELARIS_SPARKLE_TEST_FEED
void elaris_sparkle_fixture_init(void) {
    if (!NSThread.isMainThread) return;
    [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
}

void elaris_sparkle_fixture_pump(void) {
    if (!NSThread.isMainThread) return;
    @autoreleasepool {
        [NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    }
}

bool elaris_sparkle_fixture_busy(void) {
    return NSThread.isMainThread && driver.updater.sessionInProgress;
}

void elaris_sparkle_fixture_discard(void) {
    if (!NSThread.isMainThread || driver.ready == nil) return;
    void (^reply)(SPUUserUpdateChoice) = driver.ready;
    driver.ready = nil;
    reply(SPUUserUpdateChoiceSkip);
}
#endif
