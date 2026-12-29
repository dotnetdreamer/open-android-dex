import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import type { DeviceInfo, PhoneTexts } from "../../lib/types";
import { Icon } from "../../ui/Icon";
import { Disclosure } from "../../ui/kit";
import { PhoneSwitcher } from "../desktop/PhoneSwitcher";
import { deviceName, readyPhones } from "../desktop/model";
import {
  askingAllow,
  canBeAlone,
  download,
  duration,
  isXiaomi,
  lacking,
  leaving,
  linuxName,
  linuxStep,
  meanwhile,
  METERED,
  NEEDS_VOID,
  never,
  notOpened,
  PART,
  PARTS,
  pause,
  SILENT,
  size,
  stopped,
  TRY,
  waitsFor,
  whatGoes,
  type Act,
  type Hold,
  type Way,
} from "./model";
import { BEGUN, openMessages } from "./open";
import { useMorph } from "./useMorph";
import { usePhoneTexts } from "./usePhoneTexts";

/**
 * "Text messages in Linux", on top of the Linux tab: the phone's texts in a
 * program of its own Linux, switched on with one click
 * (src-tauri/src/phonelink, doc/phone-texts.md).
 *
 * The card is the same in every state: what it is and which phone, a word for
 * how it stands, and under that either one sentence with the button it leads
 * to, or the three steps of the way there. A problem is shown in the step it
 * happened in, with its way out as the button. It can be closed at any time:
 * the phone goes on by itself, and the card is at the right place when it is
 * opened again.
 */
