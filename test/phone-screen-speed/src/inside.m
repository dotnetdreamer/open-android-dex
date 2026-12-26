// The Mac's half of the measurement, put into the program that is looked at (DYLD_INSERT_LIBRARIES), scrcpy's and ours
// alike. A program may see its own window without asking anybody (SCShareableContent.currentProcess), so this needs no
// permission to record the screen, and it knows the refresh each picture was on the screen at.
//
// It writes a line for everything it sees to OADX_PS_SPEED_LOG, times in milliseconds of the Mac's own steady clock:
//
//   clock <now> <the same moment in wall time>
//   began <when the program was started, wall time>
//   window <when its window was first there> <its screen's pictures a second> <width> <height, in pixels>
//   handed <when a picture was given to the window's layer>
//   seen <when a picture was on the screen> <the number in it, or ->
//   press <when one was put into the program's own events>
//   changed <when the picture that shows another colour at that place was on the screen>
//   move <when the held mouse was moved> <where to, in widths of the strip below its upper edge>
//   dropped
//   shot <width> <height> <left> <top> <width> <height of the strip> <the number in it>
//
// and does what it is told in lines of OADX_PS_SPEED_DO (a pipe): "press <across> <down>", the place in widths of the page's
// strip from its left upper corner, as phone-screen-speed's own presses are; "drag <seconds> <across> <from> <to>", the same
// as its drag; "shot <file>", the last picture into a file, four bytes for each pixel; "clock", that line once more.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/CAMetalLayer.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <mach/mach_time.h>
#import <objc/runtime.h>
#import <sys/sysctl.h>

static FILE *out;
static double tick; // milliseconds in one of mach's units

static double ms(uint64_t t) { return t * tick; }
static double wall(void) {
  struct timespec t;
  clock_gettime(CLOCK_REALTIME, &t);
  return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}
__attribute__((format(printf, 1, 2))) static void say(const char *f, ...) {
  va_list a;
  va_start(a, f);
  flockfile(out);
  vfprintf(out, f, a);
  fputc('\n', out);
  fflush(out);
  funlockfile(out);
  va_end(a);
}

// ---------------------------------------------------------------- the strip of the page, as strip.rs reads it

static const int CELLS = 22;
typedef struct { int x, y, wide, top, high; } Strip;

static bool magenta(const uint8_t *p) { return p[2] > 170 && p[1] < 110 && p[0] > 170; }
static bool cyan(const uint8_t *p) { return p[2] < 110 && p[1] > 170 && p[0] > 170; }

static bool find(const uint8_t *b, size_t row, int w, int h, Strip *s) {
  for (int y = 0; y < h; y += 2) {
    const uint8_t *l = b + y * row;
    int x = 0;
    while (x < w && !magenta(l + x * 4)) x++;
    if (x == w) continue;
    int end = w - 1;
    while (end > x && !cyan(l + end * 4)) end--;
    int run = x;
    while (run < w && magenta(l + run * 4)) run++;
    int wide = end + 1 - x;
    // The first of the cells is about as wide as the part it should be.
    if (wide < CELLS * 6 || abs((run - x) - wide / CELLS) > 3) continue;
    const uint8_t *in = b + (x + (run - x) / 2) * 4;
    int top = y, down = y;
    while (top > 0 && magenta(in + (top - 1) * row)) top--;
    while (down < h && magenta(in + down * row)) down++;
    if (down - top < 4) continue;
    *s = (Strip){x, (top + down) / 2, wide, top, down - top};
    return true;
  }
  return false;
}

static int number(const uint8_t *b, size_t row, int w, int h, Strip s) {
  if (s.y >= h || s.x + s.wide > w) return -1;
  int all = 0;
  const uint8_t *l = b + s.y * row;
  if (!magenta(l + (s.x + s.wide / (2 * CELLS)) * 4) || !cyan(l + (s.x + s.wide * (2 * CELLS - 1) / (2 * CELLS)) * 4)) return -1;
  for (int i = 1; i <= 20; i++) all = all << 1 | (l[(s.x + s.wide * (2 * i + 1) / (2 * CELLS)) * 4 + 1] > 127);
  int v = all >> 4;
  return ((v ^ v >> 4 ^ v >> 8 ^ v >> 12) & 15) == (all & 15) ? v : -1;
}

// ---------------------------------------------------------------- the eye

static Strip strip;
static bool found;
static double scale; // the picture's pixels in one of the window's points
static CMSampleBufferRef last; // the picture that was seen last; this and what follows is the eye's queue's alone
static int watched[2], was; // where a press is waited for, and the colour there before it (-1: none is)
static dispatch_queue_t sight;

static int colour(const uint8_t *b, size_t row, const int at[2]) {
  const uint8_t *p = b + at[1] * row + at[0] * 4;
  return p[0] << 16 | p[1] << 8 | p[2];
}
static bool another(int a, int b) { return abs((a >> 16) - (b >> 16)) + abs((a >> 8 & 255) - (b >> 8 & 255)) + abs((a & 255) - (b & 255)) > 120; }

