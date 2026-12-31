import clsx from 'clsx';
import { Check, CircleAlert, CircleCheck, Copy, LoaderCircle, X } from 'lucide-react';
import { Slot, Tooltip, VisuallyHidden as Hidden } from 'radix-ui';
import {
  type ComponentPropsWithRef,
  type FormEventHandler,
  type ReactNode,
  createContext,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';

import type { Json } from '@/lib/schema';
import './common.css';

export const TooltipProvider = Tooltip.Provider;
export const VisuallyHidden = Hidden.Root;

type ButtonProps = ComponentPropsWithRef<'button'> & {
  asChild?: boolean;
  icon?: ReactNode;
  loading?: boolean;
  size?: 'sm' | 'md';
  variant?: 'primary' | 'secondary' | 'danger' | 'ghost';
};

export function Button({
  asChild,
  icon,
  loading,
  size = 'md',
  variant = 'secondary',
  type = 'button',
  disabled,
  className,
  children,
  ...rest
}: ButtonProps) {
  const classes = clsx('ash-button', 'ash-button-' + variant, size === 'sm' && 'ash-button-sm', className);
  if (asChild)
    return (
      <Slot.Root className={classes} {...rest}>
        {children}
      </Slot.Root>
    );
  return (
    <button {...rest} className={classes} type={type} disabled={disabled || loading} aria-busy={loading || undefined}>
      {loading ? <LoaderCircle className="ash-spin" aria-hidden /> : icon}
      {children}
    </button>
  );
}

export function IconButton({ label, className, variant = 'ghost', ...props }: ButtonProps & { label: string }) {
  return (
    <Button variant={variant} title={label} aria-label={label} className={clsx('ash-icon', className)} {...props} />
  );
}

type Tone = 'accent' | 'neutral' | 'ok' | 'bad' | 'warn';
type Block = ComponentPropsWithRef<'div'>;

export function Badge({ tone = 'neutral', dot, children }: { tone?: Tone; dot?: boolean; children: ReactNode }) {
  return (
    <span className={clsx('ash-badge', dot && 'ash-dot')} data-tone={tone}>
      {children}
    </span>
  );
}

export function Callout({ tone = 'neutral', className, ...props }: Block & { tone?: Tone }) {
  return <div className={clsx('ash-callout', className)} data-tone={tone} {...props} />;
}

export function Card({ padding, className, ...props }: Block & { padding?: 'none' }) {
  return <div className={clsx('ash-card', padding !== 'none' && 'ash-padded', className)} {...props} />;
}

export function CardBody({ className, ...props }: Block) {
  return <div className={clsx('ash-card-body', className)} {...props} />;
}

export function Well({ className, ...props }: Block) {
  return <div className={clsx('ash-well', className)} {...props} />;
}

export function Muted({ children, faint }: { children: ReactNode; faint?: boolean }) {
  return <span className={faint ? 'ash-faint' : 'ash-muted'}>{children}</span>;
}

export function Loading({ label }: { label: string }) {
  return (
    <div className="ash-loading" role="status">
      <LoaderCircle className="ash-spin" aria-hidden />
      {label}
    </div>
  );
}

export function EmptyState({
  title,
  icon,
  size,
  actions,
  children,
}: {
  title: ReactNode;
  icon?: ReactNode;
  size?: 'sm' | 'md';
  actions?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className={clsx('ash-empty', size === 'sm' && 'ash-empty-sm')}>
      {icon && <span aria-hidden>{icon}</span>}
      <strong>{title}</strong>
      {children && <div>{children}</div>}
      {actions}
    </div>
  );
}

interface Property {
  key?: string;
  label: ReactNode;
  value: ReactNode;
  span?: 'full';
}

export function PropertyList({
  items,
  columns,
  emptyText,
  layout,
}: {
  items: Property[];
  columns: 1 | 'auto';
  emptyText: string;
  layout?: 'table';
}) {
  return (
    <dl className="ash-properties" data-columns={columns} data-layout={layout}>
      {items.map(({ key, label, value, span }, index) => (
        <div key={key ?? index} data-span={span}>
          <dt>{label}</dt>
          <dd>{value ?? emptyText}</dd>
        </div>
      ))}
    </dl>
  );
}

export function formatBytes(bytes: number): string {
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'];
  let unit = 0;
  while (bytes >= 1024 && unit < units.length - 1) {
    bytes /= 1024;
    unit++;
  }
  return [Number(bytes.toFixed(1)), units[unit]].join(' ');
}

type CopyProps = { text: string; copyLabel: string; copiedLabel: string };

function CopyButton({ text, copyLabel, copiedLabel }: CopyProps) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1800);
    return () => clearTimeout(timer);
  }, [copied]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      // Sandboxed browsers can forbid clipboard access. Offer the full text for manual copying.
      window.prompt(copyLabel, text);
    }
  };
  return (
    <IconButton
      size="sm"
      label={copied ? copiedLabel : copyLabel}
      icon={copied ? <Check aria-hidden /> : <Copy aria-hidden />}
      onClick={() => void copy()}
    />
  );
}