export function PhoneTextsCard({
  device,
  devices,
  onChoose,
  onConnect,
  onLog,
  onPaired,
}: {
  /** The phone in use, as the title bar has it. */
  device?: DeviceInfo;
  devices: DeviceInfo[];
  onChoose: (d: DeviceInfo) => void;
  /** To the page that shows how a phone is connected. */
  onConnect: () => void;
  onLog: () => void;
  /** Messages was opened through remote access, so the phone is in this computer's list now. */
  onPaired: () => void;
}) {
  const card = useRef<HTMLElement>(null);
  const seen = useSeen(card);
  const [begun, setBegun] = useState(() => localStorage.getItem(BEGUN) ?? "");
  useEffect(() => {
    if (begun) localStorage.setItem(BEGUN, begun);
    else localStorage.removeItem(BEGUN);
  }, [begun]);
  const { view, known, turnOn, settle, again } = usePhoneTexts(device, seen, begun !== "");
  const [asking, setAsking] = useState<"off" | "update" | "remote" | "forget" | null>(null);
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState("");

  const stage = !known ? "looking" : view ? view.stage : device ? "looking" : "connect";
  const name = view?.name || (device ? deviceName(device) : "");
  // A question, or an error, belongs to the state it came up in.
  const at = `${view?.phone ?? device?.serial ?? ""} ${stage} ${view?.at ?? ""} ${view?.why ?? ""}`;
  useEffect(() => {
    setAsking(null);
    setError("");
  }, [at]);
  useMorph(card, `${stage} ${view?.at ?? ""} ${view?.why ?? ""}`);

  const serial = device?.serial;
  const open = useCallback(
    async (remote = false) => {
      if (!serial) return;
      setOpening(true);
      setError("");
      setAsking(null);
      try {
        const how = await openMessages(serial, remote);
        if (how === "ask") return setAsking("remote");
        if (how === "paired") onPaired();
      } catch (e) {
        setError(notOpened(String(e)));
      } finally {
        setOpening(false);
      }
    },
    [serial, onPaired],
  );

  // Whoever switches this on wants to see their messages, and the card says that Messages
  // opens at the end. It opens at the first look at the card from then on: a window that
  // comes up over some other work, a quarter of an hour later, is nobody's wish. Whoever is
  // at other work by then hears of it by this window's button in the taskbar.
  const phone = view?.phone ?? "";
  // Linux that is closed is opened by that as well.
  const due = stage === "on" && (!view?.why || view.why === "closed") && begun === phone;
  useEffect(() => {
    if (due && !(seen && document.hasFocus())) getCurrentWindow().requestUserAttention(UserAttentionType.Informational).catch(() => {});
  }, [due]);
  useEffect(() => {
    if (!due || !seen) return;
    const show = () => {
      setBegun("");
      void open();
    };
    if (document.hasFocus()) return show();
    window.addEventListener("focus", show);
    return () => window.removeEventListener("focus", show);
  }, [due, seen, open]);

  const act = useCallback(
    (what: Act) => {
      // What "Turn off" deletes is said before, also where the setup has stopped.
      if (what === "off" && stage === "stuck" && asking !== "off") return setAsking("off");
      setAsking(null);
      switch (what) {
        case "on":
        case "closeLinux":
        case "replace":
        case "mobile":
          setBegun(stage !== "on" ? phone : "");
          return turnOn({ closeLinux: what === "closeLinux", replace: what === "replace", mobile: what === "mobile" });
        case "off":
          setBegun("");
          return settle("phonelink_off", phone);
        case "look":
          return again();
        case "leave":
          return settle("phonelink_dismiss", phone);
        case "forget":
          return settle("phonelink_forget", phone);
        case "connect":
          return onConnect();
        case "log":
          return onLog();
      }
    },
    [turnOn, settle, again, onConnect, onLog, stage, phone, asking],
  );

  const held = stage === "on" && view ? pause(view) : null;
  /** Its maker has a switch without which the phone needs this computer after each restart. */
  const locked = stage === "on" && !held && !!view?.refused && isXiaomi(device) && canBeAlone(device);
  const pill = pillOf(stage, view, held);
  // Said once: by the switch when there is a choice, else as plain text.
  const choice = !!device && readyPhones(devices).length > 1;

  return (
    <article ref={card} className="card px-4 pb-4 pt-3.5" aria-labelledby="texts-title">
      <div className="flex items-start gap-3">
        <span className={`tile tile-lg ${stage === "on" && !held ? "tile-ok" : stage === "working" ? "tile-accent" : ""}`}>
          <Icon name="message" size={20} />
        </span>
        <div className="min-w-0 flex-1 pt-0.5">
          <div className="flex min-h-[22px] items-center gap-2">
            <h2 id="texts-title" className="heading truncate text-[14px]">
              Text messages in Linux
            </h2>
            {pill && <Pill {...pill} />}
          </div>
          <div className="caption mt-0.5 flex min-w-0 items-center gap-1">
            {stage === "connect" ? (
              askingAllow(devices) ? "Your phone has a question for you" : "No phone connected"
            ) : (
              <>
                {stage === "working" && <span className="shrink-0">Setting up on</span>}
                {choice ? <PhoneSwitcher devices={devices} current={device} onChoose={onChoose} inline /> : <span className="truncate">{name}</span>}
              </>
            )}
          </div>
        </div>
      </div>

      {view && (stage === "working" || stage === "stuck") ? (
        <>
          <Steps v={view} canAct={!!device} act={act} />
          {(stage === "working" || asking === "off") && (
            <Column>
              {asking === "off" ? (
                <Ask
                  text={view.hasLinux ? turnOff(view) : "Stop the setup? Your phone deletes the downloaded part of Linux."}
                  yes={{ act: "off", label: view.hasLinux ? "Turn off" : "Stop" }}
                  no={stage === "working" ? "Go on" : "Cancel"}
                  act={act}
                  onNo={() => setAsking(null)}
                />
              ) : (
                <div className="mt-2.5 flex items-center gap-3">
                  <p className="caption min-w-0 flex-1">{meanwhile(view, begun === phone)}</p>
                  {waitsFor(view)?.alone && (
                    <button className="btn btn-quiet btn-sm" onClick={() => act("on")} disabled={!device}>
                      Try now
                    </button>
                  )}
                  <button className="btn btn-quiet btn-sm" onClick={() => (view.at === "app" ? act("off") : setAsking("off"))}>
                    Stop
                  </button>
                </div>
              )}
            </Column>
          )}
        </>
      ) : (
        <Column>
          {stage === "connect" && (
            <Say text={`${WHAT} ${askingAllow(devices) ? "Unlock your phone and tap Allow first." : "Connect your phone to start."}`}>
              <button className="btn btn-secondary btn-sm" onClick={() => act("connect")} data-morph>
                <Icon name="cable" size={14} />
                {askingAllow(devices) ? "Show me how" : "Connect a phone"}
              </button>
            </Say>
          )}

          {stage === "looking" && (
            <Say text={WHAT}>
              <span className="caption flex h-7 items-center gap-2.5">
                <span className="spinner" aria-hidden="true" />
                Looking at your phone
              </span>
            </Say>
          )}

          {stage === "silent" && (
            <Say text={`${SILENT.title}. ${SILENT.text}`}>
              {SILENT.main && <Button way={SILENT.main} alone act={act} disabled={!device} />}
              {SILENT.other && <Button way={SILENT.other} act={act} />}
            </Say>
          )}

          {stage === "off" && (
            <Say text={`${WHAT} One click sets everything up on your phone.`}>
              <button className="btn btn-primary btn-sm" onClick={() => act("on")} data-morph>
                Turn on
              </button>
              <Hint v={view} />
              {view?.linuxUnknown && <p className="caption basis-full">{NEEDS_VOID}</p>}
            </Say>
          )}

          {stage === "cannot" && view && <Say text={never(view)} />}

          {stage === "otherLinux" && view && (
            <>
              <Say
                text={`${view.distro ? linuxName(view.distro) : "Another Linux"} is on this phone and stays unchanged. Text messages need Void Linux.`}
              />
              <Disclosure title="How to change to Void Linux" className="mt-3">
                <p className="caption">
                  On the phone's desktop, open the menu of the <span className="ui-path">Linux</span> tile and choose{" "}
                  <span className="ui-path">Uninstall Linux</span>. {linuxName(view.distro)} is then deleted with all files. After the uninstall,
                  click <span className="ui-path">Turn on</span> here.
                </p>
              </Disclosure>
            </>
          )}

          {stage === "leaving" && (
            <Say text={leaving(view)}>
              <span className="caption flex h-7 items-center gap-2.5" data-morph>
                <span className="spinner" aria-hidden="true" />
                Turning off
              </span>
            </Say>
          )}

          {stage === "away" &&
            view &&
            (asking === "forget" ? (
              <Ask
                text={`Forget ${view.name}? Nothing changes on ${view.name}.`}
                yes={{ act: "forget", label: "Forget" }}
                no="Keep"
                act={act}
                onNo={() => setAsking(null)}
              />
            ) : (
              <Say text={awayText(view)}>
                <button className="btn btn-secondary btn-sm" onClick={() => act("connect")} data-morph>
                  <Icon name="cable" size={14} />
                  Connect your phone
                </button>
                {/* Sold, or set back to how it was new: then it never comes back. */}
                <button className="btn btn-quiet btn-sm" onClick={() => setAsking("forget")}>
                  Forget this phone
                </button>
              </Say>
            ))}

          {stage === "on" && view && (
            <>
              {held && !held.busy ? (
                <div className="callout callout-warn mt-1">
                  <Icon name="alert" size={16} />
                  <p>
                    <span className="font-semibold">{held.title}.</span> {held.text}
                  </p>
                </div>
              ) : (
                <p className="body">
                  {held
                    ? held.text
                    : view.sims === 0
                      ? "There is no SIM card in this phone. You can read text messages. To send a text message, put a SIM card into the phone."
                      : !view.linuxUp
                        ? "Your text messages are in Linux on your phone."
                        : view.alone
                          ? "New text messages arrive in Linux on your phone, even when this computer is off."
                          : "New text messages arrive in Linux on your phone while your phone is connected to this computer and Open Android DeX is open."}
                </p>
              )}
              {view.noAutostart && !held && (
                <p className="caption mt-2">
                  After a restart, your phone starts text messages in Linux only with Autostart on. On your phone, open{" "}
                  <span className="ui-path">Settings</span>, <span className="ui-path">Apps</span>, <span className="ui-path">Manage apps</span> and{" "}
                  <span className="ui-path">Open Android DeX</span>, then switch on <span className="ui-path">Autostart</span>.
                </p>
              )}
              {locked && (
                <p className="caption mt-2">
                  Your phone can start text messages in Linux without this computer. On your phone, open{" "}
                  <span className="ui-path">Developer options</span> and switch on{" "}
                  <span className="ui-path">USB debugging (Security settings)</span>. Then click <span className="ui-path">Try again</span>.
                </p>
              )}
              {asking === "off" ? (
                <Ask
                  text={turnOff(view)}
                  yes={{ act: "off", label: "Turn off" }}
                  no="Cancel"
                  act={act}
                  onNo={() => setAsking(null)}
                />
              ) : asking === "update" ? (
                <Ask
                  text="Linux on your phone closes for the update. Save your work in Linux first."
                  yes={{ act: "closeLinux", label: "Close Linux and update" }}
                  no="Not now"
                  act={act}
                  onNo={() => setAsking(null)}
                />
              ) : asking === "remote" ? (
                <Ask
                  text="This computer can show Messages only through remote access to your phone. Turn on remote access?"
                  yes="Turn on"
                  no="Not now"
                  onYes={() => void open(true)}
                  onNo={() => setAsking(null)}
                />
              ) : (
                <div className="mt-3.5 flex flex-wrap items-center gap-2">
                  {held?.main && <Button way={held.main} primary act={act} disabled={!device} />}
                  <button
                    className={`btn btn-sm ${held && !held.busy && !held.opens ? "btn-secondary" : "btn-primary"}`}
                    onClick={() => void open()}
                    disabled={opening || !device}
                    title={view.small ? "Messages in a window on this computer" : "Your phone's Linux desktop in a window, with Messages in front"}
                    data-morph={held?.main ? undefined : true}
                  >
                    {opening ? (
                      <span className="spinner !h-3.5 !w-3.5 !border-[1.5px] !border-white/30 !border-t-white" aria-hidden="true" />
                    ) : (
                      <Icon name="message" size={14} />
                    )}
                    {opening ? "Opening" : "Open Messages"}
                  </button>
                  {locked && <Button way={TRY} act={act} disabled={!device} />}
                  {held?.other ? (
                    <Button way={held.other} act={act} />
                  ) : (
                    <button className="btn btn-quiet btn-sm" onClick={() => setAsking("off")} disabled={!device}>
                      Turn off
                    </button>
                  )}
                  {view.update && !held && (
                    <>
                      <span className="flex-1" />
                      <button
                        className="btn btn-quiet btn-sm"
                        // Nothing but Messages is open in a Linux without a desktop, and Messages keeps what is being written.
                        onClick={() => (view.linuxUp && !view.small ? setAsking("update") : act("on"))}
                        title="This computer has a newer app for your phone"
                      >
                        <Icon name="download" size={14} />
                        Update the phone app
                      </button>
                    </>
                  )}
                </div>
              )}
              {error && <p className="caption mt-2.5 text-[var(--bad)]">{error}</p>}
            </>
          )}

          {(stage === "looking" || stage === "off" || stage === "on") && (
            <Disclosure title="What works and what doesn't" className="mt-3.5">
              <Limits alone={stage === "on" && view ? view.alone : canBeAlone(device)} />
            </Disclosure>
          )}
        </Column>
      )}
    </article>
  );
}

