#import <AppKit/AppKit.h>
#import <libproc.h>
#include <strings.h>

// Called from the client loop on the main thread. Never inspect key events,
// other processes' arguments, or window titles.
bool harness_game_active(void) {
    @autoreleasepool {
        NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
        if (!app || app.terminated) return false;
        NSString *name = app.localizedName.lowercaseString;
        if ([name isEqualToString:@"openmw"] || [name isEqualToString:@"openmw.exe"]) return true;
        char process[PROC_PIDPATHINFO_MAXSIZE] = {0};
        if (proc_name(app.processIdentifier, process, sizeof(process)) <= 0) return false;
        return !strcasecmp(process, "openmw.exe") || !strcasecmp(process, "openmw");
    }
}
