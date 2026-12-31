import { CircleAlert, CircleCheck, Info, X } from 'lucide-react';
import {
  type CSSProperties,
  createContext,
  type ReactNode,
  use,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';

import { cx } from '../utils/cx';
import { Spinner } from './Spinner';
import styles from './Toast.module.css';

export type ToastKind = 'ok' | 'bad' | 'info';

/** Something to do about what a toast says: "Undo", "View". */
export interface ToastAction {
  label: ReactNode;
  onClick: () => void;
  /** Leaves the toast up after the action; by default the action closes it. */
  keepOpen?: boolean;
}

export interface ToastOptions {
  /** A second line under the message, quieter. */
  description?: ReactNode;
  action?: ToastAction;
  /** How long this one stays, in ms, whatever its kind. */
  duration?: number;
  /** Stays until it is closed (or updated to something that does not). */
  persistent?: boolean;
}

/** What `update` may change of a toast: anything; what is left out stays. */
export interface ToastUpdate extends ToastOptions {
  message?: ReactNode;
  kind?: ToastKind | 'loading';
}

/** What a promise's toast says while it runs and when it has settled; a function is given the result or the error. */
export interface ToastPromiseMessages<T> {
  loading: ReactNode;
  /** Nothing (null, an empty string) closes the toast without a word. */
  success: ReactNode | ((data: T) => ReactNode);
  error: ReactNode | ((error: unknown) => ReactNode);
}

interface ToastItem extends ToastOptions {
  id: number;
  kind: ToastKind | 'loading';
  message: ReactNode;
  /** Goes up with every update: its time starts again. */
  version: number;
  /** On its way out: it plays its exit, then goes. */
  leaving?: boolean;
}

/** How long a toast takes to leave (the exit in Toast.module.css is shorter). */
const LEAVE_MS = 260;

export interface ToastApi {
  /** Each of these returns the toast's id, for `update` and `dismiss`. */
  show: (message: ReactNode, kind?: ToastKind, options?: ToastOptions) => number;
  ok: (message: ReactNode, options?: ToastOptions) => number;
  error: (message: ReactNode, options?: ToastOptions) => number;
  /** Something under way: a spinner, and it stays until `update` says how it ended. */
  loading: (message: ReactNode, options?: ToastOptions) => number;
  /** Changes a toast in place: a loading one into its outcome. Its time starts again. */
  update: (id: number, changes: ToastUpdate) => void;
  dismiss: (id: number) => void;
  /**
   * A loading toast that becomes the promise's outcome. Returns the promise
   * it was given, so the caller can go on with the result.
   */
  promise: <T>(promise: Promise<T>, messages: ToastPromiseMessages<T>, options?: ToastOptions) => Promise<T>;
}

const ToastContext = createContext<ToastApi | null>(null);

/** The way to say that something happened: `const toast = useToast(); toast.ok('Saved')`. */
export function useToast(): ToastApi {
  const api = use(ToastContext);
  if (!api) throw new Error('useToast needs a <ToastProvider> above it');
  return api;
}

const ICONS: Record<ToastKind, ReactNode> = { ok: <CircleCheck />, bad: <CircleAlert />, info: <Info /> };
const TONES: Record<ToastItem['kind'], string> = { ok: 'ok', bad: 'bad', info: 'info', loading: 'neutral' };

/** Whether a message says anything: nothing to say closes a promise's toast. */
const says = (message: ReactNode): boolean =>
  message !== null && message !== undefined && message !== false && message !== '';

/** What may hold the toasts' time still. */
type Hold = 'pointer' | 'focus' | 'hidden';

/** A toast's time: how much is left, and the timer counting it while it runs. */
interface Clock {
  version: number;
  left: number;
  started: number;
  handle?: ReturnType<typeof setTimeout>;
}

export interface ToastProviderProps {
  children: ReactNode;
  closeLabel?: string;
  /** How long a toast stays, by kind, in ms. */
  duration?: Partial<Record<ToastKind, number>>;
  /** How many show at once (default 5). */
  limit?: number;
  /**
   * What happens to more than `limit`. `drop` (the default): the newest
   * push the oldest out. `queue`: the rest wait their turn, and their time
   * starts when they show.
   */
  overflow?: 'drop' | 'queue';
  /** In a queue: what stands under the toasts for those still waiting (default `+3`). */
  queuedLabel?: (count: number) => ReactNode;
  /**
   * While the pointer or the focus is on the toasts, their time stands
   * still: nothing leaves while it is being read. Off unless asked for.
   */
  pauseOnHover?: boolean;
  /** While the window is hidden (another tab), their time stands still. Off unless asked for. */
  pauseWhenHidden?: boolean;
}

/** Whether a dialog is open as a modal (where the browser cannot tell, an open one is taken as modal). */
function isModal(d: HTMLDialogElement): boolean {
  if (!d.open || !d.isConnected) return false;
  const known =
    typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('selector(:modal)');
  return known ? d.matches(':modal') : true;
}

/**
 * The modal dialog opened last of those still open, or null. A modal makes
 * everything outside it inert, toasts included: they go inside it while it
 * is open. Dialogs are watched through their `open` attribute, so any
 * `<dialog>` counts, the library's or not.
 */
function useTopModal(): HTMLDialogElement | null {
  const [top, setTop] = useState<HTMLDialogElement | null>(null);
  useEffect(() => {
    if (typeof MutationObserver === 'undefined') return;
    // oldest first: one opened from inside another (a confirm over a drawer) comes after it
    let stack: HTMLDialogElement[] = [];
    const check = () => {
      const open = Array.from(document.querySelectorAll('dialog')).filter(isModal);
      stack = [...stack.filter((d) => open.includes(d)), ...open.filter((d) => !stack.includes(d))];
      setTop(stack[stack.length - 1] ?? null);
    };
    check();
    const observer = new MutationObserver((records) => {
      // a dialog opened or closed, or one taken off the page while open
      if (records.some((r) => r.type === 'attributes') || stack.some((d) => !d.isConnected)) check();
    });
    observer.observe(document.documentElement, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['open'],
    });
    return () => observer.disconnect();
  }, []);
  return top;
}

