import { type HTMLAttributes, useState } from 'react';

import { useImageStatus } from '../hooks/useImageStatus';
import { cx } from '../utils/cx';
import { hueAt, type Tone } from '../utils/tone';
import styles from './Avatar.module.css';

/** Whether someone is there: a dot at the avatar's corner, each state a shape of its own. */
export type AvatarStatus = 'online' | 'away' | 'busy' | 'offline';

export interface AvatarProps extends HTMLAttributes<HTMLSpanElement> {
  /** Whose it is: gives the initials and, unless `hue` is set, the colour. */
  name: string;
  size?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
  shape?: 'squircle' | 'round';
  hue?: ReturnType<typeof hueAt>;
  /**
   * Their picture. The initials show while it loads and stay if it never
   * comes: there is never a broken image.
   */
  src?: string;
  /** A dot at the corner, ringed with the surface behind (set `--avatar-surface` where that is not a card). */
  status?: AvatarStatus;
  /**
   * The status in words: the dot's title, and with it the avatar is no longer
   * hidden from screen readers but an image named "Dana Whitfield (Online)".
   */
  statusLabel?: string;
  /** A ring in a tone (`true`: the accent): the signed-in user, the one selected. */
  ring?: boolean | Tone;
}

/** initials takes the first letters of the first two words ("ops-admin" → "OA"). */
export function initials(name: string): string {
  const words = name
    .replace(/^(?:[a-z]+:)+/i, '') // admin:sso:ann@example.com is ann
    .split(/[\s._\-@/]+/)
    .filter(Boolean);
  const first = words[0]?.[0] ?? '?';
  const second = words.length > 1 ? words[1]![0]! : (words[0]?.[1] ?? '');
  return (first + second).toUpperCase();
}

function hash(text: string): number {
  let h = 0;
  for (let i = 0; i < text.length; i++) h = (h * 31 + text.charCodeAt(i)) >>> 0;
  return h;
}

/** Who someone is at a glance: their picture, or their initials on a colour of their own. */
export function Avatar({
  name,
  size = 'md',
  shape = 'squircle',
  hue,
  src,
  status,
  statusLabel,
  ring,
  className,
  ...rest
}: AvatarProps) {
  const picture = useImageStatus(src);
  // a picture that was here from the start does not fade in
  const [first] = useState(picture);
  const tone = ring === true ? 'accent' : ring || undefined;
  const spoken = status !== undefined && statusLabel ? `${name} (${statusLabel})` : undefined;
  return (
    <span
      title={name}
      {...rest}
      role={spoken ? 'img' : rest.role}
      aria-label={spoken ?? rest['aria-label']}
      data-size={size}
      data-shape={shape}
      data-hue={hue ?? hueAt(hash(name))}
      data-photo={src ? picture : undefined}
      data-status={status}
      data-ring={tone ? true : undefined}
      data-tone={tone}
      className={cx(styles.root, className)}
      aria-hidden={spoken ? undefined : true}
    >
      {initials(name)}
      {src && picture === 'loaded' ? (
        <img
          className={styles.photo}
          data-arrived={first === 'loaded' ? undefined : true}
          src={src}
          alt=""
          draggable={false}
        />
      ) : null}
      {status ? <span className={styles.presence} data-status={status} title={statusLabel} /> : null}
    </span>
  );
}

/** One of an `AvatarGroup`: a name, and a picture if there is one. */
export interface AvatarPerson {
  name: string;
  src?: string;
}

export interface AvatarGroupProps {
  /** Who, by name: initials only. */
  names?: readonly string[];
  /** Who, with their pictures; takes the place of `names`. */
  people?: readonly AvatarPerson[];
  max?: number;
  size?: AvatarProps['size'];
}

/** Several avatars, overlapping; beyond `max`, a count (its title names the rest). */
export function AvatarGroup({ names, people, max = 3, size = 'sm' }: AvatarGroupProps) {
  const all: readonly AvatarPerson[] = people ?? (names ?? []).map((name) => ({ name }));
  const shown = all.slice(0, max);
  const rest = all.length - shown.length;
  return (
    <span className={styles.group} title={all.map((p) => p.name).join(', ')}>
      {shown.map((p) => (
        <Avatar key={p.name} name={p.name} src={p.src} size={size} shape="round" />
      ))}
      {rest > 0 ? (
        <span
          data-size={size}
          data-shape="round"
          className={cx(styles.root, styles.more)}
          title={
            people
              ? all
                  .slice(shown.length)
                  .map((p) => p.name)
                  .join(', ')
              : undefined
          }
        >
          +{rest}
        </span>
      ) : null}
    </span>
  );
}
