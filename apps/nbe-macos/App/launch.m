// nbe.app's own program (SPEC v0.4.46 row 49), in both of its bundles.
//
//   nbe.app                     becomes the board, as built in the repository
//   nbe.app/Contents/Helpers/nbe.app   asks macOS for the camera and the
//                               microphone, runs `scripts/nbe up --app`, and
//                               stays for as long as the engine does
//
// macOS gives the camera and the microphone to a program it knows by its
// signature. The board and the engine change with every build, and would be
// asked about again each time. This program does not change: it is built once,
// by `scripts/nbe app`, and what it starts has its permission.
//
// Resources/nbe.conf: `role board|show`, `repo PATH`, `home PATH` (~/.nbe),
// and in an app made for a test `env kept` and `ask no`. ~/.nbe/path: a terminal's PATH,
// which an app opened from the Dock does not have.
//
// Whoever opens the helper does not say what it runs with the camera: it has
// the hardened runtime (no library is put into it) and drops the environment
// it was given. What it runs is the repository's, which is the operator's own
// to write in, and so is whatever else runs as the operator.

#import <AVFoundation/AVFoundation.h>
#import <Foundation/Foundation.h>
#include <signal.h>
#include <spawn.h>
#include <sys/stat.h>
#include <sys/wait.h>

extern char **environ;

static NSString *in_home(NSString *name) {
  const char *home = getenv("NBE_HOME");
  return [home ? @(home) : [NSHomeDirectory() stringByAppendingPathComponent:@".nbe"] stringByAppendingPathComponent:name];
}

static NSDictionary<NSString *, NSString *> *conf(void) {
  NSString *program = NSBundle.mainBundle.executablePath.stringByResolvingSymlinksInPath;
  NSString *contents = program.stringByDeletingLastPathComponent.stringByDeletingLastPathComponent;
  NSString *text = [NSString stringWithContentsOfFile:[contents stringByAppendingPathComponent:@"Resources/nbe.conf"] encoding:NSUTF8StringEncoding error:nil];
  NSMutableDictionary *out = [NSMutableDictionary dictionary];
  for (NSString *line in [text componentsSeparatedByString:@"\n"]) {
    NSRange space = [line rangeOfString:@" "];
    if (space.location != NSNotFound) out[[line substringToIndex:space.location]] = [line substringFromIndex:space.location + 1];
  }
  out[@"app"] = contents.stringByDeletingLastPathComponent;
  return out;
}

static int run(NSArray<NSString *> *words, pid_t *pid) {
  char *argv[8] = {0};
  for (NSUInteger i = 0; i < words.count && i < 7; i++) argv[i] = (char *)words[i].fileSystemRepresentation;
  return posix_spawn(pid, argv[0], NULL, NULL, argv, environ);
}

static int board(NSDictionary *c) {
  NSString *built = [c[@"repo"] stringByAppendingPathComponent:@"apps/nbe-macos/.build/debug/nbe-operator-shell"];
  setenv("NBE_APP", [c[@"app"] fileSystemRepresentation], 1);
  setenv("NBE_REPO", [c[@"repo"] fileSystemRepresentation], 1);
  execl(built.fileSystemRepresentation, built.fileSystemRepresentation, "--app", NULL);
  execl("/usr/bin/osascript", "osascript", "-e",
        "display alert \"nbe is not built\" message \"In Terminal, in the folder nbe came in, run: scripts/nbe app\"", NULL);
  return 1;
}

/// A line for the board, in the file `up` goes on with.
static void say(NSString *line) {
  FILE *f = fopen(in_home(@"run/start").fileSystemRepresentation, "a");
  if (!f) return;
  fprintf(f, "%s\n", line.UTF8String);
  fclose(f);
}

/// The questions come before the engine starts: it cannot have a camera it
/// was given while it ran.
static void ask(AVMediaType kind, NSString *word) {
  if ([AVCaptureDevice authorizationStatusForMediaType:kind] == AVAuthorizationStatusNotDetermined) {
    say([@"ask " stringByAppendingString:word]);
    dispatch_semaphore_t answered = dispatch_semaphore_create(0);
    [AVCaptureDevice requestAccessForMediaType:kind completionHandler:^(BOOL granted) { dispatch_semaphore_signal(answered); }];
    dispatch_semaphore_wait(answered, DISPATCH_TIME_FOREVER);
  }
  if ([AVCaptureDevice authorizationStatusForMediaType:kind] != AVAuthorizationStatusAuthorized) say([@"denied " stringByAppendingString:word]);
}

static void drop_environment(void) {
  NSSet *kept = [NSSet setWithArray:@[ @"HOME", @"USER", @"LOGNAME", @"SHELL", @"TMPDIR", @"LANG", @"PATH", @"NBE_HOME" ]];
  for (NSString *name in NSProcessInfo.processInfo.environment)
    if (![kept containsObject:name]) unsetenv(name.UTF8String);
}

static int show(NSDictionary *c) {
  mode_t before = umask(077);
  [NSFileManager.defaultManager createDirectoryAtPath:in_home(@"run") withIntermediateDirectories:YES attributes:nil error:nil];
  say([NSString stringWithFormat:@"by %d", getpid()]);
  freopen(in_home(@"run/up.log").fileSystemRepresentation, "w", stdout);
  dup2(fileno(stdout), fileno(stderr));
  // A test of the start puts no question on the screen.
  if (![c[@"ask"] isEqual:@"no"]) {
    ask(AVMediaTypeVideo, @"camera");
    ask(AVMediaTypeAudio, @"microphone");
  }
  umask(before);
  pid_t up;
  int status = 1;
  if (run(@[ @"/bin/bash", [c[@"repo"] stringByAppendingPathComponent:@"scripts/nbe"], @"up", @"--app" ], &up) != 0) {
    say(@"end scripts/nbe could not be started");
    return 1;
  }
  while (waitpid(up, &status, 0) < 0 && errno == EINTR) {}
  if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) return 1;
  // What this program started has the camera for as long as it is here.
  NSString *first = [NSString stringWithContentsOfFile:in_home(@"run/engine.pid") encoding:NSUTF8StringEncoding error:nil];
  pid_t engine = [first componentsSeparatedByString:@"\n"].firstObject.intValue;
  while (engine > 1 && kill(engine, 0) == 0) sleep(1);
  return 0;
}

int main(void) {
  @autoreleasepool {
    NSDictionary *c = conf();
    if (!c[@"repo"]) return 2;
    BOOL kept = [c[@"env"] isEqual:@"kept"];
    if (c[@"home"]) setenv("NBE_HOME", [c[@"home"] fileSystemRepresentation], !kept);
    if (kept) setenv("NBE_APP_ENV", "kept", 1);
    else if ([c[@"role"] isEqual:@"show"]) drop_environment();
    NSString *path = [NSString stringWithContentsOfFile:in_home(@"path") encoding:NSUTF8StringEncoding error:nil];
    path = [path stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (path.length) setenv("PATH", path.UTF8String, 1);
    return [c[@"role"] isEqual:@"show"] ? show(c) : board(c);
  }
}
