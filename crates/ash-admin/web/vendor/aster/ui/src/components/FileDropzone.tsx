import {
  CircleAlert,
  CircleCheck,
  Clock,
  CloudUpload,
  File as FileGlyph,
  FileArchive,
  FileAudio,
  FileCode,
  FileImage,
  FileJson,
  FileKey,
  FileSpreadsheet,
  FileText,
  FileVideo,
  RotateCcw,
  X,
} from 'lucide-react';
import {
  type ChangeEvent,
  type CSSProperties,
  type DragEvent,
  type ReactNode,
  useId,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { useField } from './Field';
import styles from './FileDropzone.module.css';
import { Progress } from './Progress';

/** A size in bytes, as people read it: 512 B, 12.4 KB, 3.2 MB. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—';
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let n = bytes / 1024;
  let unit = 0;
  while (n >= 1024 && unit < units.length - 1) {
    n /= 1024;
    unit++;
  }
  return `${n < 10 ? n.toFixed(1) : Math.round(n)} ${units[unit]}`;
}

/**
 * acceptsFile says whether a file matches an `accept` list as the file
 * input reads it: extensions (`.pem`), MIME types (`application/json`) and
 * families (`image/*`), separated by commas. An empty list accepts all.
 */
export function acceptsFile(file: { name: string; type: string }, accept: string | undefined): boolean {
  const rules = (accept ?? '')
    .split(',')
    .map((r) => r.trim().toLowerCase())
    .filter(Boolean);
  if (rules.length === 0) return true;
  const name = file.name.toLowerCase();
  const type = (file.type || '').toLowerCase();
  return rules.some((r) => {
    if (r.startsWith('.')) return name.endsWith(r);
    if (r.endsWith('/*')) return type.startsWith(r.slice(0, -1));
    return type === r;
  });
}

export type FileKind =
  'image' | 'video' | 'audio' | 'archive' | 'json' | 'sheet' | 'key' | 'code' | 'text' | 'other';

const EXTENSIONS: [FileKind, string[]][] = [
  ['image', ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'avif', 'ico', 'bmp']],
  ['video', ['mp4', 'mov', 'webm', 'mkv', 'avi']],
  ['audio', ['mp3', 'wav', 'ogg', 'flac', 'm4a']],
  ['archive', ['zip', 'tar', 'gz', 'tgz', 'bz2', 'xz', 'zst', '7z', 'rar']],
  ['json', ['json', 'jsonl', 'ndjson']],
  ['sheet', ['csv', 'tsv', 'xls', 'xlsx', 'ods', 'parquet']],
  ['key', ['pem', 'key', 'crt', 'cer', 'der', 'p12', 'pfx', 'pub', 'asc', 'gpg']],
  [
    'code',
    [
      'js',
      'ts',
      'tsx',
      'jsx',
      'go',
      'py',
      'rb',
      'rs',
      'java',
      'sh',
      'sql',
      'yaml',
      'yml',
      'toml',
      'ini',
      'xml',
      'html',
      'css',
      'proto',
      'tf',
      'hcl',
    ],
  ],
  ['text', ['txt', 'md', 'log', 'pdf', 'doc', 'docx', 'rtf', 'env']],
];

/** What sort of file a name and a MIME type are, for its icon. */
export function fileKind(name: string, type = ''): FileKind {
  const ext = name.includes('.') ? (name.split('.').pop() ?? '').toLowerCase() : '';
  for (const [kind, exts] of EXTENSIONS) if (exts.includes(ext)) return kind;
  const t = type.toLowerCase();
  if (t.startsWith('image/')) return 'image';
  if (t.startsWith('video/')) return 'video';
  if (t.startsWith('audio/')) return 'audio';
  if (t.includes('json')) return 'json';
  if (t.includes('zip') || t.includes('compressed') || t.includes('tar')) return 'archive';
  if (t.startsWith('text/')) return 'text';
  return 'other';
}

const KIND_ICONS: Record<FileKind, ReactNode> = {
  image: <FileImage />,
  video: <FileVideo />,
  audio: <FileAudio />,
  archive: <FileArchive />,
  json: <FileJson />,
  sheet: <FileSpreadsheet />,
  key: <FileKey />,
  code: <FileCode />,
  text: <FileText />,
  other: <FileGlyph />,
};

/** A file that was turned away, and why. */
export interface FileRejection {
  file: File;
  reason: 'type' | 'size' | 'count';
  message: ReactNode;
}