/**
 * Holds the toasts and shows them at the lower right. The list is a manual
 * popover, so it stays above an open modal dialog (both are in the top
 * layer; the list is put on top again whenever a toast arrives). While a
 * modal is open the toasts are shown from inside it (the page behind is
 * inert: an Undo there could not be pressed or heard), in a list of the
 * same kind, and come back to the page's own list when it closes; their
 * order and time go on as they were.
 */
export function ToastProvider({
  children,
  closeLabel = 'Dismiss',
  duration,
  limit = 5,
  overflow = 'drop',
  queuedLabel = (count) => `+${count}`,
  pauseOnHover = false,
  pauseWhenHidden = false,
}: ToastProviderProps) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const next = useRef(1);
  const viewport = useRef<HTMLDivElement>(null);
  // the list inside the top modal, while one is open
  const modal = useTopModal();
  const inModal = useRef<HTMLDivElement>(null);
  // the toasts whose entrance has played: shown anew (in or out of a modal), they do not play it again
  const settled = useRef(new Set<number>());
  const clocks = useRef(new Map<number, Clock>());
  const holds = useRef<Record<Hold, boolean>>({ pointer: false, focus: false, hidden: false });

  const stop = useCallback((id: number) => {
    const clock = clocks.current.get(id);
    if (clock) clearTimeout(clock.handle);
    clocks.current.delete(id);
  }, []);

  const dismiss = useCallback(
    (id: number) => {
      stop(id);
      // it plays its exit first, then it is removed
      setItems((list) => list.map((x) => (x.id === id ? { ...x, leaving: true } : x)));
      setTimeout(() => setItems((list) => list.filter((x) => x.id !== id)), LEAVE_MS);
    },
    [stop],
  );

  /** Lets a toast's time run, unless something holds it. */
  const run = useCallback(
    (id: number) => {
      const clock = clocks.current.get(id);
      const h = holds.current;
      if (!clock || clock.handle !== undefined || h.pointer || h.focus || h.hidden) return;
      clocks.current.set(id, {
        ...clock,
        started: Date.now(),
        handle: setTimeout(() => dismiss(id), clock.left),
      });
    },
    [dismiss],
  );

  /** Holds every toast's time still, or lets go: time runs only when nothing holds it. */
  const hold = useCallback(
    (what: Hold, on: boolean) => {
      const h = holds.current;
      if (h[what] === on) return;
      const was = h.pointer || h.focus || h.hidden;
      h[what] = on;
      const is = h.pointer || h.focus || h.hidden;
      if (was === is) return;
      for (const [id, clock] of Array.from(clocks.current)) {
        if (!is) run(id);
        else if (clock.handle !== undefined) {
          // stopped where it is: what is left of its time is kept
          clearTimeout(clock.handle);
          clocks.current.set(id, {
            version: clock.version,
            left: Math.max(0, clock.left - (Date.now() - clock.started)),
            started: 0,
          });
        }
      }
    },
    [run],
  );

  const add = useCallback(
    (item: Omit<ToastItem, 'id' | 'version'>) => {
      const id = next.current++;
      const made: ToastItem = { ...item, id, version: 0 };
      setItems((list) =>
        overflow === 'queue' ? [...list, made] : [...(limit > 1 ? list.slice(1 - limit) : []), made],
      );
      return id;
    },
    [limit, overflow],
  );

  const show = useCallback(
    (message: ReactNode, kind: ToastKind = 'ok', options?: ToastOptions) =>
      add({ ...options, kind, message }),
    [add],
  );

  /**
   * Changes a toast in place. `revive`: if it was closed meanwhile it is
   * shown again (a failure must be seen), under the id's negative, which no
   * other toast has.
   */
  const change = useCallback((id: number, changes: ToastUpdate, revive = false) => {
    setItems((list) => {
      if (list.some((x) => x.id === id && !x.leaving)) {
        return list.map((x) =>
          x.id === id && !x.leaving ? { ...x, ...changes, version: x.version + 1 } : x,
        );
      }
      if (!revive || list.some((x) => x.id === -id)) return list;
      return [...list, { kind: 'info', message: null, ...changes, id: -id, version: 0 }];
    });
  }, []);

  const api = useMemo<ToastApi>(() => {
    const settle = (id: number, kind: ToastKind, message: ReactNode) => {
      if (says(message)) change(id, { kind, message }, kind === 'bad');
      else dismiss(id);
    };
    return {
      show,
      ok: (m, options) => show(m, 'ok', options),
      error: (m, options) => show(m, 'bad', options),
      loading: (message, options) => add({ ...options, kind: 'loading', message }),
      update: (id, changes) => change(id, changes),
      dismiss,
      promise: (promise, messages, options) => {
        const id = add({ ...options, kind: 'loading', message: messages.loading });
        promise.then(
          (data) =>
            settle(
              id,
              'ok',
              typeof messages.success === 'function' ? messages.success(data) : messages.success,
            ),
          (err: unknown) =>
            settle(id, 'bad', typeof messages.error === 'function' ? messages.error(err) : messages.error),
        );
        return promise;
      },
    };
  }, [show, add, change, dismiss]);

  // Those on show; in a queue, the rest wait behind them.
  const shown = overflow === 'queue' ? items.slice(0, Math.max(1, limit)) : items;
  const waiting = items.length - shown.length;

  // Every toast on show has its time, unless it is loading or meant to stay.
  // An updated toast (a new version) starts its time again.
  useEffect(() => {
    const live = new Set<number>();
    for (const it of shown) {
      if (it.leaving) continue;
      const clock = clocks.current.get(it.id);
      if (it.kind === 'loading' || it.persistent) {
        if (clock) stop(it.id);
        continue;
      }
      live.add(it.id);
      if (clock?.version === it.version) continue;
      if (clock) clearTimeout(clock.handle);
      clocks.current.set(it.id, {
        version: it.version,
        left: it.duration ?? duration?.[it.kind] ?? (it.kind === 'bad' ? 9000 : 4500),
        started: 0,
      });
      run(it.id);
    }
    for (const id of Array.from(clocks.current.keys())) if (!live.has(id)) stop(id);
    for (const id of Array.from(settled.current))
      if (!items.some((x) => x.id === id)) settled.current.delete(id);
    // a toast that had the focus took it along when it went
    const focus = document.activeElement;
    if (holds.current.focus && !viewport.current?.contains(focus) && !inModal.current?.contains(focus))
      hold('focus', false);
    if (shown.length === 0) hold('pointer', false);
  });

  // What holds the time still, where that is asked for. The pointer is
  // followed across the whole page: a toast closed under it gets no "leave"
  // of its own.
  const any = items.length > 0;
  useEffect(() => {
    if (!any || !pauseOnHover) return;
    const inside = (e: Event) =>
      e.target instanceof Node &&
      (!!viewport.current?.contains(e.target) || !!inModal.current?.contains(e.target));
    const onOver = (e: Event) => hold('pointer', inside(e));
    const onFocus = (e: Event) => hold('focus', inside(e));
    document.addEventListener('pointerover', onOver);
    document.addEventListener('focusin', onFocus);
    return () => {
      document.removeEventListener('pointerover', onOver);
      document.removeEventListener('focusin', onFocus);
      hold('pointer', false);
      hold('focus', false);
    };
  }, [any, pauseOnHover, hold]);
  useEffect(() => {
    if (!any || !pauseWhenHidden) return;
    const onVisibility = () => hold('hidden', document.hidden);
    onVisibility();
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      hold('hidden', false);
    };
  }, [any, pauseWhenHidden, hold]);

  // before the frame is drawn: a list that has just moved into a modal (or
  // back) is not left hidden for a frame
  useLayoutEffect(() => {
    // the page's list is empty while a modal holds the toasts
    for (const [el, has] of [
      [viewport.current, !modal && items.length > 0],
      [inModal.current, !!modal && items.length > 0],
    ] as const) {
      if (!el || typeof el.showPopover !== 'function') continue;
      try {
        if (el.matches(':popover-open')) el.hidePopover();
        if (has) el.showPopover();
      } catch {
        // not connected, or the browser has no popovers: the list still shows, below dialogs
      }
    }
  }, [items, modal]);

  useEffect(() => {
    const pending = clocks.current;
    return () => {
      for (const clock of pending.values()) clearTimeout(clock.handle);
      pending.clear();
    };
  }, []);

  const toasts = shown.map((it) => (
    <div
      key={it.id}
      ref={(node) => {
        // shown anew in a modal or back on the page: it is still in
        if (node && settled.current.has(it.id)) node.dataset.settled = 'true';
      }}
      data-tone={TONES[it.kind]}
      data-kind={it.kind}
      data-leaving={it.leaving || undefined}
      data-updated={it.version > 0 || undefined}
      className={cx(styles.toast, 'toast')}
      onAnimationEnd={(e) => {
        // once in, it stays still: putting the list on top again does not replay its entrance
        if (e.target === e.currentTarget && !it.leaving) {
          e.currentTarget.dataset.settled = 'true';
          settled.current.add(it.id);
        }
      }}
    >
      {/* keyed by the kind: an updated toast's glyph lands anew */}
      <span key={it.kind} className={styles.icon} aria-hidden>
        {it.kind === 'loading' ? <Spinner size={16} /> : ICONS[it.kind]}
      </span>
      {it.description ? (
        <div className={styles.content}>
          <div className={styles.message}>{it.message}</div>
          <div className={styles.description}>{it.description}</div>
        </div>
      ) : (
        <div className={styles.message}>{it.message}</div>
      )}
      {it.action ? (
        <button
          type="button"
          className={styles.action}
          onClick={() => {
            const { onClick, keepOpen } = it.action ?? {};
            onClick?.();
            if (!keepOpen) dismiss(it.id);
          }}
        >
          {it.action.label}
        </button>
      ) : null}
      <button type="button" className={styles.close} aria-label={closeLabel} onClick={() => dismiss(it.id)}>
        <X />
      </button>
    </div>
  ));
  const more = waiting > 0 ? <div className={styles.waiting}>{queuedLabel(waiting)}</div> : null;

  // In a modal, the toasts stand clear of its own footer (a drawer's or a
  // dialog's buttons sit where the toasts would): lifted above it when the
  // footer reaches the corner they come up in.
  const [lifted, setLifted] = useState<{ modal: HTMLElement | null; px: number }>({ modal: null, px: 0 });
  const lift = modal && lifted.modal === modal ? lifted.px : 0;
  useLayoutEffect(() => {
    if (!modal) return;
    const footers = modal.querySelectorAll('footer');
    const footer = footers[footers.length - 1];
    if (!footer) return;
    const measure = () => {
      const r = footer.getBoundingClientRect();
      const corner = window.innerWidth - Math.min(420, window.innerWidth - 40) - 20;
      const inCorner = r.height > 0 && r.right > corner && r.bottom > window.innerHeight - 160;
      setLifted({ modal, px: inCorner ? Math.max(0, Math.round(window.innerHeight - r.top)) : 0 });
    };
    // measured once laid out, and again as the footer or the window changes
    const frame = requestAnimationFrame(measure);
    const observer = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(measure) : null;
    observer?.observe(footer);
    window.addEventListener('resize', measure);
    return () => {
      cancelAnimationFrame(frame);
      observer?.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [modal]);

  return (
    <ToastContext value={api}>
      {children}
      {/* the page's list stays where it is, empty while a modal holds the toasts */}
      <div
        ref={viewport}
        popover="manual"
        role="status"
        aria-live="polite"
        className={cx(styles.viewport, 'toasts')}
      >
        {modal ? null : toasts}
        {modal ? null : more}
      </div>
      {modal
        ? createPortal(
            <div
              ref={inModal}
              popover="manual"
              role="status"
              aria-live="polite"
              className={cx(styles.viewport, 'toasts')}
              data-lifted={lift > 0 || undefined}
              style={lift > 0 ? ({ '--_lift': `${lift}px` } as CSSProperties) : undefined}
            >
              {toasts}
              {more}
            </div>,
            modal,
          )
        : null}
    </ToastContext>
  );
}