@interface Eye : NSObject <SCStreamOutput>
@property SCStream *stream;
@end
@implementation Eye
- (void)stream:(SCStream *)s didOutputSampleBuffer:(CMSampleBufferRef)b ofType:(SCStreamOutputType)type {
  NSDictionary *about = ((__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(b, false)).firstObject;
  if ([about[SCStreamFrameInfoStatus] intValue] != SCFrameStatusComplete) return;
  CVPixelBufferRef p = CMSampleBufferGetImageBuffer(b);
  if (!p) return;
  double at = ms([about[SCStreamFrameInfoDisplayTime] unsignedLongLongValue]);
  CVPixelBufferLockBaseAddress(p, kCVPixelBufferLock_ReadOnly);
  const uint8_t *base = CVPixelBufferGetBaseAddress(p);
  size_t row = CVPixelBufferGetBytesPerRow(p);
  int w = (int)CVPixelBufferGetWidth(p), h = (int)CVPixelBufferGetHeight(p);
  int n = found ? number(base, row, w, h, strip) : -1;
  if (n < 0 && (found = find(base, row, w, h, &strip))) n = number(base, row, w, h, strip);
  bool changed = was >= 0 && watched[0] < w && watched[1] < h && another(colour(base, row, watched), was);
  CVPixelBufferUnlockBaseAddress(p, kCVPixelBufferLock_ReadOnly);
  if (changed) { was = -1; say("changed %.3f", at); }
  if (last) CFRelease(last);
  last = (CMSampleBufferRef)CFRetain(b);
  if (n < 0) say("seen %.3f -", at);
  else say("seen %.3f %d", at, n);
}
@end
static Eye *eye;

static void look(NSWindow *w) {
  CGWindowID id = (CGWindowID)w.windowNumber;
  NSSize size = w.frame.size;
  scale = w.backingScaleFactor;
  [SCShareableContent getCurrentProcessShareableContentWithCompletionHandler:^(SCShareableContent *c, NSError *e) {
    for (SCWindow *s in c.windows) {
      if (s.windowID != id) continue;
      SCStreamConfiguration *how = [SCStreamConfiguration new];
      how.width = size.width * scale;
      how.height = size.height * scale;
      how.minimumFrameInterval = CMTimeMake(1, 240);
      how.queueDepth = 8;
      how.showsCursor = NO;
      how.pixelFormat = kCVPixelFormatType_32BGRA;
      // Not in the screen's own colours, which are others on every Mac: cyan has a good deal of red on a wide one.
      how.colorSpaceName = kCGColorSpaceSRGB;
      how.ignoreShadowsSingleWindow = YES;
      eye = [Eye new];
      eye.stream = [[SCStream alloc] initWithFilter:[[SCContentFilter alloc] initWithDesktopIndependentWindow:s] configuration:how delegate:nil];
      [eye.stream addStreamOutput:eye type:SCStreamOutputTypeScreen sampleHandlerQueue:sight error:nil];
      [eye.stream startCaptureWithCompletionHandler:^(NSError *bad) { say("looking %.3f %s", ms(mach_absolute_time()), bad ? bad.localizedDescription.UTF8String : ""); }];
      return;
    }
    say("blind %s", e ? e.localizedDescription.UTF8String : "its window is not in the list");
  }];
}

// ---------------------------------------------------------------- the moment a picture is handed over

static void swap(Class c, SEL a, IMP with, IMP *was) {
  Method m = class_getInstanceMethod(c, a);
  if (m) *was = method_setImplementation(m, with);
}
static void (*enqueue)(id, SEL, CMSampleBufferRef);
static void enqueued(id me, SEL a, CMSampleBufferRef b) { say("handed %.3f", ms(mach_absolute_time())); enqueue(me, a, b); }
static id (*drawable)(id, SEL);
static id drawn(id me, SEL a) { say("handed %.3f", ms(mach_absolute_time())); return drawable(me, a); }

// ---------------------------------------------------------------- presses

/// Its last picture, for whom `f` is.
static void with_last(void (^f)(const uint8_t *base, size_t row, int w, int h)) {
  dispatch_async(sight, ^{
    CVPixelBufferRef p = last ? CMSampleBufferGetImageBuffer(last) : NULL;
    if (!p || !found) { say("nowhere"); return; }
    CVPixelBufferLockBaseAddress(p, kCVPixelBufferLock_ReadOnly);
    f(CVPixelBufferGetBaseAddress(p), CVPixelBufferGetBytesPerRow(p), (int)CVPixelBufferGetWidth(p), (int)CVPixelBufferGetHeight(p));
    CVPixelBufferUnlockBaseAddress(p, kCVPixelBufferLock_ReadOnly);
  });
}

static void mouse(NSWindow *w, NSEventType t, double x, double y) {
  NSPoint at = NSMakePoint(x / scale, w.frame.size.height - y / scale);
  [NSApp postEvent:[NSEvent mouseEventWithType:t location:at modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:w.windowNumber context:nil eventNumber:0 clickCount:1 pressure:t != NSEventTypeLeftMouseUp] atStart:NO];
}

/// As often as an ordinary mouse says where it is, and once along the way in 700 ms.
static void drag(NSWindow *w, double seconds, double across, double from, double to) {
  Strip s = strip;
  double x = s.x + s.wide * across;
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
    mouse(w, NSEventTypeLeftMouseDown, x, s.top + s.wide * from);
    double began = ms(mach_absolute_time()), t = 0;
    for (int i = 1; t < seconds * 1000; i++) {
      mach_wait_until((uint64_t)((began + i * 8) / tick));
      t = ms(mach_absolute_time()) - began;
      double y = s.top + s.wide * (from + (to - from) * (1 - fabs(fmod(t / 700, 2) - 1)));
      say("move %.3f %.5f", began + t, (y - s.top) / s.wide);
      mouse(w, NSEventTypeLeftMouseDragged, x, y);
    }
    mouse(w, NSEventTypeLeftMouseUp, x, s.top + s.wide * from);
    say("dropped");
  });
}

