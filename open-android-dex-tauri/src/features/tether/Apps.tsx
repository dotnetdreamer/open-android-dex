import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { Icon } from "../../ui/Icon";
import { THIS_COMPUTER } from "../../lib/host";
import { Menu, MenuItem, type Tone } from "../../ui/kit";
import { ago, bytes, bytesParts, clockSeconds, duration, rate } from "./format";
import { appBlock, siteBlock, type AppDetail, type AppRow, type Mode, type NewRule, type Rule, type Through } from "./model";
import { LiveChart, Sparkline } from "./Visuals";

// ── The app's icon ─────────────────────────────────────────────────────

/** Icons by program file, for the whole window. A picture is kept; an empty answer is asked for again. */
const icons = new Map<string, string>();
const waiting = new Map<string, Promise<string | null>>();

function iconOf(path: string): Promise<string | null> {
  const known = icons.get(path);
  if (known) return Promise.resolve(known);
  let p = waiting.get(path);
  if (!p) {
    p = invoke<string | null>("net_icon", { path })
      .catch(() => null)
      .then((url) => {
        if (url) icons.set(path, url);
        waiting.delete(path);
        return url;
      });
    waiting.set(path, p);
  }
  return p;
}

/** How often a row with no icon yet asks again, and how many times: Windows may give none at first. */
const ICON_AGAIN_MS = 3000;
const ICON_TRIES = 4;

/** A colour of its own for each name, the same every time. */
function hue(name: string): number {
  let h = 0;
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) % 360;
  return h;
}

