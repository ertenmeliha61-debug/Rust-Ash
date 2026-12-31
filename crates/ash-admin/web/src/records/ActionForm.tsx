import { useMutation, useQueryClient } from '@tanstack/react-query';
import { type FormEvent, useState } from 'react';

import { AppLink, useConfirm, useKitText } from '@aster/kit';
import { Button, Callout, Dialog, Drawer, JsonView, useLingering, useToast } from '@aster/ui';

import { api, type Called, Failure, type Problem } from '@/lib/api';
import { useSection } from '@/lib/context';
import { fieldsOf, named, reason, sentence } from '@/lib/problems';
import { type ActionDoc, called, type Fields, isFinal, type Json, keyOf, paths, type ResourceDoc, titleOf } from '@/lib/schema';
import { useWords } from '@/lib/words';
import styles from '@/Admin.module.css';

import { begin, check, type Draft, type Drafts, filesFrom, inputFrom, type Wrong } from './form';
import { InputField } from './Inputs';

export interface Target {
  resource: ResourceDoc;
  action: ActionDoc;
  /** What it is about. Creates and some generic actions are about none. */
  record: Fields | null;
}

/** Runs an action, and says what has happened. */
function useCall(onDone?: (called: Called, target: Target) => void) {
  const { t, lang } = useWords();
  const toast = useToast();
  const queries = useQueryClient();
  return useMutation({
    mutationFn: ({ target, input, files = [] }: { target: Target; input: Fields; files?: [string, File][] }) => {
      const { resource, action, record } = target;
      const key = record ? keyOf(resource, record) : null;
      const about = action.about && key ? { [action.about]: Object.values(key)[0] ?? null } : {};
      const goesByKey = action.type === 'update' || action.type === 'destroy';
      const all = { ...input, ...about };
      const of = goesByKey ? (key ?? undefined) : undefined;
      return files.length > 0
        ? api.upload(resource.id, action.name, all, files, of)
        : api.call(resource.id, action.name, all, of);
    },
    onSuccess: (result, { target }) => {
      const { resource, action } = target;
      const record = result.record ?? target.record;
      const values = { action: called(action, lang), name: record ? titleOf(resource, record, lang) : '' };
      const isPlain = action.type === 'update' && action.primary;
      const word = action.type === 'update' && isPlain ? 'done.saved' : (`done.${action.type}` as const);
      toast.ok(t(word === 'done.action' && target.record ? 'done.update' : word, values));
      onDone?.(result, target);
      // A record that is gone does not have to be read again.
      void queries.invalidateQueries({ queryKey: ['records'] });
      void queries.invalidateQueries({ queryKey: ['jobs'] });
    },
  });
}

/**
 * Starts actions: at once when nothing has to be filled in, after a question when it can not be taken back, and
 * otherwise with a form.
 */
export function useActions(onDone?: (called: Called, target: Target) => void) {
  const { t, lang } = useWords();
  const confirm = useConfirm();
  const toast = useToast();
  const [target, setTarget] = useState<Target | null>(null);
  const [value, setValue] = useState<{ title: string; value: Json } | null>(null);
  const done = (result: Called, of: Target) => {
    setTarget(null);
    const isTelling = result.value !== undefined && result.value !== null && result.value !== true;
    if (isTelling) setValue({ title: called(of.action, lang), value: result.value ?? null });
    onDone?.(result, of);
  };
  const call = useCall(done);
  const start = async (next: Target) => {
    const { action, resource, record } = next;
    if (action.inputs.some((input) => input.name !== action.about)) {
      setTarget(next);
      return;
    }
    if (isFinal(action)) {
      const name = record ? titleOf(resource, record, lang) : called(resource, lang);
      const isDestroy = action.type === 'destroy';
      const values = { name, action: called(action, lang) };
      const isSure = await confirm({
        title: t(isDestroy ? 'ask.destroy' : 'ask.final', values),
        body: t('ask.destroyText'),
        confirmLabel: called(action, lang),
        danger: true,
      });
      if (!isSure) return;
    }
    call.mutate({ target: next, input: {} }, { onError: (error) => toast.error(reason(error, t)) });
  };
  const elements = (
    <>
      <ActionForm target={target} onClose={() => setTarget(null)} onDone={done} />
      <Result shown={value} onClose={() => setValue(null)} />
    </>
  );
  const running = call.isPending ? call.variables.target.action.name : null;
  return { start: (next: Target) => void start(next), running, elements };
}

function Result({ shown, onClose }: { shown: { title: string; value: Json } | null; onClose: () => void }) {
  const { t } = useWords();
  const { t: kit } = useKitText();
  const last = useLingering(shown);
  const value = last?.value;
  return (
    <Dialog
      open={shown !== null}
      onClose={onClose}
      title={last?.title ?? ''}
      closeLabel={kit('common.close')}
      footer={<Button onClick={onClose}>{kit('common.close')}</Button>}
    >
      {typeof value === 'object' && value !== null ? (
        <JsonView value={value} label={t('result.title')} copyLabel={t('common.copy')} copiedLabel={t('common.copied')} />
      ) : (
        <p className={styles.result}>{String(value)}</p>
      )}
    </Dialog>
  );
}

