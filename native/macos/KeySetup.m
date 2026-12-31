#import <AppKit/AppKit.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

// Single-purpose credential enrollment for the home profile.
// No network access, clipboard reads, subprocesses or command arguments.
static BOOL storeKey(NSString *value) {
    NSData *bytes = [value dataUsingEncoding:NSASCIIStringEncoding allowLossyConversion:NO];
    if (bytes.length < 16 || bytes.length > 4096) return NO;
    const unsigned char *token = bytes.bytes;
    for (NSUInteger i=0; i<bytes.length; i++) {
        if (token[i]<33 || token[i]>126 || token[i]=='*') return NO;
    }
    int dir = open(NSHomeDirectory().fileSystemRepresentation, O_RDONLY|O_DIRECTORY|O_NOFOLLOW);
    if (dir<0) return NO;
    for (NSString *part in @[@".config", @"project-harness", @"keys"]) {
        const char *path = part.fileSystemRepresentation;
        if (mkdirat(dir,path,0700)<0 && errno!=EEXIST) { close(dir); return NO; }
        int next=openat(dir,path,O_RDONLY|O_DIRECTORY|O_NOFOLLOW);
        close(dir);
        if (next<0) return NO;
        dir=next;
    }
    struct stat status;
    if (fstat(dir,&status) || status.st_uid!=geteuid() || (status.st_mode&0077)) {
        close(dir); return NO;
    }
    int fd=openat(dir,"home",O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW,0600);
    if (fd<0) {close(dir); return NO;}
    BOOL ok=write(fd,bytes.bytes,bytes.length)==(ssize_t)bytes.length && fsync(fd)==0;
    if (close(fd)!=0) ok=NO;
    if (!ok) unlinkat(dir,"home",0);
    close(dir);
    return ok;
}

@interface KeySetup : NSObject<NSApplicationDelegate>
@property(strong) NSWindow *window;
@property(strong) NSSecureTextField *field;
@property(strong) NSTextField *status;
@end

@implementation KeySetup
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    self.window=[[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,500,206)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable
        backing:NSBackingStoreBuffered defer:NO];
    self.window.title=@"Project Harness — ключ LiteLLM";
    self.window.releasedWhenClosed=NO;
    NSTextField *label=[NSTextField wrappingLabelWithString:@"Профиль home. Ключ останется на этом Mac в файле ~/.config/project-harness/keys/home с правами 0600. Существующий файл не заменяется."];
    label.frame=NSMakeRect(22,126,456,60);
    [self.window.contentView addSubview:label];
    self.field=[[NSSecureTextField alloc] initWithFrame:NSMakeRect(22,92,456,28)];
    self.field.placeholderString=@"Ключ LiteLLM";
    self.field.accessibilityLabel=@"Ключ LiteLLM";
    [self.window.contentView addSubview:self.field];
    self.status=[NSTextField labelWithString:@"Запросы к серверу не выполняются."];
    self.status.frame=NSMakeRect(22,61,456,21);
    [self.window.contentView addSubview:self.status];
    NSButton *button=[NSButton buttonWithTitle:@"Сохранить локально" target:self action:@selector(save:)];
    button.frame=NSMakeRect(275,14,205,36);
    [self.window.contentView addSubview:button];
    [self.window center];
    [self.window makeKeyAndOrderFront:nil];
    [self.window makeFirstResponder:self.field];
    [NSApp activate];
}
- (void)save:(NSButton *)sender {
    BOOL ok=storeKey(self.field.stringValue);
    self.field.stringValue=@"";
    self.status.stringValue=ok ? @"Ключ сохранён локально." : @"Проверьте ключ, права и отсутствие предыдущего файла.";
    if (ok) {sender.enabled=NO;self.field.enabled=NO;}
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {return YES;}
@end

int main(void) {
    @autoreleasepool {
        umask(0077);
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        KeySetup *controller=[KeySetup new];
        NSApp.delegate=controller;
        [NSApp run];
        NSApp.delegate=nil;
    }
    return 0;
}
