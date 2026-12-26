//! Looks at a window that shows a phone's screen from outside, whoever's window it is: when its picture changes on this
//! computer's screen, how soon after a real press of the mouse, how soon after its program was started, and what that
//! program takes. test/phone-screen-speed.mjs runs it and reckons with what it says; the times are this computer's
//! performance counter in milliseconds, the clock node has too (`process.hrtime`).
//!
//!   phone-screen-speed screen                                 how often this computer's screen is made anew
//!   phone-screen-speed start [--env K=V].. -- <program> ..    starts a window's program: until its window, its first picture
//!   phone-screen-speed watch <pid> <seconds>                  every picture of it: when, and the number it carries
//!   phone-screen-speed press <pid> <times> <across> <down>    real presses, each until its place has changed
//!   phone-screen-speed tap, pull    the same by messages to the window, for a screen that cannot be used (--unseen)
//!   phone-screen-speed drag <pid> <seconds> <across> <from> <to>    the mouse held down, evenly up and down, and the pictures
//!   phone-screen-speed apart <program> ..    the program, and all it starts, on a desktop of its own that nobody sees
//!   phone-screen-speed cost <pid> <seconds>                   processor time and memory
//!   phone-screen-speed shot <pid> <file>                      the window's picture, as it is on the screen
#[cfg(windows)]
mod desk;
#[cfg(windows)]
mod strip;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match win::run(&a.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(said) => println!("{said}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this looks at windows with Windows' own means; doc/phone-screen.md says how it is done on a Mac");
    std::process::exit(2);
}