type Shown = PhoneTexts["stage"] | "connect";

const WHAT = "Read and answer your phone's text messages in a window on this computer. Messages runs in Linux on your phone.";

function turnOff(v: PhoneTexts): string {
  return `Turn off text messages in Linux? ${whatGoes(v)}`;
}

interface PillWords {
  text: string;
  tone: "" | "ok" | "warn" | "accent";
  busy?: boolean;
}

/** How it stands, in a word or two beside the title. */
function pillOf(stage: Shown, v: PhoneTexts | null, held: ReturnType<typeof pause>): PillWords | null {
  switch (stage) {
    case "working": {
      const waits = v && waitsFor(v);
      return waits ? { text: waits.pill, tone: "warn" } : { text: "Setting up", tone: "accent" };
    }
    case "stuck":
      return { text: "Not finished", tone: "warn" };
    case "silent":
      return { text: "No answer", tone: "warn" };
    case "leaving": {
      const waits = v && waitsFor(v);
      return waits ? { text: waits.pill, tone: "warn" } : null;
    }
    case "on":
      return held ? { text: held.pill, tone: held.busy ? "accent" : "warn", busy: held.busy } : { text: "On", tone: "ok" };
    case "away":
      return { text: "Not connected", tone: "" };
    case "cannot":
    case "otherLinux":
      return { text: "Not on this phone", tone: "" };
    default:
      return null;
  }
}

