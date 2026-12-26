//! What a Mac wants of a program with a window: its main thread, which is
//! AppKit's, an entry in the Dock, and a menu bar. Tauri has all that for the
//! app; the small program has no Tauri.
//!
//! The bundle it lies in (openandroiddex-tray/mac, "Screen") gives it its name
//! and its picture, and says that it starts without a Dock icon: that is
//! asked for by a run that is about to have a window ([`into_the_dock`]).

use std::sync::mpsc::Sender;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply, NSEventModifierFlags,
    NSMenu, NSMenuItem,
};
use objc2_foundation::NSString;

use super::{News, Told};

const NAME: &str = "Open Android DeX";
/// The first word of a run that is only there to end one program with another.
const UNTIL: &str = "--until";

/// Where the menu's Quit and a click in the Dock are said.
static NEWS: OnceLock<Sender<News>> = OnceLock::new();

pub fn tell(news: Sender<News>) {
    let _ = NEWS.set(news);
}

/// `run` on a thread of its own, with the main thread AppKit's meanwhile. The
/// program ends with what `run` returns.
pub fn around(run: impl FnOnce() -> i32 + Send + 'static) -> i32 {
    let Some(mtm) = MainThreadMarker::new() else { return super::End::NoPicture as i32 };
    let app = NSApplication::sharedApplication(mtm);
    let delegate = Delegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setMainMenu(Some(&menu_bar(mtm)));
    // At a login macOS starts again what was open at the last logout. This one has the icon to start it, and shows nothing without.
    app.disableRelaunchOnLogin();
    // One that falls over ends the program, as it does where it has the main thread: a window nobody looks after answers
    // to nothing, not even to Quit.
    let whole = move || std::process::exit(std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or(101));
    if std::thread::Builder::new().name("run".into()).spawn(whole).is_err() {
        return super::End::NoPicture as i32;
    }
    app.run();
    0
}

/// Its icon in the Dock, and with it its menu bar. Before the window is made:
/// one shown by a program without a Dock icon gets no menu bar when it is
/// given one later. And not sooner: one that is only ready has nothing to show.
pub fn into_the_dock() {
    dispatch2::run_on_main(|mtm| {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Regular);
    });
}

/// The window has gone, and files are still on their way: nothing to see of that.
pub fn out_of_the_dock() {
    dispatch2::run_on_main(|mtm| {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    });
}

/// Opens the app this program lies in, at Contents/Helpers/Open Android DeX.app/Contents/MacOS.
pub fn open_the_app() -> i32 {
    let app = std::env::current_exe().ok().and_then(|me| me.ancestors().nth(6).map(std::path::Path::to_path_buf));
    let opened = app.filter(|a| a.extension().is_some_and(|e| e == "app")).map(|a| std::process::Command::new("/usr/bin/open").arg(a).status());
    i32::from(!opened.is_some_and(|how| how.is_ok_and(|s| s.success())))
}

define_class!(
    // SAFETY: NSObject asks nothing of a subclass that this breaks, and it has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "OpenAndroidDeXScreenProgram"]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// Quit: the window closes first, so that the phone hears of it, and the program ends with it.
        /// "Later" and not "no", which would stop a person's logging out.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            if say(Told::Close) {
                NSApplicationTerminateReply::TerminateLater
            } else {
                // It has no window yet, and nobody has asked for one.
                NSApplicationTerminateReply::TerminateNow
            }
        }

        /// A click on it in the Dock.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            say(Told::Front);
            false
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn secure_state(&self, _app: &NSApplication) -> bool {
            true
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm);
        // SAFETY: NSObject's init takes nothing.
        unsafe { msg_send![this, init] }
    }
}

/// Whether there was anybody to tell.
fn say(what: Told) -> bool {
    NEWS.get().is_some_and(|news| news.send(News::Told(what)).is_ok())
}