static void press(NSWindow *w, double across, double down) {
  with_last(^(const uint8_t *base, size_t row, int wide, int high) {
    watched[0] = strip.x + strip.wide * across;
    watched[1] = strip.top + strip.wide * down;
    if (watched[0] >= wide || watched[1] >= high) { say("nowhere"); return; }
    was = colour(base, row, watched);
    double x = watched[0], y = watched[1];
    say("press %.3f", ms(mach_absolute_time()));
    mouse(w, NSEventTypeLeftMouseDown, x, y);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_MSEC), dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{ mouse(w, NSEventTypeLeftMouseUp, x, y); });
  });
}

static void shoot(const char *file) {
  char *to = strdup(file);
  with_last(^(const uint8_t *base, size_t row, int w, int h) {
    FILE *f = fopen(to, "wb");
    free(to);
    if (!f) { say("nowhere"); return; }
    for (int y = 0; y < h; y++) fwrite(base + y * row, 4, w, f);
    fclose(f);
    say("shot %d %d %d %d %d %d %d", w, h, strip.x, strip.top, strip.wide, strip.high, number(base, row, w, h, strip));
  });
}

static void clocks(void) { say("clock %.3f %.3f", ms(mach_absolute_time()), wall()); }

static void listen_to(const char *pipe, NSWindow *w) {
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    char l[1200], file[1100];
    FILE *f = fopen(pipe, "r+"); // written to as well, so that it does not end with the first who writes
    double seconds, across, down, to;
    while (f && fgets(l, sizeof l, f)) {
      if (sscanf(l, "press %lf %lf", &across, &down) == 2) press(w, across, down);
      else if (sscanf(l, "drag %lf %lf %lf %lf", &seconds, &across, &down, &to) == 4) drag(w, seconds, across, down, to);
      else if (sscanf(l, "shot %1099[^\n]", file) == 1) shoot(file);
      else if (!strncmp(l, "clock", 5)) clocks();
    }
  });
}

/// The window is looked for from the start: every other millisecond, on the program's own thread for such things.
static void wait_for_window(void) {
  for (NSWindow *w in NSApp.windows) {
    if (!w.visible || w.frame.size.width < 150 || w.frame.size.height < 150) continue;
    say("window %.3f %ld %.0f %.0f", ms(mach_absolute_time()), (long)w.screen.maximumFramesPerSecond, w.frame.size.width * w.backingScaleFactor, w.frame.size.height * w.backingScaleFactor);
    look(w);
    if (getenv("OADX_PS_SPEED_DO")) listen_to(getenv("OADX_PS_SPEED_DO"), w);
    return;
  }
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ wait_for_window(); });
}

__attribute__((constructor)) static void begin(void) {
  const char *log = getenv("OADX_PS_SPEED_LOG");
  if (!log || !(out = fopen(log, "w"))) return;
  // The programs it starts (adb) have no window.
  unsetenv("DYLD_INSERT_LIBRARIES");
  mach_timebase_info_data_t t;
  mach_timebase_info(&t);
  tick = (double)t.numer / t.denom / 1e6;
  sight = dispatch_queue_create("speed-eye", dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INTERACTIVE, 0));
  was = -1;
  clocks();
  struct kinfo_proc me;
  size_t n = sizeof me;
  if (!sysctl((int[]){CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()}, 4, &me, &n, NULL, 0)) {
    say("began %.3f", me.kp_proc.p_starttime.tv_sec * 1e3 + me.kp_proc.p_starttime.tv_usec / 1e3);
  }
  swap(AVSampleBufferDisplayLayer.class, @selector(enqueueSampleBuffer:), (IMP)enqueued, (IMP *)&enqueue);
  swap(CAMetalLayer.class, @selector(nextDrawable), (IMP)drawn, (IMP *)&drawable);
  dispatch_async(dispatch_get_main_queue(), ^{ wait_for_window(); });
}