function Pill({ text, tone, busy }: PillWords) {
  return (
    <span className={`pill ${tone ? `pill-${tone}` : ""}`}>
      {busy ? (
        <span className="spinner !h-2.5 !w-2.5 !border-[1.5px]" aria-hidden="true" />
      ) : (
        <span className={`dot ${tone ? `dot-${tone}` : ""} !h-1.5 !w-1.5 !shadow-none`} aria-hidden="true" />
      )}
      {text}
    </span>
  );
}

/** The card's text, in line with its title: past the tile and the gap beside it. */
function Column({ children }: { children: ReactNode }) {
  return <div className="mt-2 pl-[calc(40px+0.75rem)]">{children}</div>;
}

function Say({ text, children }: { text: string; children?: ReactNode }) {
  return (
    <>
      <p className="body">{text}</p>
      {children && <div className="mt-3.5 flex flex-wrap items-center gap-x-3 gap-y-2">{children}</div>}
    </>
  );
}

function Button({
  way,
  primary,
  alone,
  act,
  disabled,
}: {
  way: Way;
  primary?: boolean;
  /** The only one in its row. */
  alone?: boolean;
  act: (what: Act) => void;
  disabled?: boolean;
}) {
  const look = way.act === "replace" ? "btn-danger" : primary ? "btn-primary" : alone ? "btn-secondary" : "btn-quiet";
  return (
    <button className={`btn btn-sm ${look}`} onClick={() => act(way.act)} disabled={disabled} data-morph={primary ? true : undefined}>
      {way.label}
    </button>
  );
}

