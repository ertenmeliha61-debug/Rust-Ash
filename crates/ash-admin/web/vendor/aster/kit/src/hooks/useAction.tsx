import { type QueryKey, useMutation, useQueryClient } from '@tanstack/react-query';
import { type ReactNode } from 'react';

import { useToast } from '@aster/ui';

import { errorCode, errorText } from '../errors';
import { useKitText } from '../text';

export interface ActionOptions<TVars, TData> {
  /** What to say when it worked; nothing is said without it. */
  success?: (data: TData, vars: TVars) => ReactNode;
  /** What the change made stale; every query by default. */
  invalidate?: readonly QueryKey[];
  /** Also refresh when the server records the attempt before it can fail. */
  invalidateOnError?: boolean;
  /** After the caches were invalidated: navigate, close a dialog. */
  onDone?: (data: TData, vars: TVars) => void;
  /**
   * The application's own words for a failure it knows more about than its
   * code says ("someone changed this item meanwhile" for `aborted`); what it
   * returns is said in place of the kit's sentence, nothing returned leaves
   * the kit's.
   */
  error?: (err: unknown, vars: TVars) => ReactNode | undefined;
  /** Says nothing when it fails: the caller shows the error itself (`action.error`). */
  quietError?: boolean;
}

/**
 * A change sent to the API: a mutation that says what happened in a toast
 * (the error in the user's language, with what the server said) and
 * refreshes what the change touched.
 *
 *   const rename = useAction((title: string) => api.call('shop.v1.Orders/Rename', { id, title }), {
 *     success: () => t('orders.renamed'),
 *     invalidate: [['orders']],
 *   });
 *   <Button loading={rename.isPending} onClick={() => rename.mutate(title)} />
 */
export function useAction<TVars = void, TData = unknown>(
  fn: (vars: TVars) => Promise<TData>,
  options: ActionOptions<TVars, TData> = {},
) {
  const { t, tx } = useKitText();
  const toast = useToast();
  const queryClient = useQueryClient();
  const invalidate = () =>
    options.invalidate
      ? Promise.all(options.invalidate.map((queryKey) => queryClient.invalidateQueries({ queryKey })))
      : queryClient.invalidateQueries();
  return useMutation({
    mutationFn: fn,
    onSuccess: async (data, vars) => {
      const message = options.success?.(data, vars);
      if (message) toast.ok(message);
      await invalidate();
      options.onDone?.(data, vars);
    },
    onError: async (err, vars) => {
      if (!options.quietError) {
        toast.error(
          options.error?.(err, vars) ??
            `${tx(`error.${errorCode(err)}`, undefined, t('error.unknown'))}: ${errorText(err)}`,
        );
      }
      if (options.invalidateOnError) await invalidate();
    },
  });
}
