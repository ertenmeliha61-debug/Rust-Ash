import { useQuery } from '@tanstack/react-query';
import { X } from 'lucide-react';
import { useEffect, useId, useState } from 'react';

import {
  Combobox,
  DatePicker,
  Field,
  FileDropzone,
  formatBytes,
  formatISODate,
  IconButton,
  Input,
  MultiSelect,
  parseISODate,
  PasswordInput,
  type PickerOption,
  Select,
  Switch,
  TagInput,
  Textarea,
  TimePicker,
} from '@aster/ui';

import { api } from '@/lib/api';
import { useResource, useSchema } from '@/lib/context';
import { called, type Fields, type InputDoc, keyOf, titleOf, valueName } from '@/lib/schema';
import { useWords } from '@/lib/words';
import styles from '@/Admin.module.css';

import { controlOf, type Draft } from './form';

interface Props {
  input: InputDoc;
  draft: Draft;
  onChange: (draft: Draft) => void;
  error?: string;
  /** The record that a reference leads to now. */
  current?: Fields | null;
}

/** One input of a form with its label, and what is wrong with it. */
export function InputField({ error, ...props }: Props) {
  const { t, lang } = useWords();
  const { input } = props;
  const control = controlOf(input);
  const label = called(input, lang);
  if (control === 'switch') {
    return (
      <Field label={label} error={error} layout="inline">
        <Switch
          name={input.name}
          checked={props.draft === true}
          onChange={(event) => props.onChange(event.target.checked)}
        />
      </Field>
    );
  }
  return (
    <Field label={label} error={error} required={input.required} optional={input.required ? undefined : t('form.optional')}>
      <Control {...props} invalid={error !== undefined} />
    </Field>
  );
}

function Control({ input, draft, onChange, invalid, current }: Omit<Props, 'error'> & { invalid: boolean }) {
  const { t, lang, locale } = useWords();
  const { name, type } = input;
  const text = typeof draft === 'string' ? draft : '';
  const many = Array.isArray(draft) ? draft.filter((one) => typeof one === 'string') : [];
  const common = { name, invalid };
  switch (controlOf(input)) {
    case 'reference':
      return <Reference to={input.to!} value={text} onChange={onChange} current={current} {...common} />;
    case 'choice': {
      const options = (type.values ?? []).map((one) => ({
        value: String(one.value),
        label: valueName(type, one.value, lang),
      }));
      return (
        <Select
          {...common}
          value={text}
          onChange={(event) => onChange(event.target.value)}
          options={text !== '' && input.required ? options : [{ value: '', label: t('form.choose') }, ...options]}
        />
      );
    }
    case 'yesno':
      return (
        <Select
          {...common}
          value={text}
          onChange={(event) => onChange(event.target.value)}
          options={[
            { value: '', label: t('form.choose') },
            { value: 'true', label: t('common.yes') },
            { value: 'false', label: t('common.no') },
          ]}
        />
      );
    case 'choices':
      return (
        <MultiSelect
          {...common}
          value={many}
          onChange={onChange}
          options={(type.item?.values ?? []).map((one) => ({
            value: String(one.value),
            label: valueName(type.item!, one.value, lang),
          }))}
          placeholder={t('form.choose')}
          emptyText={t('form.nothingFound')}
          clearLabel={t('common.clear')}
        />
      );
    case 'file': {
      const files = Array.isArray(draft) ? draft.filter((one) => typeof one !== 'string') : [];
      return <Files name={name} files={files} several={type.kind === 'array'} invalid={invalid} onChange={onChange} />;
    }
    case 'tags':
      return (
        <TagInput {...common} value={many} onChange={onChange} placeholder={many.length ? '' : t('form.addTag')} />
      );
    case 'integer':
      return <Input {...common} inputMode="numeric" value={text} onChange={(e) => onChange(e.target.value)} />;
    case 'decimal':
      return <Input {...common} inputMode="decimal" value={text} onChange={(e) => onChange(e.target.value)} />;
    case 'secret':
      return (
        <PasswordInput
          {...common}
          autoComplete="new-password"
          value={text}
          onChange={(event) => onChange(event.target.value)}
        />
      );
    case 'date':
      return (
        <DatePicker
          {...common}
          locale={locale}
          value={text ? parseISODate(text) : null}
          onChange={(day) => onChange(day ? formatISODate(day) : '')}
          clearable={!input.required}
          clearLabel={t('common.clear')}
          openLabel={t('form.openCalendar')}
        />
      );
    case 'moment':
      return (
        <DatePicker
          {...common}
          withTime
          locale={locale}
          value={text ? new Date(text) : null}
          onChange={(time) => onChange(time ? moment(time, type.kind === 'naive_datetime') : '')}
          clearable={!input.required}
          clearLabel={t('common.clear')}
          openLabel={t('form.openCalendar')}
          timeLabel={t('form.time')}
        />
      );
    case 'time':
      return <TimePicker {...common} value={text} onChange={onChange} openLabel={t('form.time')} />;
    case 'long':
      return (
        <Textarea {...common} autosize minRows={3} maxRows={12} value={text} onChange={(e) => onChange(e.target.value)} />
      );
    case 'json':
      return (
        <Textarea
          {...common}
          mono
          autosize
          minRows={4}
          maxRows={16}
          spellCheck={false}
          value={text}
          placeholder={type.kind === 'array' ? '[]' : '{}'}
          onChange={(event) => onChange(event.target.value)}
        />
      );
    default:
      return <Input {...common} value={text} onChange={(event) => onChange(event.target.value)} />;
  }
}
/** Files from this computer. Those that are too large are turned away before anything is sent. */
function Files({
  name,
  files,
  several,
  invalid,
  onChange,
}: {
  name: string;
  files: File[];
  several: boolean;
  invalid: boolean;
  onChange: (files: File[]) => void;
}) {
  const { t } = useWords();
  const { max_upload: most } = useSchema();
  return (
    <div className={styles.upload}>
      {files.length === 0 || several ? (
        <FileDropzone
          name={name}
          invalid={invalid || undefined}
          multiple={several}
          maxSize={most}
          maxFiles={several ? undefined : 1}
          onFiles={(more) => onChange(several ? [...files, ...more] : more.slice(0, 1))}
          title={t(several ? 'form.dropFiles' : 'form.dropFile')}
          dropTitle={t('form.dropNow')}
          browseLabel={t('form.browse')}
          sizeError={(file, limit) => `${file.name}: ${t('form.largerThan', { n: formatBytes(limit) })}`}
          countError={() => t('form.oneFile')}
        />
      ) : null}
      {files.map((file, index) => (
        <div key={`${file.name} ${index}`} className={styles.chosen}>
          <Preview file={file} />
          <span className={styles.chosenName}>
            {file.name} <span className={styles.quiet}>{formatBytes(file.size)}</span>
          </span>
          <IconButton
            size="sm"
            label={t('form.removeFile', { name: file.name })}
            icon={<X />}
            onClick={() => onChange(files.filter((_, other) => other !== index))}
          />
        </div>
      ))}
    </div>
  );
}
function Preview({ file }: { file: File }) {
  const [address, setAddress] = useState<string | null>(null);
  useEffect(() => {
    if (!/^image\/(png|jpeg|gif|webp|avif)$/.test(file.type)) return;
    const made = URL.createObjectURL(file);
    setAddress(made);
    return () => URL.revokeObjectURL(made);
  }, [file]);
  return address ? <img className={styles.thumbnail} src={address} alt="" /> : null;
}

