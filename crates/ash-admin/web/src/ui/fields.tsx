import { Check, ChevronDown, ChevronRight, Plus, Search, Upload, X } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import {
  type ComponentProps,
  type ReactElement,
  type ReactNode,
  createContext,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { useWords } from '@/lib/words';
import './fields.css';

type FieldInfo = { id: string; required?: boolean; error?: string };
const FieldContext = createContext<FieldInfo | null>(null);

/** The actual input can be several components below its label. */
function useField(invalid?: boolean, id?: string) {
  const field = useContext(FieldContext);
  return {
    id: field?.id ?? id,
    'aria-invalid': invalid || !!field?.error || undefined,
    'aria-required': field?.required || undefined,
    'aria-describedby': field?.error ? `${field.id}-error` : undefined,
  };
}

type FieldProps = {
  children: ReactNode;
  label: string;
  layout?: 'inline';
  required?: boolean;
  optional?: string;
  error?: string;
};

export function Field({ children, label, layout, required, optional, error }: FieldProps) {
  const id = useId();
  return (
    <div className="af-field" data-layout={layout}>
      <label htmlFor={id}>
        {label}
        {required && <span aria-hidden="true"> *</span>}
        {optional && <small>{optional}</small>}
      </label>
      <FieldContext value={{ id, required, error }}>{children}</FieldContext>
      {error && (
        <div className="af-error" id={`${id}-error`} role="alert">
          {error}
        </div>
      )}
    </div>
  );
}

type InputProps = ComponentProps<'input'> & { invalid?: boolean };
export function Input({ invalid, ...props }: InputProps) {
  return <input className="af-input" {...props} {...useField(invalid, props.id)} />;
}

export function PasswordInput(props: InputProps) {
  return <Input {...props} type="password" autoCapitalize="none" spellCheck={false} />;
}

type TextareaProps = ComponentProps<'textarea'> & {
  invalid?: boolean;
  autosize?: boolean;
  minRows?: number;
  maxRows?: number;
  mono?: boolean;
};
export function Textarea({ invalid, autosize, minRows = 2, maxRows, mono, ...props }: TextareaProps) {
  const ref = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const area = ref.current;
    if (!autosize || !area) return;
    const resize = () => {
      area.style.height = 'auto';
      area.style.height = `${area.scrollHeight + area.offsetHeight - area.clientHeight}px`;
    };
    resize();
    window.addEventListener('resize', resize);
    return () => window.removeEventListener('resize', resize);
  }, [autosize, props.value]);
  return (
    <textarea
      className="af-input"
      data-mono={mono || undefined}
      rows={minRows}
      style={maxRows ? { maxHeight: `calc(${maxRows}lh + 1rem + 2px)` } : undefined}
      {...props}
      {...useField(invalid, props.id)}
      ref={ref}
    />
  );
}

export type PickerOption = { value: string; label: string; description?: string };
type SelectProps = ComponentProps<'select'> & { invalid?: boolean; options: PickerOption[] };
export function Select({ invalid, options, ...props }: SelectProps) {
  return (
    <select className="af-input" {...props} {...useField(invalid, props.id)}>
      {options.map(({ value, label }) => (
        <option key={value} value={value}>
          {label}
        </option>
      ))}
    </select>
  );
}

export function Switch({
  label,
  description,
  invalid,
  ...props
}: InputProps & { label?: string; description?: string }) {
  const about = useId();
  const field = useField(invalid, props.id);
  const input = (
    <input
      className="af-switch"
      type="checkbox"
      role="switch"
      {...props}
      {...field}
      aria-describedby={description ? about : field['aria-describedby']}
    />
  );
  return label ? (
    <label className="af-toggle">
      {input}
      <span>
        {label}
        {description && <small id={about}>{description}</small>}
      </span>
    </label>
  ) : (
    input
  );
}

const padded = (n: number) => String(n).padStart(2, '0');

/** A date by itself belongs to the local calendar, including in time zones west of UTC. */
export function formatISODate(day: Date) {
  return [String(day.getFullYear()).padStart(4, '0'), padded(day.getMonth() + 1), padded(day.getDate())].join('-');
}

export function parseISODate(value: string): Date | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return null;
  const day = new Date(`${value}T00:00:00`);
  return formatISODate(day) === value ? day : null;
}