/** What the click will take, as far as it is known before it. */
function Hint({ v }: { v: PhoneTexts | null }) {
  if (v && lacking(v)) {
    return <p className="caption min-w-0 flex-1 !text-[var(--warn)]">Your phone needs {size(lacking(v))} more free space.</p>;
  }
  if (v?.metered && !v.hasLinux) {
    return (
      <p className="caption min-w-0 flex-1 !text-[var(--warn)]">
        {METERED} Connect your phone to your Wi‑Fi first, because the setup downloads {download(v)}.
      </p>
    );
  }
  return (
    <p className="caption min-w-0 flex-1">
      {v?.hasLinux ? "Linux is already on this phone, so the setup is quick." : `The first setup takes ${duration(v)}. Your phone downloads ${download(v)}.`}
    </p>
  );
}

/**
 * A yes or no in the card itself, as "Forget this phone" is asked further down
 * the tab. Red where something ends with a yes; `onYes` for one that begins something.
 */
function Ask({
  text,
  yes,
  no,
  act,
  onYes,
  onNo,
}: { text: string; no: string; onNo: () => void } & (
  | { yes: Way; act: (what: Act) => void; onYes?: undefined }
  | { yes: string; act?: undefined; onYes: () => void }
)) {
  return (
    <div
      className={`fade-in mt-3.5 flex flex-wrap items-center gap-2.5 rounded-[var(--r-md)] px-3 py-2.5 ${
        onYes
          ? "bg-[var(--accent-soft)] shadow-[inset_0_0_0_1px_var(--accent-line)]"
          : "bg-[rgba(255,107,107,0.06)] shadow-[inset_0_0_0_1px_rgba(255,107,107,0.18)]"
      }`}
    >
      <p className="body min-w-[200px] flex-1">{text}</p>
      <button className={`btn btn-sm ${onYes ? "btn-primary" : "btn-danger"}`} onClick={onYes ?? (() => act(yes.act))}>
        {onYes ? yes : yes.label}
      </button>
      <button className="btn btn-quiet btn-sm" onClick={onNo} autoFocus>
        {no}
      </button>
    </div>
  );
}

/** The way there: the app, Linux, the texts. A problem stands in the step it came up in. */
function Steps({ v, canAct, act }: { v: PhoneTexts; canAct: boolean; act: (what: Act) => void }) {
  const at = PARTS.indexOf(v.at ?? "app");
  const waits = waitsFor(v);
  // Without a hand on the phone these do not go on.
  const asksForYou = !!waits && !waits.alone;
  return (
    <ol className="steps steps-threaded texts-steps mt-2.5">
      {PARTS.map((part, i) => {
        const state = i < at ? "done" : i > at ? "todo" : v.stage === "stuck" ? "stuck" : "active";
        const words = PART[part];
        const hold = state === "stuck" ? stopped(v) : null;
        const bar = state === "active" && part === "linux";
        return (
          <li key={part} className="step" data-state={state}>
            <span
              className={`step-marker ${state === "active" && !asksForYou ? "orbit" : ""}`}
              data-morph={state === "active" || state === "stuck" ? true : undefined}
            >
              {state === "done" ? <Icon name="check" size={13} strokeWidth={2.4} /> : state === "stuck" ? "!" : i + 1}
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex items-baseline gap-3">
                <p className={`step-title min-w-0 flex-1 ${state === "todo" ? "!text-[var(--ink-3)]" : ""}`}>
                  {hold ? hold.title : state === "done" ? words.done : state === "active" ? words.doing : words.todo}
                </p>
                {bar && <span className="text-[12.5px] font-semibold tabular-nums text-[var(--ink-2)]">{v.pct}%</span>}
              </div>
              {bar && (
                <div
                  className="keep-bar mt-2 mb-1.5"
                  role="progressbar"
                  aria-label={words.doing}
                  aria-valuenow={v.pct}
                  aria-valuemin={0}
                  aria-valuemax={100}
                >
                  <span style={{ width: `${v.pct}%` }} />
                </div>
              )}
              {state === "active" &&
                (asksForYou ? (
                  <>
                    <div className="callout callout-warn mt-2">
                      <Icon name={v.why === "gone" ? "cable" : v.why === "wifi" || v.why === "mobile" ? "wifi" : "phone"} size={16} />
                      <p>{waits.text}</p>
                    </div>
                    {waits.main && (
                      <div className="mb-1 mt-2.5">
                        <Button way={waits.main} alone act={act} disabled={!canAct} />
                      </div>
                    )}
                  </>
                ) : (
                  <p className={`step-detail ${waits ? "!text-[var(--warn)]" : ""}`}>
                    {waits?.text ?? (part === "linux" ? linuxStep(v) : part === "app" ? "The app runs Linux on your phone" : "Only a moment more")}
                  </p>
                ))}
              {hold && <WayOut hold={hold} canAct={canAct} act={act} />}
            </div>
          </li>
        );
      })}
    </ol>
  );
}