export function CopyText({ truncate, ...props }: CopyProps & { truncate?: 'middle' }) {
  const { text } = props;
  const short = truncate === 'middle' && text.length > 22 ? text.slice(0, 10) + '…' + text.slice(-8) : text;
  return (
    <span className="ash-copy">
      <span title={text}>{short}</span>
      <CopyButton {...props} />
    </span>
  );
}

function JsonValue({ value, depth }: { value: Json; depth: number }) {
  if (value === null || typeof value !== 'object') return <code>{JSON.stringify(value)}</code>;
  const entries = Object.entries(value);
  const [left, right] = Array.isArray(value) ? ['[', ']'] : ['{', '}'];
  if (!entries.length)
    return (
      <code>
        {left}
        {right}
      </code>
    );
  return (
    <details open={depth > 0}>
      <summary>
        {left} {entries.length} {right}
      </summary>
      <dl>
        {entries.map(([name, part]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>
              <JsonValue value={part} depth={depth - 1} />
            </dd>
          </div>
        ))}
      </dl>
    </details>
  );
}

export function JsonView({
  value,
  title,
  label,
  copyLabel,
  copiedLabel,
  toolbar = true,
  expandDepth = 3,
  variant,
}: {
  value: Json;
  title?: string;
  label: string;
  copyLabel?: string;
  copiedLabel?: string;
  toolbar?: boolean;
  expandDepth?: number;
  variant?: 'bare';
}) {
  return (
    <section className="ash-json" aria-label={label} data-variant={variant}>
      {toolbar && (
        <header>
          <strong>{title ?? label}</strong>
          {copyLabel && copiedLabel && (
            <CopyButton text={JSON.stringify(value, null, 2)} copyLabel={copyLabel} copiedLabel={copiedLabel} />
          )}
        </header>
      )}
      <JsonValue value={value} depth={expandDepth} />
    </section>
  );
}

// Keep the content until the browser has finished closing the dialog, then drop its form state.
export function useLingering<T>(value: T | null): T | null {
  const [last, setLast] = useState(value);
  useEffect(() => {
    if (value !== null) {
      setLast(value);
      return;
    }
    const timer = window.setTimeout(() => setLast(null), 160);
    return () => clearTimeout(timer);
  }, [value]);
  return value ?? last;
}

interface DialogProps {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  description?: ReactNode;
  closeLabel: string;
  children: ReactNode;
  size?: 'sm' | 'md' | 'lg';
  onSubmit?: FormEventHandler<HTMLFormElement>;
  footerNote?: ReactNode;
  footer?: ReactNode;
}