/** A time without a zone is the one that is on the clock here. */
function moment(time: Date, isLocal: boolean): string {
  if (!isLocal) return time.toISOString();
  const two = (n: number) => String(n).padStart(2, '0');
  return `${formatISODate(time)}T${two(time.getHours())}:${two(time.getMinutes())}:${two(time.getSeconds())}`;
}

/** Looks for a record by its name, and gives its key. */
export function Reference({
  to,
  value,
  onChange,
  current,
  name,
  invalid,
}: {
  to: string;
  value: string;
  onChange: (key: string) => void;
  current?: Fields | null;
  name: string;
  invalid?: boolean;
}) {
  const { t, lang } = useWords();
  const resource = useResource(to);
  const [typed, setTyped] = useState('');
  const search = useDelayed(typed, 200);
  const found = useQuery({
    queryKey: ['records', to, 'reference', search],
    queryFn: ({ signal }) => api.list({ resource: to, search, size: 20, fields: resource?.title ?? [] }, signal),
    enabled: resource !== undefined,
  });
  const option = (record: Fields): PickerOption | null => {
    const key = resource && keyOf(resource, record);
    if (!resource || !key) return null;
    const title = titleOf(resource, record, lang);
    const more = resource.title.map((field) => record[field]).filter((text) => text && String(text) !== title);
    return { value: String(Object.values(key)[0]), label: title, description: more[0] ? String(more[0]) : undefined };
  };
  const [chosen, setChosen] = useState<PickerOption | null>(() => (current ? option(current) : null));
  const options = (found.data?.records ?? []).map(option).filter((one) => one !== null);
  if (chosen && chosen.value === value && !options.some((one) => one.value === value)) options.unshift(chosen);
  return (
    <Combobox
      id={useId()}
      name={name}
      invalid={invalid}
      options={options}
      value={value || null}
      onChange={(key, one) => {
        setChosen(one);
        onChange(key ?? '');
      }}
      onQueryChange={setTyped}
      filter={false}
      loading={found.isFetching && options.length === 0}
      placeholder={t('form.find')}
      emptyText={t('form.nothingFound')}
      clearable
      clearLabel={t('common.clear')}
    />
  );
}
function useDelayed<T>(value: T, time: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), time);
    return () => clearTimeout(timer);
  }, [value, time]);
  return settled;
}
