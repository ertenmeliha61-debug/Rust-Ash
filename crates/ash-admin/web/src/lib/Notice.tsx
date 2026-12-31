import { useEffect } from 'react';

import { Callout, Button } from '@aster/ui';

import { reason } from './problems';
import { useWords } from './words';
import styles from '@/Admin.module.css';

/** Why something could not be loaded, and the way to try it again. */
export function LoadFailed({ error, onRetry, busy }: { error: unknown; onRetry: () => void; busy: boolean }) {
  const { t } = useWords();
  return (
    <Callout tone="bad" role="alert">
      <span className={styles.failed}>
        {reason(error, t)}
        <Button size="sm" loading={busy} onClick={onRetry}>
          {t('common.tryAgain')}
        </Button>
      </span>
    </Callout>
  );
}
export function useTitle(...parts: string[]) {
  const title = parts.filter(Boolean).join(' · ');
  useEffect(() => {
    document.title = title;
  }, [title]);
}
