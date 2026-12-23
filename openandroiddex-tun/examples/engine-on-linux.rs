//! The engine on a Linux adapter, for the test in a container
//! (test/engine-on-linux.sh): a real kernel's connections and name questions
//! go into the adapter, and what the engine makes of them is looked at from
//! both ends. Linux is where this can be run with no administrator's
//! approval on the computer the app is built on: inside a container the test
//! is root, and the adapter is the container's own.
//!
//! `engine-on-linux --relay 127.0.0.1:47999 [--name oadx0]`
//!
//! The routes are the test's to add. Every connection is said to be process
//! 4242's, so the test can look for the program's line in the request.

#[cfg(target_os = "linux")]
#[tokio::main]
async fn main() {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    use openandroiddex_tun::dns::Names;
    use openandroiddex_tun::engine::{self, Counts, Settings};
    use openandroiddex_tun::adapter;

    struct ToStderr;
    impl log::Log for ToStderr {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
        fn flush(&self) {}
    }
    static LOG: ToStderr = ToStderr;
    let _ = log::set_logger(&LOG);
    // OADX_TRACE=1: the stack's own account of every connection too, for looking into one that went wrong.
    log::set_max_level(if std::env::var_os("OADX_TRACE").is_some() { log::LevelFilter::Trace } else { log::LevelFilter::Debug });

    let words: Vec<String> = std::env::args().skip(1).collect();
    let word_after = |flag: &str| words.iter().position(|w| w == flag).and_then(|i| words.get(i + 1)).cloned();
    let Some(relay) = word_after("--relay").and_then(|r| r.parse().ok()) else {
        eprintln!("engine-on-linux --relay <address:port> [--name <adapter>]");
        std::process::exit(2);
    };
    let name = word_after("--name").unwrap_or_else(|| "oadx0".into());

    let device = match adapter::open(&name) {
        Ok(d) => d,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
    };
    let settings = Arc::new(Settings {
        relay,
        mtu: adapter::MTU,
        names: Arc::new(Names::new()),
        owner: Box::new(|_, _| Some(4242)),
        counts: Counts::default(),
    });
    {
        // The counts, on a line of their own whenever they change.
        let settings = settings.clone();
        tokio::spawn(async move {
            let mut last = (0, 0, 0, 0);
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let c = &settings.counts;
                let now = (
                    c.carried.load(Ordering::Relaxed),
                    c.refused.load(Ordering::Relaxed),
                    c.names.load(Ordering::Relaxed),
                    c.dropped.load(Ordering::Relaxed),
                );
                if now != last {
                    last = now;
                    eprintln!("COUNT carried={} refused={} names={} dropped={}", now.0, now.1, now.2, now.3);
                }
            }
        });
    }
    eprintln!("READY {name}");
    let (_stop, stopped) = tokio::sync::watch::channel(false);
    if let Err(e) = engine::run(device.into_framed(), settings, stopped).await {
        eprintln!("the engine stopped: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This test tool runs on Linux (see test/engine-on-linux.sh)");
    std::process::exit(2);
}
