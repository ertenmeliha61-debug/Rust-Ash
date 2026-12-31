import { createContext, type ReactNode, use, useCallback, useMemo, useRef, useState } from 'react';

import { ConfirmDialog, InlineCode } from '@aster/ui';

import { useKitText } from '../text';

export interface ConfirmOptions {
  title: ReactNode;
  body?: ReactNode;
  confirmLabel?: ReactNode;
  /** Something that cannot be undone. */
  danger?: boolean;
  icon?: ReactNode;
  /** The confirm button stays off until exactly this is typed. */
  typeToConfirm?: string;
  /** A line beside the buttons, e.g. that it cannot be undone. */
  note?: ReactNode;
}

type Ask = (options: ConfirmOptions) => Promise<boolean>;

const ConfirmContext = createContext<Ask | null>(null);

/**
 * Asks before something happens, from anywhere:
 *
 *   const confirm = useConfirm();
 *   if (await confirm({ title: t('orders.deleteTitle'), danger: true, typeToConfirm: name })) remove.mutate();
 */
export function useConfirm(): Ask {
  const ask = use(ConfirmContext);
  if (!ask) throw new Error('useConfirm needs a <ConfirmProvider> above it');
  return ask;
}

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const { t } = useKitText();
  const [options, setOptions] = useState<ConfirmOptions | null>(null);
  const [open, setOpen] = useState(false);
  const answer = useRef<(ok: boolean) => void>(undefined);

  const ask = useCallback<Ask>((next) => {
    answer.current?.(false); // a second question replaces the first
    setOptions(next);
    setOpen(true);
    return new Promise<boolean>((resolve) => {
      answer.current = resolve;
    });
  }, []);

  const settle = (ok: boolean) => {
    setOpen(false);
    answer.current?.(ok);
    answer.current = undefined;
  };

  const value = useMemo(() => ask, [ask]);
  return (
    <ConfirmContext value={value}>
      {children}
      <ConfirmDialog
        open={open}
        title={options?.title ?? ''}
        closeLabel={t('common.close')}
        danger={options?.danger}
        icon={options?.icon}
        typeToConfirm={options?.typeToConfirm}
        typeLabel={
          options?.typeToConfirm ? (
            <TypeLabel template={t('confirm.type')} text={options.typeToConfirm} />
          ) : undefined
        }
        note={options?.note}
        confirmLabel={options?.confirmLabel ?? t('common.confirm')}
        cancelLabel={t('common.cancel')}
        onCancel={() => settle(false)}
        onConfirm={() => settle(true)}
      >
        {options?.body}
      </ConfirmDialog>
    </ConfirmContext>
  );
}

/** "Type {text} to confirm", with the text to type set apart. */
function TypeLabel({ template, text }: { template: string; text: string }) {
  const at = template.indexOf('{text}');
  if (at < 0) return <>{template}</>;
  return (
    <>
      {template.slice(0, at)}
      <InlineCode>{text}</InlineCode>
      {template.slice(at + '{text}'.length)}
    </>
  );
}