/** What to do about a problem, and the button that does it. */
function WayOut({ hold, canAct, act }: { hold: Hold; canAct: boolean; act: (what: Act) => void }) {
  return (
    <>
      <p className="body mt-0.5">{hold.text}</p>
      <div className="mt-3 flex flex-wrap items-center gap-2 pb-1">
        {hold.main && <Button way={hold.main} primary act={act} disabled={!canAct} />}
        {hold.other && <Button way={hold.other} act={act} alone={!hold.main} />}
      </div>
    </>
  );
}

function awayText(v: PhoneTexts): string {
  if (v.at === "texts") {
    return v.alone
      ? "New text messages still arrive in Linux on your phone. Connect your phone to open Messages here."
      : "Connect your phone to get new text messages in Linux and to open Messages here.";
  }
  return v.why
    ? "The setup has stopped. Connect your phone again to go on."
    : "Your phone goes on with the setup without this computer. Connect your phone to see the progress.";
}

/** Said before anybody is disappointed by it. */
function Limits({ alone }: { /** The phone goes on without this computer; Android 10 and older never do. */ alone: boolean }) {
  return (
    <ul className="caption flex list-disc flex-col gap-1.5 pl-4">
      <li>Your text messages stay on your phone. This computer shows a picture of Messages and keeps no text message</li>
      <li>Chats in WhatsApp, iMessage or RCS are not text messages. Messages can't show chats</li>
      <li>You can read a group's text messages, but you answer a group on your phone. Messages can't send pictures yet</li>
      <li>
        {alone
          ? "After your phone restarts, unlock your phone once and connect your phone to Wi‑Fi or to this computer. New text messages then arrive in Linux again"
          : "New text messages arrive in Linux while your phone is connected to this computer and Open Android DeX is open"}
      </li>
      <li>
        Every program in Linux on your phone can read and send your text messages. The same is true for everybody you let into Linux by remote
        access
      </li>
    </ul>
  );
}

/** How often the card looks whether its window is still on the screen. */
const WINDOW_MS = 2000;

/**
 * Whether the card is in sight: scrolled to, in a window that is on the screen.
 * On Windows nothing tells a page that its window was made small or put away
 * beside the clock. Taken for seen, the phone would be asked every few seconds
 * for as long as this app runs, so the window itself is asked.
 */
function useSeen(card: React.RefObject<HTMLElement | null>): boolean {
  const [near, setNear] = useState(true);
  const [shown, setShown] = useState(document.visibilityState === "visible");
  useEffect(() => {
    const win = getCurrentWindow();
    let live = true;
    const look = () => {
      Promise.all([win.isVisible(), win.isMinimized()])
        .then(([open, small]) => live && setShown(open !== false && !small && document.visibilityState === "visible"))
        .catch(() => {});
    };
    look();
    const clock = window.setInterval(look, WINDOW_MS);
    window.addEventListener("focus", look);
    document.addEventListener("visibilitychange", look);
    const watch = new IntersectionObserver(([e]) => setNear(e.isIntersecting));
    if (card.current) watch.observe(card.current);
    return () => {
      live = false;
      window.clearInterval(clock);
      window.removeEventListener("focus", look);
      document.removeEventListener("visibilitychange", look);
      watch.disconnect();
    };
  }, [card]);
  return near && shown;
}
