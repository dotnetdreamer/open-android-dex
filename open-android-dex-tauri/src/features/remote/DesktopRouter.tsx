import { useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { error as logError, info as logInfo } from "@tauri-apps/plugin-log";
import { load, type Store } from "@tauri-apps/plugin-store";
import type { DesktopEvent, DesktopPhone, InboxEvent, PutProgress, PutReport, TunnelVideo } from "../../lib/types";
import { ClipboardShare, type ToGuest } from "./clipboardShare";
import { CopyCard, DesktopCover, DropCover, InboxCard, merge, Notice, type Copy, type DesktopHost, type Inbox } from "./DesktopCards";
import { DesktopWindow } from "./DesktopWindow";
import { canDecode } from "./decode";
import { UsbDesktop, type Tier } from "./usb/UsbDesktop";

/**
 * A phone's desktop window, which reaches its phone one of three ways, in
 * this order:
 *
 * - **Over adb** — the cable, or wireless debugging — as video from the
 *   phone's encoder (UsbDesktop, remote_usb.rs): a local desktop's frame
 *   rate and a pointer that never lags.
 * - **Through the tunnel, as the same video** (remote_desktop_stream), at a
 *   bitrate for the route — Wi-Fi, the internet, a relay — that the phone
 *   lowers further while the link falls behind.
 * - **Through the tunnel, with the phone's own viewer page** (DesktopWindow,
 *   remote_desktop.rs): for a phone whose app has no video, and a webview
 *   that cannot decode it.
 *
 * Adb wins whenever the phone is on it. A cable pulled mid-session drops the
 * window onto the tunnel — the desktop itself lives on the phone, so nothing
 * in it is lost — and while it is there the window watches for the phone to
 * come back onto adb, and moves to it.
 *
 * The tunnel is remote access, which a phone need not have: Messages is opened
 * over adb with nothing set up (phonelink/mod.rs, phonelink_open). For such a
 * phone adb is the only way. Without it the window says to connect the phone,
 * and shows the desktop again once the phone is there.
 *
 * What crosses between this computer and the guest is the window's, whichever
 * way the picture comes, so it lives here and outlasts a move between the two:
 * the clipboard and its switch (clipboardShare.ts); files dropped on the
 * window, onto the guest's Desktop (remote_desktop_put); and what Linux sends
 * this computer, fetched into Downloads while the window is open
 * (remote_desktop_inbox). Files go through the tunnel either way, so a copy
 * under way carries on when the cable is pulled.
 *
 * A Linux without a desktop shows one program and nothing else, Messages. The
 * window then speaks of Messages, and takes no files: nobody would find them in
 * that Linux.
 */

/** remote_usb.rs's answer: the way to the video, and whether the phone is attached at all. */
interface OnAdb {
  link: UsbLink | null;
  here: boolean;
}

interface UsbLink {
  url: string;
  wireless: boolean;
}

type Route =
  | { kind: "probing" }
  /** The video, over adb or through the tunnel; `route` is the pill's word for the way. */
  | { kind: "video"; via: "adb" | "tunnel"; url: string; route: string; tier: Tier; start: boolean; key: number; wirelessAdb: boolean }
  /** The viewer page, through the tunnel. */
  | { kind: "tunnel"; key: number }
  /**
   * No way at the moment, for a phone without remote access: its cable is out,
   * nothing in it answers yet, this webview has no decoder, or the video keeps
   * dropping.
   */
  | { kind: "away"; why: "cable" | "asleep" | "decoder" | "drops" };

/** A tunnel route, as remote_desktop.rs names it, as a bitrate tier. Not known yet: as little as a relay carries. */
function tierOf(route: string | null | undefined): Tier {
  return route === "Wi-Fi" ? "wifi" : route === "Remote" ? "remote" : "relay";
}

/** How often the window on the tunnel looks for its phone on adb. Cheap: no process, a few ms per phone. */
const WATCH_MS = 3000;
/**
 * Watches in a row the phone must be on adb before the window moves to it. A
 * phone plugged back in is not settled at once: measured on the S25 Ultra,
 * adb saw it, lost it a second or two later as its USB came up again, and saw
 * it again — and the window followed it there, back, and there again.
 */
const ADB_SETTLE_WATCHES = 2;
/** How often, in watches, a window on the viewer page because the tunnel's video failed asks for it again. */
const VIDEO_RETRY_WATCHES = 4;
/** And one without remote access wakes its phone: that starts a program there. */
const WAKE_WATCHES = 4;
/**
 * A video stream that keeps ending moments after it began is not a cable
 * pulled; it is something the window cannot fix. After this many in a row it
 * stays on the viewer page, and does not try the video again for a while.
 */
const QUICK_LOSS_MS = 10_000;
const QUICK_LOSSES = 3;
const VIDEO_REST_MS = 30_000;

export function DesktopRouter({ phoneId }: { phoneId: string }) {
  const [name, setName] = useState("the phone");
  /** Whether the tunnel is a way to this phone, once the app has said so. Files take that way only. */
  const remote = useRef<Promise<boolean>>(Promise.resolve(true));
  /** The same, asked once more after a no: somebody may have set it up meanwhile, as this window tells them to. */
  const askAgain = useRef<() => Promise<boolean>>(() => remote.current);
  const [files, setFiles] = useState(true);
  /** The phone's Linux has no desktop: the program that the window shows, by name. */
  const [shows, setShows] = useState<string | null>(null);
  const showsRef = useRef(shows);
  showsRef.current = shows;
  const nameRef = useRef(name);
  nameRef.current = name;
  const [route, setRoute] = useState<Route>({ kind: "probing" });
  const routeRef = useRef(route);
  routeRef.current = route;
  const lost = useRef<() => void>(() => {});
  /** What the window does for the view that shows the desktop: there once the window's own effect has run. */
  const [host, setHost] = useState<DesktopHost | null>(null);
  /** The desktop is showing: a drop lands on it. */
  const [up, setUp] = useState(false);
  /** Files are being dragged over the window. */
  const [dragging, setDragging] = useState(false);
  const [copy, setCopy] = useState<Copy | null>(null);
  const [inbox, setInbox] = useState<Inbox | null>(null);
  /** A sentence over the picture, in the window's own words. */
  const [notice, setNotice] = useState<string | null>(null);
  const actions = useRef({
    cancelCopy: () => {},
    closeCopy: () => {},
    show: (_path: string) => {},
    closeInbox: () => {},
  });
  /** Where the inbox's channel delivers: the effect that is live now, whichever channel the app kept. */
  const onInbox = useRef<(e: InboxEvent) => void>(() => {});

  // Which way: adb, the tunnel's video or its viewer page, and moving between them.
  useEffect(() => {
    let live = true;
    let n = 0;
    /** This webview decodes H.264. */
    let video = false;
    /** The phone has video through the tunnel; has none (an older app); or asking failed (out of reach, say). */
    let tunnelVideo: "maybe" | "no" | "failed" = "maybe";
    let busy = false;
    let watches = 0;
    /** Watches in a row that found the phone on adb. */
    let adbSeen = 0;
    let videoSince = 0;
    let quickLosses = 0;
    let restUntil = 0;
    /** The phone is attached, as last heard. */
    let here = false;
    /** The window was opened to start the desktop, and has not found the phone yet. */
    let startIt = false;
    const toAdb = (link: UsbLink, start: boolean) => {
      videoSince = Date.now();
      startIt = false;
      setRoute({
        kind: "video",
        via: "adb",
        url: link.url,
        route: link.wireless ? "Wireless debugging" : "USB",
        tier: link.wireless ? "wifi" : "cable",
        start,
        key: ++n,
        wirelessAdb: link.wireless,
      });
    };
    const toTunnelVideo = (v: TunnelVideo, start: boolean) => {
      videoSince = Date.now();
      startIt = false;
      setRoute({ kind: "video", via: "tunnel", url: v.url, route: v.route ?? "Remote", tier: tierOf(v.route), start, key: ++n, wirelessAdb: false });
    };
    const toViewer = () => setRoute((r) => (r.kind === "tunnel" ? r : { kind: "tunnel", key: ++n }));

    let tunnel = true;
    const ask = () =>
      invoke<DesktopPhone>("remote_desktop_phone", { id: phoneId })
        .then((phone) => {
          const setUpNow = phone.remote && !tunnel;
          tunnel = phone.remote;
          if (live) {
            setName(phone.name);
            setFiles(phone.remote);
            setShows(phone.shows);
            // Remote access came while this window had no way to the phone: now there is one.
            if (setUpNow && routeRef.current.kind === "away") {
              setRoute({ kind: "probing" });
              void choose(startIt, false);
            }
          }
          return phone.remote;
        })
        .catch(() => true);
    remote.current = ask();
    askAgain.current = async () => {
      if (!(await remote.current) && live) remote.current = ask();
      return remote.current;
    };

    const overAdb = async (wake: boolean): Promise<UsbLink | null> => {
      if (!video) return null;
      try {
        const adb = await invoke<OnAdb>("remote_desktop_usb", { id: phoneId, wake });
        here = adb.here;
        return adb.link;
      } catch (e) {
        logError(`remote: desktop over adb: ${String(e)}`);
        return null;
      }
    };

    // The tunnel's path as it changes, for the video's pill and bitrate.
    const tunnelEvents = new Channel<DesktopEvent>((e) => {
      if (!live || e.kind !== "path" || !e.route) return;
      const now = e.route;
      setRoute((r) =>
        r.kind === "video" && r.via === "tunnel" && r.route !== now ? { ...r, route: now, tier: tierOf(now) } : r,
      );
    });
    const overTunnel = async (): Promise<TunnelVideo | null> => {
      if (!video || tunnelVideo === "no") return null;
      try {
        const v = await invoke<TunnelVideo | null>("remote_desktop_stream", { id: phoneId, events: tunnelEvents });
        tunnelVideo = v ? "maybe" : "no";
        return v;
      } catch (e) {
        tunnelVideo = "failed";
        logError(`remote: desktop video through the tunnel: ${String(e)}`);
        return null;
      }
    };

    /** The best way there is now: adb, the tunnel's video, or the viewer page. */
    const choose = async (start: boolean, wake: boolean) => {
      const adb = await overAdb(wake);
      if (!live) return;
      if (adb) return toAdb(adb, start);
      if (!tunnel) {
        startIt ||= start;
        return setRoute({ kind: "away", why: !video ? "decoder" : here ? "asleep" : "cable" });
      }
      const there = Date.now() < restUntil ? null : await overTunnel();
      if (!live) return;
      if (there) return toTunnelVideo(there, start);
      toViewer();
    };

    const first = async () => {
      video = await canDecode();
      await remote.current;
      if (!video) logInfo("remote: this webview has no H.264 decoder for the desktop's video; using the viewer page");
      await choose(true, true);
    };

    // The stream went without the phone saying why. Still on adb — its
    // service restarted, say — it comes straight back the same way; gone from
    // it, the cable pulled, it goes through the tunnel, as video if it can.
    // Without a tunnel the phone is woken at once: Android may just have
    // closed its Linux, and nothing else will bring that back.
    lost.current = async () => {
      quickLosses = Date.now() - videoSince < QUICK_LOSS_MS ? quickLosses + 1 : 0;
      if (quickLosses >= QUICK_LOSSES) {
        logError(`remote: the desktop's video keeps dropping; ${tunnel ? "the viewer page" : "nothing"} for now`);
        quickLosses = 0;
        restUntil = Date.now() + VIDEO_REST_MS;
        if (tunnel) toViewer();
        else setRoute({ kind: "away", why: "drops" });
        return;
      }
      // Quick losses wait a little longer each time before looking again.
      if (quickLosses) await new Promise((r) => window.setTimeout(r, 500 * 2 ** (quickLosses - 1)));
      await choose(false, !tunnel);
    };

    const watch = window.setInterval(async () => {
      const r = routeRef.current;
      if (!video || busy || Date.now() < restUntil || r.kind === "probing" || (r.kind === "video" && r.via === "adb")) return;
      busy = true;
      watches += 1;
      try {
        // A phone that waits for the cable is woken now and then: with its desktop off, nothing
        // in it listens until somebody asks.
        const adb = await overAdb(r.kind === "away" && watches % WAKE_WATCHES === 0);
        adbSeen = adb ? adbSeen + 1 : 0;
        const now = routeRef.current;
        if (!live || now.kind === "probing" || (now.kind === "video" && now.via === "adb")) return;
        if (adb && adbSeen >= ADB_SETTLE_WATCHES) {
          logInfo("remote: the phone is on adb; moving the desktop to it");
          adbSeen = 0;
          toAdb(adb, startIt);
        } else if (adb) {
          // Seen once: looked at again on the next watch before moving.
        } else if (now.kind === "away") {
          // The cable came or went, and the window says which it is.
          const why = here ? "asleep" : "cable";
          if (now.why !== why) setRoute({ kind: "away", why });
        } else if (now.kind === "tunnel" && tunnelVideo !== "no" && watches % VIDEO_RETRY_WATCHES === 0) {
          // On the viewer page though the phone has video: it was out of
          // reach when asked, or the video kept dropping. Either may be over.
          const there = await overTunnel();
          if (live && there && routeRef.current.kind === "tunnel") {
            logInfo("remote: the phone's video is there now; moving the desktop to it");
            toTunnelVideo(there, false);
          }
        }
      } finally {
        busy = false;
      }
    }, WATCH_MS);

    void first();
    return () => {
      live = false;
      window.clearInterval(watch);
    };
  }, [phoneId]);

  // What crosses between this computer and the guest, whichever way: one
  // closure per window, as long as it is open.
  useEffect(() => {
    let live = true;
    const win = getCurrentWindow();
    /** This window is the one in front, which the clipboard goes by. */
    let focused = true;
    /** The desktop is showing: a drop goes onto it. */
    let showing = false;
    /** The guest's end of the clipboard: the view that has the desktop now. */
    let sink: ((msg: ToGuest) => void) | null = null;

    let noticeTimer = 0;
    const say = (text: string) => {
      window.clearTimeout(noticeTimer);
      setNotice(text);
      noticeTimer = window.setTimeout(() => live && setNotice(null), 5000);
    };

    // The clipboard, once the switch for this phone is known: nothing is
    // handed to the guest before then, in case it is off.
    const settingKey = `clipboard.${phoneId}`;
    const crlf = navigator.userAgent.includes("Windows");
    const clipboard: Promise<ClipboardShare> = (async () => {
      let on = true;
      let store: Store | null = null;
      try {
        store = await load("phone-desktop.json", { autoSave: false });
        const saved = await store.get<boolean>(settingKey);
        if (typeof saved === "boolean") on = saved;
      } catch (e) {
        logError(`remote: desktop: cannot read the clipboard setting: ${String(e)}`);
      }
      return new ClipboardShare(
        {
          read: () => readText(),
          // Windows' own convention; a Mac and Linux keep the guest's.
          write: (text) => writeText(crlf ? text.replace(/\n/g, "\r\n") : text),
          post: (msg) => sink?.(msg),
          focused: () => focused,
          say,
          save: (value) => {
            if (!store) return;
            const saving = store;
            saving
              .set(settingKey, value)
              .then(() => saving.save())
              .catch((e) => logError(`remote: desktop: cannot save the clipboard setting: ${String(e)}`));
          },
        },
        on,
      );
    })();

    // The window coming to the front is when the computer's clipboard goes
    // over: someone who copied something elsewhere is back to paste it.
    win
      .isFocused()
      .then((f) => {
        if (live) focused = f;
      })
      .catch(() => {});
    let unlistenFocus: (() => void) | null = null;
    win
      .onFocusChanged(({ payload }) => {
        focused = payload;
        if (!payload) return;
        void clipboard.then((c) => c.focus());
        // Somebody may come back from setting up remote access: what Linux sends arrives from then on.
        void askAgain.current().then(openInbox);
      })
      .then((u) => (live ? (unlistenFocus = u) : u()));

    // Files dropped on the window, onto the guest's Desktop. One copy at a
    // time; a drop during one waits its turn, and a cancel takes the waiting
    // ones with it.
    const waiting: string[][] = [];
    let copying = false;
    let copyTimer = 0;
    const copyAll = async () => {
      copying = true;
      window.clearTimeout(copyTimer);
      let total: PutReport | null = null;
      let outcome: Copy | null = null;
      while (live && waiting.length) {
        const paths = waiting.shift()!;
        setCopy({ kind: "copying", progress: null, waiting: waiting.length });
        const events = new Channel<PutProgress>((p) => {
          if (live) setCopy((c) => (c?.kind === "copying" ? { ...c, progress: p } : c));
        });
        try {
          const report = await invoke<PutReport>("remote_desktop_put", { id: phoneId, paths, events });
          total = merge(total, report);
          if (report.cancelled) waiting.length = 0;
          outcome = report.cancelled ? { kind: "stopped", report: total } : { kind: "done", report: total };
        } catch (e) {
          waiting.length = 0;
          logError(`remote: desktop: copy: ${String(e)}`);
          outcome = { kind: "failed", message: String(e) };
        }
      }
      copying = false;
      if (!live || !outcome) return;
      const last = outcome;
      setCopy(last);
      // A copy that went says so for a while; one that did not stays until closed.
      if (last.kind !== "failed") copyTimer = window.setTimeout(() => live && setCopy((c) => (c === last ? null : c)), 7000);
    };
    const dropped = async (paths: string[]) => {
      const way = await askAgain.current();
      if (showsRef.current) return say("Messages can't send pictures or other files yet.");
      if (!way) {
        return say("To copy files into Linux, first set up remote access in the Linux tab of Open Android DeX.");
      }
      waiting.push(paths);
      if (copying) setCopy((c) => (c?.kind === "copying" ? { ...c, waiting: waiting.length } : c));
      else void copyAll();
    };

    // The webview's own drag and drop, which sees the frame's rectangle too
    // and gives real paths. Only a drag that carries files covers the window.
    let unlistenDrag: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent(({ payload: d }) => {
        if (!live) return;
        if (d.type === "enter") {
          setDragging(d.paths.length > 0);
          // Before the drop, so that the window says over the files whether they can go there.
          if (d.paths.length > 0) void askAgain.current().then(openInbox);
        }
        else if (d.type === "leave") setDragging(false);
        else if (d.type === "drop") {
          setDragging(false);
          if (showing && d.paths.length > 0) void dropped(d.paths);
        }
      })
      .then((u) => (live ? (unlistenDrag = u) : u()));

    // What Linux sends: the app fetches it while this window is open, and
    // says so here.
    let inboxTimer = 0;
    onInbox.current = (e) => {
      if (!live) return;
      if (e.kind === "receiving") {
        window.clearTimeout(inboxTimer);
        setInbox({ kind: "receiving", name: e.name });
      } else {
        const { kind: _, ...got } = e;
        const card: Inbox = { kind: "received", got };
        setInbox(card);
        window.clearTimeout(inboxTimer);
        inboxTimer = window.setTimeout(() => live && setInbox((c) => (c === card ? null : c)), 12_000);
      }
    };
    const inboxEvents = new Channel<InboxEvent>((e) => onInbox.current(e));
    let inboxOpen = false;
    const openInbox = (there: boolean) => {
      if (!there || !live || inboxOpen) return;
      inboxOpen = true;
      invoke("remote_desktop_inbox", { id: phoneId, events: inboxEvents }).catch((e) =>
        logError(`remote: desktop: what Linux sends: ${String(e)}`),
      );
    };
    void remote.current.then(openInbox);

    actions.current = {
      cancelCopy: () => {
        waiting.length = 0;
        void invoke("remote_desktop_put_cancel").catch(() => {});
      },
      closeCopy: () => {
        window.clearTimeout(copyTimer);
        setCopy(null);
      },
      show: (path) => {
        invoke("remote_desktop_reveal", { path }).catch((e) => logError(`remote: desktop: show: ${String(e)}`));
      },
      closeInbox: () => {
        window.clearTimeout(inboxTimer);
        setInbox(null);
      },
    };

    setHost({
      clipboard,
      attach: (mine) => {
        sink = mine;
        return () => {
          if (sink === mine) sink = null;
        };
      },
      showing: (now) => {
        showing = now;
        if (live) setUp(now);
      },
    });

    return () => {
      live = false;
      window.clearTimeout(noticeTimer);
      window.clearTimeout(copyTimer);
      window.clearTimeout(inboxTimer);
      unlistenFocus?.();
      unlistenDrag?.();
      void clipboard.then((c) => c.dispose());
      if (copying) void invoke("remote_desktop_put_cancel").catch(() => {});
    };
  }, [phoneId]);

  let view;
  if (host && route.kind === "video") {
    view = (
      <UsbDesktop
        key={route.key}
        url={route.url}
        route={route.route}
        tier={route.tier}
        wirelessAdb={route.wirelessAdb}
        name={name}
        shows={shows}
        start={route.start}
        host={host}
        onLost={() => lost.current()}
      />
    );
  } else if (host && route.kind === "tunnel") {
    view = <DesktopWindow key={route.key} phoneId={phoneId} name={name} shows={shows} host={host} />;
  } else if (route.kind === "away" && route.why === "asleep") {
    view = <DesktopCover name={name} shows={shows} state="waiting" via="usb" />;
  } else if (route.kind === "away") {
    view = (
      <DesktopCover
        name={name}
        shows={shows}
        state="away"
        message={
          route.why === "decoder"
            ? "This computer can show Linux only through remote access. Set up remote access in the Linux tab of Open Android DeX."
            : route.why === "drops"
              ? "The picture of Linux keeps stopping. The window tries again in half a minute."
              : undefined
        }
        via="usb"
        onClose={() => void getCurrentWindow().close()}
      />
    );
  } else {
    view = <DesktopCover name={name} shows={shows} state="connecting" />;
  }

  return (
    <div className="relative h-full w-full overflow-hidden bg-[var(--bg)]">
      {view}
      {notice && <Notice text={notice} />}
      {(inbox || copy) && (
        <div className="pointer-events-none absolute bottom-4 right-4 flex max-w-[calc(100%-2rem)] flex-col items-end gap-2">
          {inbox && <InboxCard inbox={inbox} onShow={(p) => actions.current.show(p)} onClose={() => actions.current.closeInbox()} />}
          {copy && (
            <CopyCard copy={copy} name={name} onCancel={() => actions.current.cancelCopy()} onClose={() => actions.current.closeCopy()} />
          )}
        </div>
      )}
      {dragging && (
        <DropCover
          name={name}
          open={up}
          busy={copy?.kind === "copying"}
          title={shows ? "Messages can't send pictures or other files yet" : files ? undefined : "Files can't be copied into Linux yet"}
          how={shows ? "Send pictures and other files from your phone." : files ? undefined : "First set up remote access in the Linux tab of Open Android DeX."}
        />
      )}
    </div>
  );
}