export function AppIcon({ app, large }: { app: Pick<AppRow, "name" | "path" | "key">; large?: boolean }) {
  const [url, setUrl] = useState<string | null>(app.path ? (icons.get(app.path) ?? null) : null);
  useEffect(() => {
    const path = app.path;
    if (!path) return;
    let live = true;
    let tries = 0;
    let timer = 0;
    const ask = () => {
      tries += 1;
      iconOf(path).then((u) => {
        if (!live) return;
        if (u) setUrl(u);
        else if (tries < ICON_TRIES) timer = window.setTimeout(ask, ICON_AGAIN_MS);
      });
    };
    ask();
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [app.path]);
  const cls = `net-icon ${large ? "net-icon-lg" : ""}`;
  if (url) {
    return (
      <span className={`${cls} has-img`} aria-hidden="true">
        <img src={url} alt="" draggable={false} />
      </span>
    );
  }
  if (app.key === "?") {
    return (
      <span className={`${cls} has-img`} aria-hidden="true" style={{ color: "var(--ink-2)" }}>
        <Icon name="apps" size={large ? 20 : 16} />
      </span>
    );
  }
  const h = hue(app.name);
  return (
    <span
      className={cls}
      aria-hidden="true"
      style={{ background: `linear-gradient(160deg, hsl(${h} 62% 52%), hsl(${(h + 28) % 360} 58% 38%))` }}
    >
      {app.name.trim().charAt(0).toUpperCase() || "?"}
    </span>
  );
}

// ── Blocking ───────────────────────────────────────────────────────────

export interface Blocking {
  rules: Rule[];
  block: (rule: NewRule, label: string) => void;
  unblock: (rule: Rule, label: string) => void;
}

/** The block list and its two actions, for the whole tab. */
export function useBlocking(say: (text: string, tone?: Tone, detail?: string) => void, onChange: () => void): Blocking {
  const [rules, setRules] = useState<Rule[]>([]);
  const load = useCallback(() => {
    invoke<Rule[]>("net_blocks")
      .then(setRules)
      .catch(() => {});
  }, []);
  useEffect(() => {
    load();
    const t = window.setInterval(load, 4000);
    return () => window.clearInterval(t);
  }, [load]);
  const block = useCallback(
    (rule: NewRule, label: string) => {
      invoke<[Rule, number]>("net_block", { rule })
        .then(([, cut]) => {
          say(`Blocked ${label}`, "ok", cut > 0 ? `${cut} open connection${cut === 1 ? "" : "s"} closed.` : "The block stays on for every session.");
          load();
          onChange();
        })
        .catch((e) => say(`Could not block ${label}`, "bad", String(e)));
    },
    [say, load, onChange],
  );
  const unblock = useCallback(
    (rule: Rule, label: string) => {
      invoke<boolean>("net_unblock", { id: rule.id })
        .then(() => {
          say(`${label} is allowed again`, "ok");
          load();
          onChange();
        })
        .catch((e) => say(`Could not allow ${label} again`, "bad", String(e)));
    },
    [say, load, onChange],
  );
  return { rules, block, unblock };
}

/** Open Android DeX's own row (the speed test, the app's own requests): never blocked as an app. */
const OWN = "self";

/** "Microsoft Edge" or "googlevideo.com in Microsoft Edge": what a block covers, in words. */
export function ruleLabel(r: Rule): string {
  if (r.kind === "app") return r.appName ?? r.exe ?? "An app";
  const site = r.site ?? "A website";
  return r.exe ? `${site} in ${r.appName ?? r.exe}` : site;
}

function ruleScope(r: Rule): string {
  if (r.kind === "app") return "The whole app";
  const where = r.subdomains ? `${r.site} and every address under ${r.site}` : `Only ${r.site}`;
  return r.exe ? `${where}, in ${r.appName ?? r.exe} only` : `${where}, in every app`;
}

// ── The list ───────────────────────────────────────────────────────────

/**
 * The apps on this computer that went online through the phone, the most data
 * first: each one's websites, data and live speed, with a bar for its share.
 */
export function AppsCard({
  apps,
  via,
  empty,
  mode,
  blocking,
  onOpen,
  onBlocked,
  onClear,
  perApp,
}: {
  apps: AppRow[];
  /** What the session goes out by, in the page's words: the phone only when the phone is known to be that. */
  via: Through;
  /**
   * What the card says while no app is listed (model.ts, routeWords): to
   * open a website while the relay carries this computer's apps, and why no
   * app shows up while another program's proxy does.
   */
  empty: string;
  /** The way in use: what an app that ignores the proxy setting does differs. */
  mode: Mode;
  blocking: Blocking;
  onOpen: (key: string) => void;
  onBlocked: () => void;
  onClear: () => void;
  /** This computer tells its apps apart (Windows). */
  perApp: boolean;
}) {
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  // The row shows an app's three biggest websites; the search looks at every one, which the Rust side knows.
  const [found, setFound] = useState<Set<string> | null>(null);
  useEffect(() => {
    if (!q) {
      setFound(null);
      return;
    }
    let live = true;
    const ask = () =>
      invoke<string[]>("net_search", { query: q })
        .then((keys) => {
          if (live) setFound(new Set(keys));
        })
        .catch(() => {});
    ask();
    const t = window.setInterval(ask, 2000);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [q]);
  const shown = q
    ? apps.filter(
        (a) => a.name.toLowerCase().includes(q) || a.exe.toLowerCase().includes(q) || a.top.some((t) => t.includes(q)) || found?.has(a.key),
      )
    : apps;
  const most = Math.max(1, ...apps.map((a) => a.up + a.down));
  const blockedCount = blocking.rules.length;
  // Two programs with one name (two curl.exe files): each says its folder.
  const named = new Map<string, number>();
  for (const a of apps) named.set(a.name, (named.get(a.name) ?? 0) + 1);
  const folderOf = (a: AppRow) => {
    if ((named.get(a.name) ?? 0) < 2 || !a.path) return "";
    const parts = a.path.split(/[\\/]/);
    return parts.length >= 2 ? parts[parts.length - 2] : "";
  };
  const now = Date.now();

  return (
    <section className="card" aria-labelledby="net-apps-title">
      <header className="flex flex-wrap items-center gap-2 px-4 pb-2.5 pt-3.5">
        <div className="min-w-0 flex-1">
          <h2 id="net-apps-title" className="heading">
            {perApp ? "Apps online" : "Websites reached"} {via.phone ? "through the phone" : via.online}
          </h2>
          <p className="caption mt-0.5">
            Secure websites stay private. Open Android DeX sees each website&apos;s name and the amount of data, never what is on a page.
          </p>
          <p className="caption mt-0.5">
            {mode === "phone"
              ? `An app that ignores ${THIS_COMPUTER}'s proxy setting does not go online through the phone, and does not show here.`
              : `An app that ignores ${THIS_COMPUTER}'s proxy setting still uses ${via.phone ? "the phone's network" : via.noun}, without showing here.`}
          </p>
        </div>
        <button type="button" className="btn btn-quiet btn-sm" onClick={onBlocked} aria-label={`Blocked, ${blockedCount}`}>
          <Icon name="ban" size={14} />
          Blocked
          {blockedCount > 0 && <span className="pill !h-[18px] !px-1.5 !text-[10.5px]">{blockedCount}</span>}
        </button>
      </header>
      {apps.length > 6 && (
        <div className="px-4 pb-2.5">
          <label className="relative block">
            <Icon name="search" size={14} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-[var(--ink-3)]" />
            <input
              className="field h-8 w-full pl-8 text-[12.5px]"
              placeholder="Search apps and websites"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label="Search apps and websites"
            />
          </label>
        </div>
      )}
      {apps.length === 0 ? (
        <div className="flex flex-col items-center gap-1.5 px-6 pb-7 pt-4 text-center">
          <span className="tile tile-lg mb-1.5">
            <Icon name="apps" size={18} />
          </span>
          <p className="heading">No app has gone online yet</p>
          <p className="caption max-w-[360px]">{empty}</p>
        </div>
      ) : shown.length === 0 ? (
        <p className="caption px-4 pb-5 pt-1">Nothing matches &ldquo;{query}&rdquo;.</p>
      ) : (
        <div className="rows" role="list">
          {shown.map((a) => {
            const blockedApp = appBlock(blocking.rules, a.exe);
            const total = a.up + a.down;
            const live = a.rateDown + a.rateUp;
            const [v, u] = bytesParts(total);
            const more = a.sites - a.top.length;
            return (
              <div key={a.key} role="listitem" className="net-app" data-blocked={blockedApp ? "" : undefined}>
                <button
                  type="button"
                  className="flex min-w-0 flex-1 items-center gap-3 text-left"
                  onClick={() => onOpen(a.key)}
                  aria-label={`${a.name}, ${bytes(total)}, ${a.sites} website${a.sites === 1 ? "" : "s"}. Show the websites.`}
                >
                  <AppIcon app={a} />
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-2">
                      <span className="truncate text-[13px] font-semibold text-[var(--ink-1)]">
                        {a.name}
                        {folderOf(a) && <span className="font-normal text-[var(--ink-3)]"> · {folderOf(a)}</span>}
                      </span>
                      {blockedApp && <span className="pill pill-bad !h-[18px] !px-1.5 !text-[10.5px]">Blocked</span>}
                      {!blockedApp && a.open > 0 && live > 0 && <span className="dot dot-ok dot-live !h-1.5 !w-1.5 !shadow-none" aria-hidden="true" />}
                    </span>
                    <span className="caption block truncate">
                      {a.top.length ? a.top.join(", ") : "No website yet"}
                      {more > 0 ? ` and ${more} more` : ""}
                    </span>
                    <span className="net-share">
                      <span style={{ width: `${Math.max(2, (total / most) * 100)}%` }} />
                    </span>
                  </span>
                  <Sparkline values={a.spark} />
                  <span className="w-[76px] shrink-0 text-right">
                    <span className="block font-[650] tabular-nums text-[var(--ink-1)]">
                      {v}
                      <span className="net-unit !ml-1 !text-[11px]">{u}</span>
                    </span>
                    <span className="caption block tabular-nums">{live > 0 ? rate(live) : ago(a.lastMs, now)}</span>
                  </span>
                </button>
                <Menu
                  label={`${a.name} options`}
                  trigger={({ open, toggle, ref }) => (
                    <button
                      ref={ref}
                      type="button"
                      className={`btn btn-quiet btn-sm btn-icon ${open ? "!bg-[var(--surface-2)]" : ""}`}
                      onClick={toggle}
                      aria-haspopup="menu"
                      aria-expanded={open}
                      aria-label={`More for ${a.name}`}
                    >
                      <Icon name="more" size={16} />
                    </button>
                  )}
                >
                  {(close) => (
                    <>
                      <MenuItem
                        icon="globe"
                        onSelect={() => {
                          close();
                          onOpen(a.key);
                        }}
                      >
                        Websites and connections
                      </MenuItem>
                      {a.exe && a.key !== OWN && (
                        <>
                          <div className="menu-sep" />
                          {blockedApp ? (
                            <MenuItem
                              icon="check"
                              onSelect={() => {
                                close();
                                blocking.unblock(blockedApp, a.name);
                              }}
                            >
                              Allow {a.name} again
                            </MenuItem>
                          ) : (
                            <MenuItem
                              icon="ban"
                              danger
                              onSelect={() => {
                                close();
                                blocking.block({ kind: "app", exe: a.exe, appName: a.name, subdomains: false }, a.name);
                              }}
                            >
                              Block {a.name}
                            </MenuItem>
                          )}
                        </>
                      )}
                    </>
                  )}
                </Menu>
              </div>
            );
          })}
        </div>
      )}
      {apps.length > 0 && (
        <footer className="flex items-center justify-between gap-2 px-4 py-2.5 shadow-[0_-1px_0_var(--line)]">
          <span className="caption">
            {apps.length} app{apps.length === 1 ? "" : "s"} this session
          </span>
          <button type="button" className="link muted text-[12px]" onClick={onClear}>
            Clear the list
          </button>
        </footer>
      )}
    </section>
  );
}

// ── A page over the tab ────────────────────────────────────────────────

/**
 * A page of its own over the tab, from the right: an app's websites, the
 * blocked list. Escape or the back button closes it, and focus goes back to
 * where it was.
 */
export function Sheet({
  title,
  onClose,
  children,
  head,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  head?: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    box.current?.focus({ preventScroll: true });
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !document.querySelector(".menu")) {
        e.preventDefault();
        close.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      before?.focus({ preventScroll: true });
    };
  }, []);
  return createPortal(
    <div
      className="net-sheet-scrim"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close.current();
      }}
    >
      <div ref={box} className="net-sheet" role="dialog" aria-modal="true" aria-label={title} tabIndex={-1}>
        <div className="net-sheet-head">
          <button type="button" className="btn btn-quiet btn-sm" onClick={onClose}>
            <Icon name="chevronLeft" size={15} />
            Back
          </button>
          <div className="min-w-0 flex-1">{head}</div>
        </div>
        <div className="net-sheet-body">{children}</div>
      </div>
    </div>,
    document.body,
  );
}