/// The menus every Mac program has, with the system's own actions: each goes
/// to whatever is in front, which is the window. Copy and Paste among them are
/// the window's to answer, for the phone.
fn menu_bar(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let command = NSEventModifierFlags::Command;
    let item = |menu: &NSMenu, title: &str, action: Sel, key: &str, with: NSEventModifierFlags| {
        // SAFETY: the actions are AppKit's own, sent along the responder chain.
        let i = unsafe { menu.addItemWithTitle_action_keyEquivalent(&NSString::from_str(title), Some(action), &NSString::from_str(key)) };
        i.setKeyEquivalentModifierMask(with);
    };
    let sub = |title: &str| {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        let entry = NSMenuItem::new(mtm);
        entry.setSubmenu(Some(&menu));
        bar.addItem(&entry);
        menu
    };

    // The first is named by the system, after the program.
    let own = sub("");
    item(&own, &format!("About {NAME}"), sel!(orderFrontStandardAboutPanel:), "", command);
    own.addItem(&NSMenuItem::separatorItem(mtm));
    item(&own, &format!("Hide {NAME}"), sel!(hide:), "h", command);
    item(&own, "Hide Others", sel!(hideOtherApplications:), "h", command | NSEventModifierFlags::Option);
    item(&own, "Show All", sel!(unhideAllApplications:), "", command);
    own.addItem(&NSMenuItem::separatorItem(mtm));
    item(&own, &format!("Quit {NAME}"), sel!(terminate:), "q", command);

    let edit = sub("Edit");
    item(&edit, "Undo", sel!(undo:), "z", command);
    item(&edit, "Redo", sel!(redo:), "z", command | NSEventModifierFlags::Shift);
    edit.addItem(&NSMenuItem::separatorItem(mtm));
    item(&edit, "Cut", sel!(cut:), "x", command);
    item(&edit, "Copy", sel!(copy:), "c", command);
    item(&edit, "Paste", sel!(paste:), "v", command);
    item(&edit, "Select All", sel!(selectAll:), "a", command);

    let view = sub("View");
    item(&view, "Enter Full Screen", sel!(toggleFullScreen:), "f", command | NSEventModifierFlags::Control);

    let window = sub("Window");
    item(&window, "Minimize", sel!(performMiniaturize:), "m", command);
    item(&window, "Zoom", sel!(performZoom:), "", command);
    window.addItem(&NSMenuItem::separatorItem(mtm));
    item(&window, "Close", sel!(performClose:), "w", command);
    NSApplication::sharedApplication(mtm).setWindowsMenu(Some(&window));
    bar
}

/// A child that ends with this program however it ends, a crash and Force
/// Quit too: a Mac has no such tie between two programs, so another small run
/// of this one waits for whichever goes first ([`until`]).
pub fn end_with_this_program(child: &std::process::Child) {
    let watch = std::env::current_exe().and_then(|me| {
        std::process::Command::new(me)
            .args([UNTIL, &std::process::id().to_string(), &child.id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    });
    match watch {
        // Waited for, so that it is not left behind as a zombie.
        Ok(mut w) => {
            std::thread::spawn(move || w.wait());
        }
        Err(e) => log::warn!("the sound would outlive this program if it were killed: {e}"),
    }
}

/// The run that does the waiting: `--until <the program> <its child>`. None
/// when this is not one.
pub fn until() -> Option<i32> {
    let mut line = std::env::args().skip(1);
    if line.next().as_deref() != Some(UNTIL) {
        return None;
    }
    let mut pid = || line.next().and_then(|p| p.parse::<libc::pid_t>().ok());
    let (Some(program), Some(child)) = (pid(), pid()) else { return Some(1) };
    // SAFETY: a queue of our own, and events that live on this stack for the calls that use them.
    unsafe {
        let queue = libc::kqueue();
        for p in [child, program] {
            let ask = libc::kevent {
                ident: p as usize,
                filter: libc::EVFILT_PROC,
                flags: libc::EV_ADD,
                fflags: libc::NOTE_EXIT,
                data: 0,
                udata: std::ptr::null_mut(),
            };
            if libc::kevent(queue, &ask, 1, std::ptr::null_mut(), 0, std::ptr::null()) < 0 {
                // Gone already.
                if p == program {
                    libc::kill(child, libc::SIGKILL);
                }
                return Some(0);
            }
        }
        let mut first: libc::kevent = std::mem::zeroed();
        while libc::kevent(queue, std::ptr::null(), 0, &mut first, 1, std::ptr::null()) < 1 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return Some(1);
            }
        }
        if first.ident == program as usize {
            libc::kill(child, libc::SIGKILL);
        }
    }
    Some(0)
}