export interface FileDropzoneProps {
  /** The files that passed the checks, from a drop or the browser's picker. */
  onFiles: (files: File[]) => void;
  /** The files that did not, with the reason. They are also listed under the zone. */
  onReject?: (rejections: FileRejection[]) => void;
  name?: string;
  /** As the file input takes it: `.pem,.crt`, `image/*`, `application/json`. */
  accept?: string;
  multiple?: boolean;
  /** The largest file, in bytes. */
  maxSize?: number;
  /** How many files at once, at most. */
  maxFiles?: number;
  disabled?: boolean;
  invalid?: boolean;
  /** An error of the caller's, shown under the zone (and the zone marked invalid). */
  error?: ReactNode;
  /** The main line. */
  title?: ReactNode;
  /** The main line while files are dragged over. */
  dropTitle?: ReactNode;
  /** The words on the browse button. */
  browseLabel?: ReactNode;
  /** What may be chosen, under the title: "PEM or JSON, up to 1 MB". */
  hint?: ReactNode;
  /** Why a file of another type is turned away. */
  typeError?: (file: File) => ReactNode;
  /** Why a file too large is turned away. */
  sizeError?: (file: File, maxSize: number) => ReactNode;
  /** Why files over the count are turned away. */
  countError?: (file: File, maxFiles: number) => ReactNode;
  icon?: ReactNode;
  /** `sm`: one line, for a table cell or a narrow column. */
  size?: 'sm' | 'md';
  className?: string;
}

/**
 * Where files are given: dropped on it, or chosen with the browser's
 * picker (a real file input, with its `name`, `accept` and `multiple`). It
 * checks type, size and count, says what it turned away, and hands the rest
 * to `onFiles`; uploading them is the caller's (show them in a `FileList`).
 */