function clearButton(label: string, onClear: () => void) {
  return (
    <button type="button" className="af-clear" aria-label={label} title={label} onClick={onClear}>
      <X size={16} aria-hidden />
    </button>
  );
}

type Named = { name?: string; invalid?: boolean };
type DateProps = Named & {
  value: Date | null;
  onChange: (value: Date | null) => void;
  withTime?: boolean;
  locale?: string;
  clearable?: boolean;
  clearLabel: string;
  openLabel: string;
  timeLabel?: string;
};

export function DatePicker({
  value,
  onChange,
  withTime,
  locale,
  clearable,
  clearLabel,
  openLabel,
  timeLabel,
  ...props
}: DateProps) {
  const valid = value && Number.isFinite(value.getTime());
  const clock =
    valid && withTime ? `T${padded(value.getHours())}:${padded(value.getMinutes())}:${padded(value.getSeconds())}` : '';
  return (
    <div className="af-row">
      <Input
        {...props}
        type={withTime ? 'datetime-local' : 'date'}
        lang={locale}
        step={withTime ? 1 : undefined}
        title={timeLabel ? `${openLabel} · ${timeLabel}` : openLabel}
        value={valid ? formatISODate(value) + clock : ''}
        onChange={(event) => {
          const text = event.currentTarget.value;
          const date = text && withTime ? new Date(text) : parseISODate(text);
          onChange(date && Number.isFinite(date.getTime()) ? date : null);
        }}
      />
      {valid && clearable && clearButton(clearLabel, () => onChange(null))}
    </div>
  );
}

type TimeProps = Named & { value: string; onChange: (value: string) => void; openLabel: string };
export function TimePicker({ onChange, openLabel, ...props }: TimeProps) {
  return <Input {...props} type="time" title={openLabel} onChange={(event) => onChange(event.currentTarget.value)} />;
}

type ListProps = Named & { value: string[]; onChange: (values: string[]) => void; placeholder: string };

export function TagInput({ value, onChange, ...props }: ListProps) {
  const { t } = useWords();
  const [draft, setDraft] = useState('');
  const commit = () => {
    const tag = draft.trim();
    if (tag) onChange([...value, tag]);
    setDraft('');
  };
  return (
    <div className="af-tags">
      {value.map((tag, index) => (
        <span className="af-chip" key={index}>
          <span>{tag}</span>
          {clearButton(t('form.removeFile', { name: tag }), () => onChange(value.filter((_, i) => i !== index)))}
        </span>
      ))}
      <Input
        {...props}
        value={draft}
        onChange={(event) => setDraft(event.currentTarget.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === 'Enter') {
            event.preventDefault();
            commit();
          } else if (event.key === 'Backspace' && !draft && value.length) onChange(value.slice(0, -1));
        }}
      />
    </div>
  );
}

type MultiProps = ListProps & { options: PickerOption[]; emptyText: string; clearLabel: string };
export function MultiSelect({
  options,
  value,
  onChange,
  placeholder,
  emptyText,
  clearLabel,
  name,
  invalid,
}: MultiProps) {
  const [query, setQuery] = useState('');
  const matches = options.filter(({ label }) => label.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()));
  return (
    <div className="af-choices">
      <div className="af-row">
        <Input
          type="search"
          placeholder={placeholder}
          invalid={invalid}
          value={query}
          onChange={(event) => setQuery(event.currentTarget.value)}
        />
        {value.length > 0 && clearButton(clearLabel, () => onChange([]))}
      </div>
      <div className="af-options">
        {matches.length === 0 && <span role="status">{emptyText}</span>}
        {matches.map(({ value: key, label }) => (
          <label key={key}>
            <input
              type="checkbox"
              name={name}
              value={key}
              checked={value.includes(key)}
              onChange={(event) => onChange(event.target.checked ? [...value, key] : value.filter((v) => v !== key))}
            />
            {label}
          </label>
        ))}
      </div>
    </div>
  );
}

type ComboProps = Named & {
  id: string;
  options: PickerOption[];
  value: string | null;
  onChange: (value: string | null, option: PickerOption | null) => void;
  onQueryChange: (value: string) => void;
  filter: boolean;
  loading: boolean;
  placeholder: string;
  emptyText: string;
  clearable: boolean;
  clearLabel: string;
};