/** The form of an action: a dialog when it is short, and otherwise a drawer at the side. */
export function ActionForm({
  target,
  onClose,
  onDone,
}: {
  target: Target | null;
  onClose: () => void;
  onDone: (called: Called, target: Target) => void;
}) {
  const shown = useLingering(target);
  if (!shown) return null;
  // A form that is opened anew has nothing left of the last one.
  const name = `${shown.resource.id}.${shown.action.name}.${JSON.stringify(shown.record && keyOf(shown.resource, shown.record))}`;
  return <Form key={name} target={shown} open={target !== null} onClose={onClose} onDone={onDone} />;
}
function Form({
  target,
  open,
  onClose,
  onDone,
}: {
  target: Target;
  open: boolean;
  onClose: () => void;
  onDone: (called: Called, target: Target) => void;
}) {
  const { resource, action, record } = target;
  const { t, lang } = useWords();
  const { t: kit } = useKitText();
  const [first] = useState(() => begin(action, record));
  const [drafts, setDrafts] = useState<Drafts>(first);
  /** Once somebody has tried to send it, inputs are checked while they are edited. */
  const [tried, setTried] = useState(false);
  /** What the server has said about inputs, until they are changed. */
  const [refused, setRefused] = useState<Record<string, string>>({});
  const call = useCall(onDone);

  const inputs = action.inputs.filter((input) => !record || input.name !== action.about);
  const say = (wrong: Wrong | null) => (wrong ? t(wrong.word, wrong.n === undefined ? {} : { n: wrong.n }) : undefined);
  const errorOf = (name: string) => {
    const input = inputs.find((one) => one.name === name)!;
    return refused[name] ?? (tried ? say(check(input, drafts[name])) : undefined);
  };
  const change = (name: string, draft: Draft) => {
    setDrafts((all) => ({ ...all, [name]: draft }));
    setRefused(({ [name]: _, ...others }) => others);
  };
  const problems = call.error instanceof Failure ? call.error.problems : [];
  /** The inputs of this form that a problem is about. */
  const shownAt = (problem: Problem) => fieldsOf(problem).filter((name) => inputs.some((input) => input.name === name));
  const others = call.error && !(call.error instanceof Failure) ? [reason(call.error, t)] : [];
  const general = [
    ...others,
    ...problems.filter((one) => shownAt(one).length === 0).map((one) => named(one, t)),
  ];

  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = event.currentTarget;
    // The first one that is wrong gets the focus.
    const showWrong = () =>
      requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus());
    setTried(true);
    if (inputs.some((input) => check(input, drafts[input.name]))) return showWrong();
    const input = inputFrom({ ...action, inputs }, drafts, first);
    const files = filesFrom({ ...action, inputs }, drafts);
    if (action.type === 'update' && action.primary && Object.keys(input).length + files.length === 0) return onClose();
    call.mutate(
      { target, input, files },
      {
        onError: (error) => {
          if (!(error instanceof Failure)) return;
          const found = error.problems.flatMap((one) => shownAt(one).map((name) => [name, sentence(one, t)]));
          setRefused(Object.fromEntries(found));
          showWrong();
        },
      },
    );
  };

  const isWide = inputs.length > 2;
  const isDeveloper = useSection('developer');
  const isPlain = action.primary && action.type === 'update';
  // `Add order` does not need to say that it is about orders.
  const isSaid = called(action, lang).toLowerCase().includes(called(resource, lang).toLowerCase());
  const parts = {
    open,
    onClose,
    onSubmit: submit,
    title: called(action, lang),
    description: record ? titleOf(resource, record, lang) : isSaid ? undefined : called(resource, lang),
    closeLabel: kit('common.close'),
    footerNote: isDeveloper ? <AppLink to={paths.works(resource.id, action.name)}>{t('dev.works')}</AppLink> : undefined,
    footer: (
      <>
        <Button onClick={onClose}>{kit('common.cancel')}</Button>
        <Button type="submit" variant={isFinal(action) ? 'danger' : 'primary'} loading={call.isPending}>
          {isPlain ? t('common.save') : called(action, lang)}
        </Button>
      </>
    ),
    children: (
      <div className={styles.form} ref={withoutBrowserChecks}>
        {general.length > 0 ? (
          <Callout tone="bad" role="alert">
            {general.join(' ')}
          </Callout>
        ) : null}
        {inputs.map((input) => (
          <InputField
            key={input.name}
            input={input}
            draft={drafts[input.name] ?? ''}
            onChange={(draft) => change(input.name, draft)}
            error={errorOf(input.name)}
            current={currentOf(resource, record, input.name)}
          />
        ))}
      </div>
    ),
  };
  return isWide ? <Drawer {...parts} size="md" /> : <Dialog {...parts} size="md" />;
}
/** The page says itself what is wrong, in its own language, and at all inputs at once. */
const withoutBrowserChecks = (inside: HTMLElement | null) => {
  inside?.closest('form')?.setAttribute('novalidate', '');
};
/** The record that an input leads to now. */
function currentOf(resource: ResourceDoc, record: Fields | null, input: string): Fields | null {
  const relationship = resource.relationships.find((one) => !one.many && one.attribute === input);
  const related = relationship && record?.[relationship.name];
  return related && typeof related === 'object' && !Array.isArray(related) ? related : null;
}