export function FileDropzone({
  onFiles,
  onReject,
  name,
  accept,
  multiple = false,
  maxSize,
  maxFiles,
  disabled = false,
  invalid,
  error,
  title = 'Drop files here',
  dropTitle = 'Drop to add',
  browseLabel = 'Browse files',
  hint,
  typeError = (f) => `${f.name}: this type of file is not accepted.`,
  sizeError = (f, max) => `${f.name} is ${formatBytes(f.size)}; the limit is ${formatBytes(max)}.`,
  countError = (f, max) => `${f.name}: at most ${max} ${max === 1 ? 'file' : 'files'} at once.`,
  icon = <CloudUpload />,
  size = 'md',
  className,
}: FileDropzoneProps) {
  const field = useField();
  const id = useId();
  const titleId = `${id}-title`;
  const hintId = `${id}-hint`;
  const errorsId = `${id}-errors`;
  const [over, setOver] = useState(false);
  const [rejected, setRejected] = useState<FileRejection[]>([]);
  const depth = useRef(0);

  const take = (list: File[]) => {
    const accepted: File[] = [];
    const turned: FileRejection[] = [];
    const most = multiple ? (maxFiles ?? Infinity) : 1;
    for (const file of list) {
      if (!acceptsFile(file, accept)) turned.push({ file, reason: 'type', message: typeError(file) });
      else if (maxSize !== undefined && file.size > maxSize)
        turned.push({ file, reason: 'size', message: sizeError(file, maxSize) });
      else if (accepted.length >= most)
        turned.push({ file, reason: 'count', message: countError(file, most) });
      else accepted.push(file);
    }
    setRejected(turned);
    if (turned.length > 0) onReject?.(turned);
    if (accepted.length > 0) onFiles(accepted);
  };

  const onChange = (e: ChangeEvent<HTMLInputElement>) => {
    const list = Array.from(e.target.files ?? []);
    // the same file may be chosen again (after a failed upload, say)
    e.target.value = '';
    if (list.length > 0) take(list);
  };

  const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes('Files');

  const onDragEnter = (e: DragEvent<HTMLLabelElement>) => {
    if (disabled || !hasFiles(e)) return;
    e.preventDefault();
    depth.current += 1;
    setOver(true);
  };
  const onDragOver = (e: DragEvent<HTMLLabelElement>) => {
    if (disabled || !hasFiles(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
  };
  const onDragLeave = () => {
    if (disabled) return;
    depth.current = Math.max(0, depth.current - 1);
    if (depth.current === 0) setOver(false);
  };
  const onDrop = (e: DragEvent<HTMLLabelElement>) => {
    if (disabled) return;
    e.preventDefault();
    depth.current = 0;
    setOver(false);
    take(Array.from(e.dataTransfer?.files ?? []));
  };

  const errors: ReactNode[] = [...(error ? [error] : []), ...rejected.map((r) => r.message)];
  const bad = invalid ?? (field.invalid || errors.length > 0);
  const describedBy =
    [hint ? hintId : null, errors.length > 0 ? errorsId : null, field.describedBy]
      .filter(Boolean)
      .join(' ') || undefined;

  return (
    <div data-size={size} className={cx(styles.root, className)}>
      <label
        className={styles.zone}
        data-over={over || undefined}
        data-invalid={bad || undefined}
        data-disabled={disabled || undefined}
        onDragEnter={onDragEnter}
        onDragOver={onDragOver}
        onDragLeave={onDragLeave}
        onDrop={onDrop}
      >
        <input
          id={field.id}
          type="file"
          className={styles.native}
          name={name}
          accept={accept}
          multiple={multiple}
          disabled={disabled}
          aria-labelledby={field.id ? undefined : titleId}
          aria-invalid={bad || undefined}
          aria-describedby={describedBy}
          onChange={onChange}
        />
        <span className={styles.icon} aria-hidden>
          {icon}
        </span>
        <span className={styles.text}>
          <span id={titleId} className={styles.title}>
            {over ? dropTitle : title}
          </span>
          {hint ? (
            <span id={hintId} className={styles.hint}>
              {hint}
            </span>
          ) : null}
        </span>
        <span className={styles.browse} aria-hidden>
          {browseLabel}
        </span>
      </label>
      {errors.length > 0 ? (
        <div id={errorsId} role="alert">
          <ul className={styles.errors}>
            {errors.map((m, i) => (
              <li key={i} className={styles.error}>
                <CircleAlert aria-hidden />
                <span>{m}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}

export type FileStatus = 'queued' | 'uploading' | 'done' | 'failed';

/** A file on its way, as the caller knows it. */
export interface FileListItem {
  /** Stable while the file is in the list. */
  id: string;
  name: string;
  /** In bytes. */
  size: number;
  /** Its MIME type, for its icon. */
  type?: string;
  status: FileStatus;
  /** 0–100, while uploading. */
  progress?: number;
  /** Why it failed. */
  error?: ReactNode;
}

export interface FileListProps {
  files: readonly FileListItem[];
  onRemove?: (id: string) => void;
  onRetry?: (id: string) => void;
  /** The words for each state. */
  statusLabels?: Partial<Record<FileStatus, string>>;
  removeLabel?: string;
  /** Removing a file that is uploading: stopping it. */
  cancelLabel?: string;
  retryLabel?: string;
  /** The list's name, for screen readers. */
  label?: string;
  className?: string;
}

const STATUS_LABELS: Record<FileStatus, string> = {
  queued: 'Queued',
  uploading: 'Uploading',
  done: 'Uploaded',
  failed: 'Failed',
};

const STATUS_ICONS: Record<FileStatus, ReactNode> = {
  queued: <Clock />,
  uploading: null,
  done: <CircleCheck />,
  failed: <CircleAlert />,
};

/**
 * Files being given: each with the icon of its kind, its name, its size,
 * its state in words (queued, uploading with a bar, uploaded, failed with
 * the reason), and the buttons to retry or remove it.
 */
export function FileList({
  files,
  onRemove,
  onRetry,
  statusLabels,
  removeLabel = 'Remove',
  cancelLabel = 'Cancel upload',
  retryLabel = 'Retry',
  label,
  className,
}: FileListProps) {
  const words = { ...STATUS_LABELS, ...statusLabels };
  if (files.length === 0) return null;
  return (
    <ul aria-label={label} className={cx(styles.list, className)}>
      {files.map((f, i) => {
        const kind = fileKind(f.name, f.type);
        const pct = Math.round(Math.min(100, Math.max(0, f.progress ?? 0)));
        return (
          <li
            key={f.id}
            data-key={f.id}
            data-status={f.status}
            className={styles.item}
            style={{ '--i': i } as CSSProperties}
          >
            <span className={styles.kind} data-kind={kind} aria-hidden>
              {KIND_ICONS[kind]}
            </span>
            <span className={styles.main}>
              <span className={styles.line}>
                <span className={styles.name} title={f.name}>
                  {f.name}
                </span>
                <span className={styles.size}>{formatBytes(f.size)}</span>
              </span>
              <span className={styles.status}>
                {STATUS_ICONS[f.status]}
                <span>{words[f.status]}</span>
                {f.status === 'uploading' ? <span className={styles.pct}>{pct}%</span> : null}
                {f.status === 'failed' && f.error ? <span className={styles.reason}>{f.error}</span> : null}
              </span>
              {f.status === 'uploading' || f.status === 'queued' ? (
                <Progress
                  className={styles.bar}
                  size="sm"
                  value={f.status === 'uploading' ? pct : 0}
                  rest={f.status === 'queued' ? 'hatched' : 'plain'}
                  label={f.name}
                />
              ) : null}
            </span>
            <span className={styles.actions}>
              {f.status === 'failed' && onRetry ? (
                <button
                  type="button"
                  name="retry"
                  className={styles.action}
                  aria-label={`${retryLabel} ${f.name}`}
                  title={retryLabel}
                  onClick={() => onRetry(f.id)}
                >
                  <RotateCcw />
                </button>
              ) : null}
              {onRemove ? (
                <button
                  type="button"
                  name="remove"
                  className={styles.action}
                  aria-label={`${f.status === 'uploading' ? cancelLabel : removeLabel} ${f.name}`}
                  title={f.status === 'uploading' ? cancelLabel : removeLabel}
                  onClick={() => onRemove(f.id)}
                >
                  <X />
                </button>
              ) : null}
            </span>
          </li>
        );
      })}
    </ul>
  );
}
