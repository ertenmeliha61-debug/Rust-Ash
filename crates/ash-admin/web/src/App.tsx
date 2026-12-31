import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query';
import { DatabaseZap, Lock, UserRoundX } from 'lucide-react';
import { type ReactNode, useEffect, useState } from 'react';
import { createHashRouter, Navigate } from 'react-router';
import { RouterProvider } from 'react-router/dom';

import { Centered, ConfirmProvider, LanguageProvider, PageLoading, useKitText } from '@aster/kit';
import { Button, Card, EmptyState, ToastProvider, TooltipProvider } from '@aster/ui';

import { JobsPage } from '@/jobs/JobsPage';
import { DeveloperPage } from '@/developer';
import { ACCESS_CHANGED, api, Failure } from '@/lib/api';
import { SchemaContext, useSchema } from '@/lib/context';
import { LoadFailed, useTitle } from '@/lib/Notice';
import { paths } from '@/lib/schema';
import { useWords } from '@/lib/words';
import { NoSuchPage } from '@/NoSuchPage';
import { PeoplePage } from '@/people/PeoplePage';
import { RecordPage } from '@/records/RecordPage';
import { ResourcePage } from '@/records/ResourcePage';
import { Shell } from '@/Shell';

function Home() {
  const { t } = useWords();
  const schema = useSchema();
  const ids = schema.domains.flatMap((domain) => domain.resources);
  const first = schema.resources.find((resource) => resource.id === ids[0]);
  if (first) return <Navigate to={paths.list(first)} replace />;
  if (schema.jobs) return <Navigate to={paths.jobs} replace />;
  if (schema.me.sections.includes('developer')) return <Navigate to={paths.developer} replace />;
  if (schema.me.owner) return <Navigate to={paths.people} replace />;
  const hasNone = schema.me.sections.length === 0;
  return (
    <Centered>
      <EmptyState icon={<DatabaseZap />} title={t(hasNone ? 'home.noSections' : 'home.empty')}>
        {t(hasNone ? 'home.noSectionsText' : 'home.emptyText')}
      </EmptyState>
    </Centered>
  );
}
// Their calls would be refused as well.
const Jobs = () => (useSchema().jobs ? <JobsPage /> : <NoSuchPage />);
const People = () => (useSchema().me.owner ? <PeoplePage /> : <NoSuchPage />);
const makeRouter = () =>
  createHashRouter([
    {
      path: '/',
      Component: Shell,
      children: [
        { index: true, Component: Home },
        { path: 'jobs', Component: Jobs },
        { path: 'permissions', Component: People },
        { path: 'developer', element: <DeveloperPage view="map" /> },
        { path: 'developer/data', element: <DeveloperPage view="data" /> },
        { path: 'developer/action/:action', element: <DeveloperPage view="action" /> },
        { path: 'developer/action/:action/fields', element: <DeveloperPage view="fields" /> },
        { path: 'r/:resource', Component: ResourcePage },
        { path: 'r/:resource/:key', Component: RecordPage },
        { path: '*', Component: NoSuchPage },
      ],
    },
  ]);

/** Reads what there is, and then shows the pages. Whoever may not see them gets to know why. */
function Gate() {
  const { t } = useWords();
  const [router] = useState(makeRouter);
  const schema = useQuery({
    queryKey: ['schema'],
    queryFn: ({ signal }) => api.schema(signal),
    // Read again when somebody comes back, since a section can have been given or taken away.
    staleTime: 30_000,
  });
  const { refetch } = schema;
  useEffect(() => {
    const read = () => void refetch();
    window.addEventListener(ACCESS_CHANGED, read);
    return () => window.removeEventListener(ACCESS_CHANGED, read);
  }, [refetch]);
  const { error } = schema;
  if (error instanceof Failure && error.status === 401) {
    return (
      <Door
        title={t('signIn.title')}
        icon={<Lock />}
        app={error.title}
        action={
          error.signIn ? (
            <Button asChild variant="primary">
              <a href={error.signIn}>{t('signIn.go')}</a>
            </Button>
          ) : null
        }
      >
        {error.title && error.signIn ? t('signIn.text', { title: error.title }) : t('signIn.textAlone')}
      </Door>
    );
  }
  if (error instanceof Failure && error.status === 403) {
    return (
      <Door title={t('notStaff.title')} icon={<UserRoundX />} app={null}>
        {t('notStaff.text')}
      </Door>
    );
  }
  if (!schema.data) {
    if (!error) return <PageLoading />;
    return (
      <Centered>
        <LoadFailed error={error} busy={schema.isFetching} onRetry={() => void refetch()} />
      </Centered>
    );
  }
  return (
    <SchemaContext value={schema.data}>
      <RouterProvider router={router} />
    </SchemaContext>
  );
}
function Door({
  title,
  icon,
  app,
  action,
  children,
}: {
  title: string;
  icon: ReactNode;
  app: string | null;
  action?: ReactNode;
  children: ReactNode;
}) {
  useTitle(title, app ?? '');
  return (
    <Centered>
      <Card>
        <EmptyState icon={icon} title={title} actions={action}>
          {children}
        </EmptyState>
      </Card>
    </Centered>
  );
}

function Toasts({ children }: { children: ReactNode }) {
  const { t } = useKitText();
  return <ToastProvider closeLabel={t('common.close')}>{children}</ToastProvider>;
}
export function App() {
  const [queries] = useState(
    () => new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 5_000 }, mutations: { retry: false } } }),
  );
  return (
    <LanguageProvider>
      <QueryClientProvider client={queries}>
        <TooltipProvider delayDuration={350} skipDelayDuration={200}>
          <Toasts>
            <ConfirmProvider>
              <Gate />
            </ConfirmProvider>
          </Toasts>
        </TooltipProvider>
      </QueryClientProvider>
    </LanguageProvider>
  );
}