function Modal({
  open,
  onClose,
  title,
  description,
  closeLabel,
  children,
  onSubmit,
  footerNote,
  footer,
  size = 'md',
  drawer,
}: DialogProps & { drawer?: boolean }) {
  const element = useRef<HTMLDialogElement>(null);
  const heading = useId();
  const subtitle = useId();
  useLayoutEffect(() => {
    const dialog = element.current!;
    if (open) dialog.showModal();
    return () => dialog.close();
  }, [open]);
  const content = (
    <>
      <header className="ash-modal-heading">
        <div>
          <h2 id={heading}>{title}</h2>
          {description && <p id={subtitle}>{description}</p>}
        </div>
        <IconButton icon={<X />} label={closeLabel} onClick={onClose} />
      </header>
      <div className="ash-modal-body">{children}</div>
      {(footer || footerNote) && (
        <footer className="ash-modal-actions">
          {footerNote && <span>{footerNote}</span>}
          {footer}
        </footer>
      )}
    </>
  );
  return (
    <dialog
      ref={element}
      aria-labelledby={heading}
      aria-describedby={description ? subtitle : undefined}
      className={clsx('ash-modal', drawer && 'ash-drawer')}
      data-size={size}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      {onSubmit ? (
        <form className="ash-modal-content" onSubmit={onSubmit}>
          {content}
        </form>
      ) : (
        <div className="ash-modal-content">{content}</div>
      )}
    </dialog>
  );
}

export function Dialog(props: DialogProps) {
  return <Modal {...props} />;
}

export function Drawer(props: DialogProps) {
  return <Modal {...props} drawer />;
}

type Toast = { id: number; tone: 'ok' | 'bad'; text: string };
type Notices = { ok: (text: string) => void; error: (text: string) => void };
const NoticeContext = createContext<Notices | null>(null);

export function useToast() {
  const notices = useContext(NoticeContext);
  if (!notices) throw new Error('useToast needs ToastProvider');
  return notices;
}

function ToastStack({
  notices,
  closeLabel,
  dismiss,
}: {
  notices: Toast[];
  closeLabel: string;
  dismiss: (id: number) => void;
}) {
  // A modal makes the rest of the page inert. In particular, report a failed save inside the form's dialog.
  const [portal, setPortal] = useState<HTMLElement>(document.body);
  useLayoutEffect(() => {
    const place = () =>
      setPortal(Array.from(document.querySelectorAll<HTMLDialogElement>('dialog[open]')).at(-1) ?? document.body);
    place();
    const observer = new MutationObserver(place);
    observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['open'], childList: true });
    return () => observer.disconnect();
  }, []);
  return createPortal(
    <div className="ash-toasts">
      {notices.map(({ id, tone, text }) => (
        <div key={id} className="ash-toast" data-tone={tone} role={tone === 'bad' ? 'alert' : 'status'}>
          {tone === 'bad' ? <CircleAlert aria-hidden /> : <CircleCheck aria-hidden />}
          <span>{text}</span>
          <IconButton label={closeLabel} icon={<X />} onClick={() => dismiss(id)} />
        </div>
      ))}
    </div>,
    portal,
  );
}

export function ToastProvider({ children, closeLabel }: { children: ReactNode; closeLabel: string }) {
  const count = useRef(0);
  const [notices, setNotices] = useState<Toast[]>([]);
  const actions = useMemo(() => {
    const notify = (tone: Toast['tone']) => (text: string) => {
      const notice = { id: ++count.current, tone, text };
      setNotices((list) => [...list.slice(-3), notice]);
    };
    return { ok: notify('ok'), error: notify('bad') };
  }, []);
  const oldestSuccess = notices.find((item) => item.tone === 'ok');
  const dismiss = (id: number) => setNotices((list) => list.filter((item) => item.id !== id));
  useEffect(() => {
    if (!oldestSuccess) return;
    const timer = window.setTimeout(() => dismiss(oldestSuccess.id), 5500);
    return () => clearTimeout(timer);
  }, [oldestSuccess]);
  return (
    <NoticeContext value={actions}>
      {children}
      {notices.length > 0 && <ToastStack notices={notices} closeLabel={closeLabel} dismiss={dismiss} />}
    </NoticeContext>
  );
}