/** Keep the list inside the dialog. Focus stays on the search input while navigating the results. */
export function Combobox({
  id,
  options,
  value,
  onChange,
  onQueryChange,
  filter,
  loading,
  placeholder,
  emptyText,
  clearable,
  clearLabel,
  ...props
}: ComboProps) {
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const listId = `${id}-options`;
  const selection = options.find((option) => option.value === value);
  const matches = filter
    ? options.filter((item) => item.label.toLocaleLowerCase().includes(query.toLocaleLowerCase()))
    : options;
  const activeId = open && matches[active] ? `${listId}-${active}` : undefined;
  useLayoutEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: 'nearest' });
  }, [activeId]);
  const search = (text: string) => {
    setActive(-1);
    setQuery(text);
    onQueryChange(text);
  };
  const close = () => {
    setOpen(false);
    search('');
  };
  const choose = (option: PickerOption | null) => {
    onChange(option?.value ?? null, option);
    close();
  };
  return (
    <div>
      <div className="af-row">
        <Input
          {...props}
          id={id}
          role="combobox"
          autoComplete="off"
          aria-expanded={open}
          aria-autocomplete="list"
          aria-controls={open ? listId : undefined}
          aria-activedescendant={activeId}
          value={open ? query : (selection?.label ?? value ?? '')}
          placeholder={open && selection ? selection.label : placeholder}
          onChange={(event) => {
            search(event.currentTarget.value);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onClick={() => setOpen(true)}
          onBlur={close}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
              event.preventDefault();
              setOpen(true);
              const last = matches.length - 1;
              if (event.key === 'ArrowDown') setActive(active >= last ? 0 : active + 1);
              else setActive(active <= 0 ? last : active - 1);
            } else if (open && event.key === 'Enter') {
              event.preventDefault();
              const item = matches[active];
              if (item) choose(item);
            } else if (open && event.key === 'Escape') {
              event.preventDefault();
              event.stopPropagation();
              close();
            }
          }}
        />
        {clearable && value !== null && clearButton(clearLabel, () => choose(null))}
      </div>
      {open && (
        <div id={listId} className="af-options" role="listbox" aria-label={placeholder} aria-busy={loading}>
          {matches.length === 0 && <span role="status">{loading ? '…' : emptyText}</span>}
          {matches.map((item, index) => (
            <div
              role="option"
              key={item.value}
              id={`${listId}-${index}`}
              aria-selected={item.value === value}
              data-active={index === active || undefined}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => choose(item)}
            >
              <span>
                {item.label}
                {item.description && <small>{item.description}</small>}
              </span>
              {item.value === value && <Check size={16} aria-hidden />}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

type FileProps = Named & {
  multiple: boolean;
  maxSize: number;
  maxFiles?: number;
  onFiles: (files: File[]) => void;
  title: string;
  dropTitle: string;
  browseLabel: string;
  sizeError: (file: File, size: number) => string;
  countError: () => string;
};
export function FileDropzone({
  multiple,
  maxSize,
  maxFiles,
  onFiles,
  title,
  dropTitle,
  browseLabel,
  sizeError,
  countError,
  name,
  invalid,
}: FileProps) {
  const [dragging, setDragging] = useState(false);
  const [error, setError] = useState('');
  const field = useField(invalid || !!error);
  const message = useId();
  const accept = (list: FileList) => {
    const files = Array.from(list);
    if (!files.length) return;
    if (maxFiles !== undefined && files.length > maxFiles) return setError(countError());
    const large = files.find((file) => file.size > maxSize);
    if (large) return setError(sizeError(large, maxSize));
    setError('');
    onFiles(files);
  };
  return (
    <div>
      <div
        className="af-drop"
        data-over={dragging || undefined}
        onDragOver={(event) => {
          event.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(event) => {
          event.preventDefault();
          setDragging(false);
          accept(event.dataTransfer.files);
        }}
      >
        <input
          type="file"
          name={name}
          multiple={multiple}
          {...field}
          aria-describedby={error ? message : field['aria-describedby']}
          onChange={(event) => {
            if (event.currentTarget.files) accept(event.currentTarget.files);
            event.currentTarget.value = '';
          }}
        />
        <Upload size={20} aria-hidden />
        <span>{dragging ? dropTitle : title}</span>
        <strong>{browseLabel}</strong>
      </div>
      {error && (
        <div id={message} className="af-error" role="alert">
          {error}
        </div>
      )}
    </div>
  );
}

type MenuProps = { trigger: ReactElement; children: ReactNode; align?: 'start' | 'end' };
export function Menu({ trigger, children, align = 'start' }: MenuProps) {
  return (
    <DropdownMenu.Root modal={false}>
      <DropdownMenu.Trigger asChild>{trigger}</DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content className="af-menu" align={align} sideOffset={5} collisionPadding={8}>
          {children}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

type ItemProps = { children: ReactNode; icon?: ReactNode; tone?: 'default' | 'danger'; onSelect: () => void };
export function MenuItem({ children, icon, tone, onSelect }: ItemProps) {
  return (
    <DropdownMenu.Item data-tone={tone} onSelect={onSelect}>
      {icon}
      {children}
    </DropdownMenu.Item>
  );
}

export function MenuSeparator() {
  return <DropdownMenu.Separator className="af-separator" />;
}

export function MenuSub({ label, children }: { label: string; children: ReactNode }) {
  return (
    <DropdownMenu.Sub>
      <DropdownMenu.SubTrigger>
        {label}
        <ChevronRight aria-hidden />
      </DropdownMenu.SubTrigger>
      <DropdownMenu.Portal>
        <DropdownMenu.SubContent className="af-menu" sideOffset={4} collisionPadding={8}>
          {children}
        </DropdownMenu.SubContent>
      </DropdownMenu.Portal>
    </DropdownMenu.Sub>
  );
}

type CheckProps = {
  children: ReactNode;
  checked: boolean;
  keepOpen?: boolean;
  onCheckedChange: (checked: boolean) => void;
};
export function MenuCheck({ children, keepOpen, ...props }: CheckProps) {
  return (
    <DropdownMenu.CheckboxItem {...props} onSelect={keepOpen ? (event) => event.preventDefault() : undefined}>
      {children}
      <DropdownMenu.ItemIndicator>
        <Check size={16} aria-hidden />
      </DropdownMenu.ItemIndicator>
    </DropdownMenu.CheckboxItem>
  );
}

export function AddChip({ children, ...props }: ComponentProps<'button'>) {
  return (
    <button type="button" className="af-add" {...props}>
      <Plus size={15} aria-hidden />
      {children}
    </button>
  );
}

type ChipProps = { label: string; value: ReactNode; menu: ReactNode; removeLabel: string; onRemove: () => void };
export function FilterChip({ label, value, menu, removeLabel, onRemove }: ChipProps) {
  return (
    <span className="af-chip">
      <Menu
        trigger={
          <button type="button" className="af-filter">
            {label}
            <strong>{value}</strong>
            <ChevronDown size={14} aria-hidden />
          </button>
        }
      >
        {menu}
      </Menu>
      {clearButton(removeLabel, onRemove)}
    </span>
  );
}

type BarProps = {
  label: string;
  children?: ReactNode;
  search?: string;
  onSearchChange?: (value: string) => void;
  searchName?: string;
  searchPlaceholder?: string;
  clearSearchLabel?: string;
  active?: boolean;
  clearAllLabel?: string;
  onClearAll?: () => void;
};
export function FilterBar({
  label,
  children,
  search,
  onSearchChange,
  searchName,
  searchPlaceholder,
  clearSearchLabel,
  active,
  clearAllLabel,
  onClearAll,
}: BarProps) {
  return (
    <div role="group" aria-label={label} className="af-bar">
      {onSearchChange && (
        <div className="af-search">
          <Search size={16} aria-hidden />
          <input
            type="search"
            name={searchName}
            placeholder={searchPlaceholder}
            aria-label={searchPlaceholder ?? label}
            value={search ?? ''}
            onChange={(event) => onSearchChange(event.currentTarget.value)}
          />
          {search && clearSearchLabel && clearButton(clearSearchLabel, () => onSearchChange(''))}
        </div>
      )}
      {children}
      {active && onClearAll && (
        <button type="button" className="af-reset" onClick={onClearAll}>
          {clearAllLabel}
        </button>
      )}
    </div>
  );
}
