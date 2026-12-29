import { useLayoutEffect, useRef, type RefObject } from "react";

/**
 * What a card turns into, seen happening: when `kind` changes, the card grows
 * or shrinks to its new height instead of jumping there with everything below
 * it, and the one thing both states have, marked data-morph, travels. The
 * button a person pressed becomes the step it started, and at the end the last
 * step becomes the button that opens what is ready.
 *
 * Nothing moves for a person who asked their computer for less motion.
 */
const MS = 360;
const EASE = "cubic-bezier(0.22, 0.8, 0.24, 1)"; // --ease-out

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
  borderRadius: string;
}

export function useMorph(card: RefObject<HTMLElement | null>, kind: string) {
  const last = useRef<{ kind: string; height: number; box: Box | null } | null>(null);

  // After every render: where things are now is where the next change starts from.
  useLayoutEffect(() => {
    const el = card.current;
    if (!el) return;
    const mark = el.querySelector<HTMLElement>("[data-morph]");
    const was = last.current;
    const now = { kind, height: el.offsetHeight, box: mark && boxIn(el, mark) };
    last.current = now;
    if (!was || was.kind === kind || matchMedia("(prefers-reduced-motion: reduce)").matches) return;

    el.animate(
      [
        { height: `${was.height}px`, overflow: "clip" },
        { height: `${now.height}px`, overflow: "clip" },
      ],
      { duration: MS, easing: EASE },
    );
    if (!mark || !was.box || !now.box || near(was.box, now.box)) return;
    const ghost = document.createElement("span");
    ghost.className = "texts-ghost";
    ghost.setAttribute("aria-hidden", "true");
    el.append(ghost);
    // It arrives, what it became is there under it, and only then it fades.
    ghost.animate([{ ...frame(was.box, 1), easing: EASE }, { ...frame(now.box, 1), offset: 0.75 }, frame(now.box, 0)], {
      duration: MS / 0.75,
    }).onfinish = () => ghost.remove();
    mark.animate([{ opacity: 0 }, { opacity: 0, offset: 0.6 }, { opacity: 1, offset: 0.75 }, { opacity: 1 }], { duration: MS / 0.75 });
  });
}

/** The same thing in the same place: another word beside it is no journey. */
function near(a: Box, b: Box): boolean {
  return Math.hypot(a.left - b.left, a.top - b.top) < 4 && Math.abs(a.width - b.width) < 4;
}

function frame(b: Box, opacity: number): Keyframe {
  return { left: `${b.left}px`, top: `${b.top}px`, width: `${b.width}px`, height: `${b.height}px`, borderRadius: b.borderRadius, opacity };
}

/** Where `mark` is in the card, whatever the page is scrolled to. */
function boxIn(card: HTMLElement, mark: HTMLElement): Box {
  const [c, m] = [card.getBoundingClientRect(), mark.getBoundingClientRect()];
  return { left: m.left - c.left, top: m.top - c.top, width: m.width, height: m.height, borderRadius: getComputedStyle(mark).borderRadius };
}
