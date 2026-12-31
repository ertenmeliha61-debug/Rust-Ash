import { Check, Minus } from 'lucide-react';
import { type ReactNode } from 'react';

import { AppLink } from '@aster/kit';
import { Badge, formatBytes, JsonView, Muted } from '@aster/ui';

import {
  type FieldDoc,
  type Fields,
  type Json,
  keyOf,
  paths,
  type ResourceDoc,
  titleOf,
  valueName,
} from '@/lib/schema';
import { dayText, isMoment, isNested, isNumber, isState, momentText, numberText, toneOf } from '@/lib/values';
import { useWords } from '@/lib/words';
import styles from '@/Admin.module.css';

export const Nothing = () => <Muted faint>—</Muted>;

/** The value of a field, for a table or for the page of the record. */
export function Shown({
  field,
  value,
  full = false,
  address,
}: {
  field: FieldDoc;
  value: Json | undefined;
  full?: boolean;
  /** Where a file is. */
  address?: Json;
}) {
  const { t, lang, locale } = useWords();
  const { type } = field;
  if (value === null || value === undefined || value === '') return <Nothing />;
  if (type.kind === 'attachment') return <Attachment file={value as Fields} address={address} />;
  if (type.kind === 'enum') {
    const name = valueName(type, value, lang);
    if (!isState(field)) return <>{name}</>;
    return (
      <Badge tone={toneOf(value)} dot>
        {name}
      </Badge>
    );
  }
  if (type.kind === 'boolean') {
    return (
      <span className={styles.yesno} data-yes={value === true || undefined}>
        {value === true ? <Check aria-hidden /> : <Minus aria-hidden />}
        {value === true ? t('common.yes') : t('common.no')}
      </span>
    );
  }
  if (isNumber(type)) return <span className={styles.number}>{numberText(value, field.name, locale)}</span>;
  if (type.kind === 'date') return <span className={styles.time}>{dayText(String(value), locale)}</span>;
  if (isMoment(type)) {
    return (
      <time className={styles.time} dateTime={String(value)}>
        {momentText(String(value), locale)}
      </time>
    );
  }
  if (Array.isArray(value) && !isNested(type)) {
    const names = value.map((one) => (type.item?.kind === 'enum' ? valueName(type.item, one, lang) : String(one)));
    return names.length === 0 ? <Nothing /> : <>{names.join(', ')}</>;
  }
  if (typeof value === 'object') {
    return <JsonView value={value} variant="bare" toolbar={false} expandDepth={2} label={field.name} />;
  }
  const text = String(value);
  if (full && /^https?:\/\//.test(text)) {
    return (
      <a className={styles.link} href={text} target="_blank" rel="noreferrer">
        {text}
      </a>
    );
  }
  return full ? <span className={styles.prose}>{text}</span> : <>{text}</>;
}

const PICTURE = /^image\/(png|jpeg|gif|webp|avif)$/;
/** A stored file: its name and size, and the picture itself when it is one. */
function Attachment({ file, address }: { file: Fields; address?: Json }) {
  const name = String(file.filename ?? '');
  const link = typeof address === 'string' && /^(https?:\/\/|\/(?!\/))/.test(address) ? address : null;
  return (
    <span className={styles.file}>
      {link && PICTURE.test(String(file.content_type)) ? <img className={styles.picture} src={link} alt={name} /> : null}
      <span>
        {link ? (
          <a className={styles.link} href={link} target="_blank" rel="noreferrer">
            {name}
          </a>
        ) : (
          name
        )}{' '}
        <span className={styles.quiet}>{formatBytes(Number(file.size ?? 0))}</span>
      </span>
    </span>
  );
}

/** A record that another one belongs to, as a link. */
export function RecordLink({
  resource,
  record,
  children,
}: {
  resource: ResourceDoc | undefined;
  record: Json | undefined;
  children?: ReactNode;
}) {
  const { lang } = useWords();
  if (!resource || typeof record !== 'object' || record === null || Array.isArray(record)) return <Nothing />;
  const key = keyOf(resource, record as Fields);
  const title = children ?? titleOf(resource, record as Fields, lang);
  if (!key) return <>{title}</>;
  return (
    <AppLink to={paths.record(resource, key)} onClick={(event) => event.stopPropagation()}>
      {title}
    </AppLink>
  );
}