const OUTCOME: Record<string, { text: string; className: string }> = {
  open: { text: "Live", className: "text-[var(--ok)]" },
  done: { text: "Done", className: "text-[var(--ink-3)]" },
  failed: { text: "Failed", className: "text-[var(--warn)]" },
  blocked: { text: "Blocked", className: "text-[var(--bad)]" },
};

/** One app: the websites it reached, the data each took, its last connections, and the blocks. */
export function AppSheet({
  appKey,
  blocking,
  onClose,
}: {
  appKey: string;
  blocking: Blocking;
  onClose: () => void;
}) {
  const [detail, setDetail] = useState<AppDetail | null>(null);
  const [gone, setGone] = useState(false);
  useEffect(() => {
    let live = true;
    const load = () =>
      invoke<AppDetail | null>("net_app", { key: appKey })
        .then((d) => {
          if (!live) return;
          if (d) setDetail(d);
          else setGone(true);
        })
        .catch(() => {});
    load();
    const t = window.setInterval(load, 1000);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [appKey]);

  const app = detail?.app;
  const name = app?.name ?? "This app";
  const blockedApp = app ? appBlock(blocking.rules, app.exe) : undefined;
  const most = Math.max(1, ...(detail?.sites.map((s) => s.bytes) ?? [1]));
  const now = Date.now();

  return (
    <Sheet
      title={name}
      onClose={onClose}
      head={
        app && (
          <div className="flex items-center gap-3">
            <AppIcon app={app} large />
            <div className="min-w-0 flex-1">
              <p className="heading truncate text-[14.5px]">{app.name}</p>
              <p className="caption truncate" title={app.path ?? undefined}>
                {app.exe || `Apps ${THIS_COMPUTER} cannot tell apart`}
              </p>
            </div>
            {app.exe &&
              app.key !== OWN &&
              (blockedApp ? (
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => blocking.unblock(blockedApp, app.name)}>
                  <Icon name="check" size={14} />
                  Allow again
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  onClick={() => blocking.block({ kind: "app", exe: app.exe, appName: app.name, subdomains: false }, app.name)}
                >
                  <Icon name="ban" size={14} />
                  Block {app.name.length > 18 ? "app" : app.name}
                </button>
              ))}
          </div>
        )
      }
    >
      {gone && !detail ? (
        <p className="caption">This app is no longer on the list. The list starts again with each session.</p>
      ) : !detail ? (
        <div className="flex justify-center py-10">
          <span className="spinner spinner-lg" aria-label="Loading" />
        </div>
      ) : (
        <div className="flex flex-col gap-5">
          {blockedApp && (
            <div className="callout callout-bad">
              <Icon name="ban" size={16} />
              <span>
                {detail.app.name} is blocked. Every connection {detail.app.name} tries is refused until you press Allow again.
              </span>
            </div>
          )}
          <div className="grid grid-cols-4 gap-2">
            {[
              ["Received", bytes(detail.app.down)],
              ["Sent", bytes(detail.app.up)],
              ["Connections", String(detail.app.conns)],
              ["Websites", String(detail.app.sites)],
            ].map(([label, value]) => (
              <div key={label} className="card px-3 py-2.5">
                <p className="text-[11px] font-semibold text-[var(--ink-3)]">{label}</p>
                <p className="mt-0.5 text-[16px] font-[650] tabular-nums text-[var(--ink-1)]">{value}</p>
              </div>
            ))}
          </div>
          <div>
            <p className="section-label mb-2 flex items-center gap-3">
              The last minute
              <span className="flex items-center gap-1.5 font-normal">
                <span className="dot dot-accent !h-1.5 !w-1.5 !shadow-none" />
                Received {rate(detail.app.rateDown)}
              </span>
              <span className="flex items-center gap-1.5 font-normal">
                <span className="dot !h-1.5 !w-1.5 !bg-[#4fe0c8] !shadow-none" />
                Sent {rate(detail.app.rateUp)}
              </span>
            </p>
            <LiveChart down={detail.histDown} up={detail.histUp} empty="Quiet for the last minute" />
          </div>

          <section>
            <p className="section-label mb-1.5">Websites</p>
            {detail.sites.length === 0 ? (
              <p className="caption">No website yet.</p>
            ) : (
              <div className="card rows">
                {detail.sites.map((s) => {
                  const anyApp = siteBlock(blocking.rules, s.host);
                  const thisApp = siteBlock(blocking.rules, s.host, detail.app.exe);
                  const blocked = anyApp ?? thisApp;
                  // The whole website's name, when the Rust side knows the name for certain.
                  const parent = s.site && s.site !== s.host.toLowerCase() ? s.site : null;
                  return (
                    <div key={s.host} className="flex items-center gap-3 px-3.5 py-2">
                      <span className="tile !h-7 !w-7 !rounded-[var(--r-xs)]">
                        <Icon name={blocked ? "ban" : "globe"} size={14} className={blocked ? "text-[var(--bad)]" : ""} />
                      </span>
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-[12.5px] font-semibold text-[var(--ink-1)]" title={s.host}>
                          {s.host}
                        </p>
                        <div className="net-share !mt-1">
                          <span style={{ width: `${Math.max(2, (s.bytes / most) * 100)}%` }} />
                        </div>
                      </div>
                      <div className="w-[92px] shrink-0 text-right">
                        <p className="text-[12.5px] font-semibold tabular-nums text-[var(--ink-1)]">{bytes(s.bytes)}</p>
                        <p className="caption tabular-nums">
                          {s.conns} connection{s.conns === 1 ? "" : "s"}
                        </p>
                      </div>
                      <Menu
                        label={`${s.host} options`}
                        trigger={({ open, toggle, ref }) => (
                          <button
                            ref={ref}
                            type="button"
                            className={`btn btn-quiet btn-sm btn-icon ${open ? "!bg-[var(--surface-2)]" : ""}`}
                            onClick={toggle}
                            aria-haspopup="menu"
                            aria-expanded={open}
                            aria-label={`Block or allow ${s.host}`}
                          >
                            <Icon name="more" size={16} />
                          </button>
                        )}
                      >
                        {(close) =>
                          blocked ? (
                            <MenuItem
                              icon="check"
                              onSelect={() => {
                                close();
                                blocking.unblock(blocked, ruleLabel(blocked));
                              }}
                            >
                              Allow {ruleLabel(blocked)} again
                            </MenuItem>
                          ) : (
                            <>
                              <MenuItem
                                icon="ban"
                                onSelect={() => {
                                  close();
                                  blocking.block({ kind: "site", site: s.host, subdomains: false }, s.host);
                                }}
                              >
                                Block {s.host} in every app
                              </MenuItem>
                              {detail.app.exe && detail.app.key !== OWN && (
                                <MenuItem
                                  icon="ban"
                                  onSelect={() => {
                                    close();
                                    blocking.block(
                                      { kind: "site", site: s.host, exe: detail.app.exe, appName: detail.app.name, subdomains: false },
                                      `${s.host} in ${detail.app.name}`,
                                    );
                                  }}
                                >
                                  Block {s.host} in {detail.app.name} only
                                </MenuItem>
                              )}
                              {parent && (
                                <MenuItem
                                  icon="ban"
                                  onSelect={() => {
                                    close();
                                    blocking.block({ kind: "site", site: parent, subdomains: true }, `every address under ${parent}`);
                                  }}
                                >
                                  Block every address under {parent}
                                </MenuItem>
                              )}
                            </>
                          )
                        }
                      </Menu>
                    </div>
                  );
                })}
              </div>
            )}
          </section>

          <section>
            <p className="section-label mb-1.5">Last connections</p>
            {detail.flows.length === 0 ? (
              <p className="caption">
                {detail.app.conns > 0
                  ? `The older connections of ${detail.app.name} are no longer kept. The list keeps the newest connections of all apps together.`
                  : "No connection yet."}
              </p>
            ) : (
              <div className="card overflow-hidden">
                <table className="net-table">
                  <thead>
                    <tr>
                      <th>Time</th>
                      <th>Website</th>
                      <th>Result</th>
                      <th className="num">Data</th>
                      <th className="num">Took</th>
                    </tr>
                  </thead>
                  <tbody>
                    {detail.flows.map((f) => {
                      const o = OUTCOME[f.outcome];
                      return (
                        <tr key={f.id}>
                          <td className="tabular-nums">{clockSeconds(f.startedMs)}</td>
                          <td className="grow" title={f.secure ? `${f.host} (secure)` : `${f.method} http://${f.host}${f.path}`}>
                            <span className="inline-flex max-w-full items-center gap-1.5">
                              <Icon
                                name={f.secure ? "lock" : "globe"}
                                size={12}
                                className={f.secure ? "shrink-0 text-[var(--ok)]" : "shrink-0 text-[var(--ink-3)]"}
                              />
                              <span className="truncate">
                                {f.host}
                                {!f.secure && <span className="text-[var(--ink-3)]">{f.path}</span>}
                              </span>
                            </span>
                          </td>
                          <td className={o.className} title={f.reason ?? undefined}>
                            {o.text}
                          </td>
                          <td className="num">{bytes(f.up + f.down)}</td>
                          <td className="num">{f.outcome === "open" ? duration(now - f.startedMs) : f.tookMs < 1000 ? `${f.tookMs} ms` : duration(f.tookMs)}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            <p className="caption mt-2">
              A lock means a secure website: only the website&apos;s name and the amount of data show. Nothing here is saved, the list starts again with each session.
            </p>
          </section>
        </div>
      )}
    </Sheet>
  );
}

/** Everything blocked, and the way to allow each again. */
export function BlockedSheet({ blocking, onClose }: { blocking: Blocking; onClose: () => void }) {
  const rules = blocking.rules;
  return (
    <Sheet
      title="Blocked"
      onClose={onClose}
      head={
        <div>
          <p className="heading text-[14.5px]">Blocked apps and websites</p>
          <p className="caption">Blocks stay on for every session, until you allow the app or the website again.</p>
        </div>
      }
    >
      {rules.length === 0 ? (
        <div className="flex flex-col items-center gap-1.5 py-10 text-center">
          <span className="tile tile-lg mb-1.5">
            <Icon name="ban" size={18} />
          </span>
          <p className="heading">Nothing is blocked</p>
          <p className="caption max-w-[360px]">
            To block an app, use the ⋯ button beside the app on the Internet tab. To block a website, open the app first.
          </p>
        </div>
      ) : (
        <div className="card rows">
          {rules.map((r) => (
            <div key={r.id} className="flex items-center gap-3 px-3.5 py-2.5">
              {r.kind === "app" ? (
                <AppIcon app={{ key: r.exe ?? "?", name: r.appName ?? r.exe ?? "?", path: null }} />
              ) : (
                <span className="tile">
                  <Icon name="globe" size={16} />
                </span>
              )}
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] font-semibold text-[var(--ink-1)]">{ruleLabel(r)}</p>
                <p className="caption truncate">
                  {ruleScope(r)}
                  {r.hits > 0 ? ` · stopped ${r.hits} time${r.hits === 1 ? "" : "s"} this run` : ""}
                </p>
              </div>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => blocking.unblock(r, ruleLabel(r))}>
                Allow
              </button>
            </div>
          ))}
        </div>
      )}
      <p className="caption mt-4">
        Blocks cover the apps that follow {THIS_COMPUTER}&apos;s proxy setting, which is nearly every app. An app that ignores the proxy setting is not stopped by a block.
      </p>
    </Sheet>
  );
}
