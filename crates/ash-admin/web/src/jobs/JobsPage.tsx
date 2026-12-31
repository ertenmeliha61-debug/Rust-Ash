import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { CalendarClock, CircleCheck, Hourglass, ServerOff } from 'lucide-react';
import { useSearchParams } from 'react-router';

import { Page, Panel, TimeAgo, useAction, useConfirm, useKitText, useMediaQuery } from '@aster/kit';
import {
  Badge,
  Button,
  Card,
  type Column,
  DataTable,
  Drawer,
  EmptyState,
  JsonView,
  Loading,
  PageHeader,
  Pager,
  PropertyList,
  Tabs,
  useLingering,
  Well,
} from '@aster/ui';

import { api, type Group, type Job, type JobsDoc, type JobState, type Schedule } from '@/lib/api';
import { useSchema, useSection } from '@/lib/context';
import { LoadFailed, useTitle } from '@/lib/Notice';
import { reason } from '@/lib/problems';
import { keyOf, nameOf, paths } from '@/lib/schema';
import { momentText } from '@/lib/values';
import { useWords } from '@/lib/words';
import { AppLink } from '@aster/kit';
import styles from '@/Admin.module.css';

const STATES = ['waiting', 'running', 'dead', 'done', 'cancelled'] as const;
const SIZE = 25;
/** While the page is visible, it is read again this often. */
const EVERY = 4000;

type Named = Pick<Job, 'resource' | 'resource_labels' | 'action' | 'action_labels'>;
function useNames() {
  const { lang } = useWords();
  const last = (name: string) => name.split(/[.:]/).pop() ?? name;
  return {
    action: (one: Named) => nameOf(one.action_labels, one.action, lang),
    resource: (one: Named) => nameOf(one.resource_labels, last(one.resource), lang),
  };
}

export function JobsPage() {
  const { t } = useWords();
  const { title } = useSchema();
  const [params, setParams] = useSearchParams();
  useTitle(t('nav.jobs'), title);
  const asked = STATES.find((state) => state === params.get('state'));
  const page = Math.max(1, Number(params.get('page')) || 1);
  // Failed jobs are why most people come here, so the page opens with them when there are some.
  const first = useQuery({ queryKey: ['jobs', 'first'], queryFn: ({ signal }) => api.jobs('dead', 0, 1, signal) });
  const state: JobState = asked ?? (first.data && first.data.counts.dead === 0 ? 'waiting' : 'dead');
  const found = useQuery({
    queryKey: ['jobs', state, page],
    queryFn: ({ signal }) => api.jobs(state, page - 1, SIZE, signal),
    refetchInterval: EVERY,
    placeholderData: keepPreviousData,
    enabled: asked !== undefined || !first.isPending,
  });
  const set = (values: Record<string, string>) =>
    setParams(
      (all) => {
        Object.entries(values).forEach(([name, value]) => (value ? all.set(name, value) : all.delete(name)));
        return all;
      },
      { replace: true },
    );
  const jobs = found.data;
  const id = params.get('job');
  return (
    <>
      <PageHeader sticky="edge" title={t('nav.jobs')} />
      <Page>
        {found.error ? (
          <LoadFailed error={found.error} busy={found.isFetching} onRetry={() => void found.refetch()} />
        ) : null}
        {jobs && !jobs.queue ? (
          <Card>
            <EmptyState icon={<ServerOff />} title={t('jobs.noQueue')}>
              {t('jobs.noQueueText')}
            </EmptyState>
          </Card>
        ) : found.error && !jobs ? null : (
          <Card padding="none">
            <Well className={styles.index}>
              <div className={styles.views}>
                <Tabs
                  size="sm"
                  variant="pills"
                  label={t('nav.jobs')}
                  value={state}
                  onChange={(next) => set({ state: next, page: '' })}
                  items={STATES.filter((one) => jobs?.complete || !['done', 'cancelled'].includes(one)).map((one) => ({
                    value: one,
                    label: t(`jobs.${one}`),
                    count: one === 'done' || one === 'cancelled' ? undefined : jobs?.counts[one],
                  }))}
                />
              </div>
              {jobs && !jobs.complete && state !== 'dead' ? (
                <Groups state={state} groups={jobs.groups} />
              ) : (
                <JobTable
                  state={state}
                  jobs={jobs?.jobs}
                  isOld={found.isPlaceholderData}
                  onOpen={(job) => set({ job: job.id })}
                />
              )}
              {page > 1 || jobs?.more ? (
                <div className={styles.pages}>
                  <Pager
                    page={page - 1}
                    pageCount={jobs?.more ? page + 1 : page}
                    onPage={(next) => set({ page: next > 0 ? String(next + 1) : '' })}
                    status={t('page.number', { n: page })}
                    previousLabel={t('page.previous')}
                    nextLabel={t('page.next')}
                  />
                </div>
              ) : null}
            </Well>
          </Card>
        )}
        {jobs && jobs.schedules.length > 0 ? <Schedules jobs={jobs} /> : null}
      </Page>
      <JobDrawer id={id} onClose={() => set({ job: '' })} />
    </>
  );
}

function JobTable({
  state,
  jobs,
  isOld,
  onOpen,
}: {
  state: JobState;
  jobs: Job[] | undefined;
  isOld: boolean;
  onOpen: (job: Job) => void;
}) {
  const { t, lang } = useWords();
  const names = useNames();
  const phone = useMediaQuery('(max-width: 640px)');
  const time = {
    waiting: 'jobs.runsAt',
    running: 'jobs.started',
    dead: 'jobs.failedAt',
    done: 'jobs.finished',
    cancelled: 'jobs.finished',
  } as const;
  const at = (job: Job) =>
    state === 'waiting' ? job.run_at : state === 'running' ? job.started_at : (job.finished_at ?? job.started_at);
  const columns: Column<Job>[] = [
    {
      id: 'job',
      header: t('jobs.job'),
      nowrap: !phone,
      cell: (job) => (
        <span className={styles.job}>
          <span className={styles.name}>{names.action(job)}</span>
          {phone && job.error ? (
            <span className={styles.shortError}>{job.error}</span>
          ) : (
            <span className={styles.quiet}>{names.resource(job)}</span>
          )}
        </span>
      ),
    },
    {
      id: 'error',
      header: t('jobs.error'),
      truncate: true,
      cellTitle: (job) => job.error ?? undefined,
      cell: (job) => (job.error ? <span className={styles.bad}>{job.error}</span> : <span className={styles.quiet}>—</span>),
    },
    {
      id: 'attempts',
      header: t('jobs.attempts'),
      nowrap: true,
      cell: (job) => t('jobs.attemptsOf', { n: job.attempts, max: job.max_attempts }),
    },
    { id: 'at', header: t(time[state]), nowrap: true, cell: (job) => <TimeAgo at={at(job)} key={lang} /> },
  ];
  const hidden = new Set<string>();
  // A job that waits has an error when it was tried before.
  if (state !== 'dead' && !jobs?.some((job) => job.error)) hidden.add('error');
  if (phone) ['error', 'attempts', ...(state === 'dead' ? ['at'] : [])].forEach((id) => hidden.add(id));
  const actions = useJobActions();
  return (
    <DataTable
      label={t(`jobs.${state}`)}
      columns={columns}
      hiddenColumns={hidden}
      rows={jobs ?? []}
      rowKey={(job) => job.id}
      loading={jobs === undefined || (isOld && jobs[0]?.state !== state)}
      onRowClick={onOpen}
      rowActionsLabel={t('common.actions')}
      rowActions={
        state === 'dead' || state === 'waiting'
          ? (job) => (
              <Button
                size="sm"
                loading={actions.busy === job.id}
                onClick={(event) => {
                  event.stopPropagation();
                  if (state === 'dead') actions.retry(job);
                  else void actions.cancel(job);
                }}
              >
                {t(state === 'dead' ? 'jobs.retry' : 'jobs.cancel')}
              </Button>
            )
          : undefined
      }
      empty={<NoJobs state={state} />}
    />
  );
}
function NoJobs({ state }: { state: JobState }) {
  const { t } = useWords();
  return (
    <EmptyState
      size="sm"
      icon={state === 'dead' ? <CircleCheck /> : <Hourglass />}
      title={t(`jobs.empty.${state}`)}
    >
      {state === 'dead' || state === 'waiting' ? t(`jobs.emptyText.${state}`) : null}
    </EmptyState>
  );
}

function useJobActions(onDone?: () => void) {
  const { t } = useWords();
  const confirm = useConfirm();
  const names = useNames();
  const options = {
    invalidate: [['jobs']],
    invalidateOnError: true,
    error: (error: unknown) => reason(error, t),
    onDone,
  };
  const retry = useAction((job: Job) => api.retry(job.id), {
    ...options,
    success: (_, job) => t('jobs.retried', { name: names.action(job) }),
  });
  const cancel = useAction((job: Job) => api.cancel(job.id), {
    ...options,
    success: (_, job) => t('jobs.cancelledNow', { name: names.action(job) }),
  });
  return {
    busy: retry.isPending ? retry.variables.id : cancel.isPending ? cancel.variables.id : null,
    retry: (job: Job) => retry.mutate(job),
    cancel: async (job: Job) => {
      const isSure = await confirm({
        title: t('jobs.askCancel', { name: names.action(job) }),
        body: t('jobs.askCancelText'),
        confirmLabel: t('jobs.cancel'),
        danger: true,
      });
      if (isSure) cancel.mutate(job);
    },
  };
}

/** How many jobs there are of each action, for a queue that does not list them. */
function Groups({ state, groups }: { state: JobState; groups: Group[] }) {
  const { t } = useWords();
  const names = useNames();
  const count = (group: Group) => (state === 'running' ? group.running : group.waiting);
  return (
    <DataTable
      label={t(`jobs.${state}`)}
      rows={groups.filter((group) => count(group) > 0)}
      rowKey={(group) => `${group.resource}.${group.action}:${group.trigger}`}
      columns={[
        {
          id: 'job',
          header: t('jobs.job'),
          cell: (group) => (
            <span className={styles.job}>
              <span className={styles.name}>{names.action(group)}</span>
              <span className={styles.quiet}>{names.resource(group)}</span>
            </span>
          ),
        },
        { id: 'count', header: t('jobs.count'), numeric: true, cell: count },
        ...(state === 'waiting'
          ? [{ id: 'next', header: t('jobs.next'), nowrap: true, cell: (group: Group) => <TimeAgo at={group.next} /> }]
          : []),
      ]}
      empty={<NoJobs state={state} />}
    />
  );
}

function Schedules({ jobs }: { jobs: JobsDoc }) {
  const { t, lang, locale } = useWords();
  const confirm = useConfirm();
  const names = useNames();
  const phone = useMediaQuery('(max-width: 640px)');
  const run = useAction((schedule: Schedule) => api.run(schedule), {
    invalidate: [['jobs']],
    success: (_, schedule) => t('jobs.started.now', { name: names.action(schedule) }),
    error: (error) => reason(error, t),
  });
  const ask = async (schedule: Schedule) => {
    const isSure = await confirm({
      title: t('jobs.askRun', { name: names.action(schedule) }),
      body: t('jobs.askRunText'),
      confirmLabel: t('jobs.runNow'),
    });
    if (isSure) run.mutate(schedule);
  };
  const isDeveloper = useSection('developer');
  const keyOfSchedule = (one: Schedule) => `${one.resource}.${one.action}:${one.name}`;
  const columns: Column<Schedule>[] = [
    {
      id: 'job',
      header: t('jobs.job'),
      cell: (one) => (
        <span className={styles.job}>
          <span className={styles.name}>
            {isDeveloper ? (
              <AppLink to={paths.works(one.resource, one.action)} quiet title={t('dev.works')}>
                {names.action(one)}
              </AppLink>
            ) : (
              names.action(one)
            )}
          </span>
          <span className={styles.quiet}>
            {phone ? nameOf(one.title, one.name, lang) : names.resource(one)}
          </span>
        </span>
      ),
    },
    {
      id: 'when',
      header: t('jobs.when'),
      cell: (one) => (
        <span className={styles.job}>
          <span>{nameOf(one.title, one.name, lang)}</span>
          {one.timezone ? <span className={styles.quiet}>{one.timezone}</span> : null}
        </span>
      ),
    },
    {
      id: 'next',
      header: t('jobs.next'),
      nowrap: true,
      cell: (one) => (one.next ? momentText(one.next, locale) : '—'),
    },
    {
      id: 'last',
      header: t('jobs.last'),
      nowrap: true,
      cell: (one) =>
        one.last === null ? (
          <span className={styles.quiet}>{t('jobs.never')}</span>
        ) : (
          <span className={styles.last} title={one.error ?? undefined}>
            <TimeAgo at={one.last} />
            {one.worked === false ? <Badge tone="bad">{t('jobs.failedLast')}</Badge> : null}
          </span>
        ),
    },
  ];
  return (
    <Panel flush title={t('jobs.schedules')} icon={<CalendarClock />}>
      <DataTable
        label={t('jobs.schedules')}
        columns={columns}
        hiddenColumns={new Set(phone ? ['when', 'next', 'last'] : [])}
        rows={jobs.schedules}
        rowKey={keyOfSchedule}
        rowActionsLabel={t('common.actions')}
        rowActions={(one) =>
          one.can_run ? (
            <Button
              size="sm"
              loading={run.isPending && keyOfSchedule(run.variables) === keyOfSchedule(one)}
              onClick={() => void ask(one)}
            >
              {t('jobs.runNow')}
            </Button>
          ) : null
        }
      />
    </Panel>
  );
}

function JobDrawer({ id, onClose }: { id: string | null; onClose: () => void }) {
  const { t, locale } = useWords();
  const { t: kit } = useKitText();
  const names = useNames();
  const { resources } = useSchema();
  const shown = useLingering(id);
  const actions = useJobActions(onClose);
  const isDeveloper = useSection('developer');
  const found = useQuery({
    queryKey: ['jobs', 'one', shown],
    queryFn: ({ signal }) => api.job(shown!, signal),
    enabled: shown !== null && shown !== undefined,
  });
  if (!shown) return null;
  const job = found.data?.job;
  const resource = resources.find((one) => one.id === job?.resource);
  const key = resource && job?.key ? keyOf(resource, job.key) : null;
  const time = (at: string | null) => (at ? momentText(at, locale) : undefined);
  const action = job?.state === 'dead' ? 'retry' : job?.state === 'waiting' ? 'cancel' : null;
  return (
    <Drawer
      open={id !== null}
      onClose={onClose}
      title={job ? names.action(job) : t('jobs.job')}
      description={job ? names.resource(job) : undefined}
      closeLabel={kit('common.close')}
      footerNote={
        job && isDeveloper ? <AppLink to={paths.works(job.resource, job.action)}>{t('dev.works')}</AppLink> : undefined
      }
      footer={
        job && action ? (
          <Button
            variant={action === 'retry' ? 'primary' : 'danger'}
            loading={actions.busy === job.id}
            onClick={() => (action === 'retry' ? actions.retry(job) : void actions.cancel(job))}
          >
            {t(`jobs.${action}`)}
          </Button>
        ) : undefined
      }
    >
      {found.error ? (
        <LoadFailed error={found.error} busy={found.isFetching} onRetry={() => void found.refetch()} />
      ) : !job ? (
        <Loading label={kit('common.loading')} />
      ) : (
        <div className={styles.form}>
          {job.error ? <p className={styles.error}>{job.error}</p> : null}
          <PropertyList
            columns={1}
            layout="table"
            emptyText="—"
            items={[
              { label: t('jobs.attempts'), value: t('jobs.attemptsOf', { n: job.attempts, max: job.max_attempts }) },
              ...(job.state === 'waiting'
                ? [{ label: t(job.error ? 'jobs.triedAgain' : 'jobs.runsAt'), value: time(job.run_at) }]
                : []),
              { label: t('jobs.added'), value: time(job.inserted_at) },
              { label: t('jobs.started'), value: time(job.started_at) },
              ...(job.finished_at ? [{ label: t('jobs.finished'), value: time(job.finished_at) }] : []),
              ...(resource && key
                ? [
                    {
                      label: t('jobs.record'),
                      value: <AppLink to={paths.record(resource, key)}>{String(Object.values(key)[0])}</AppLink>,
                    },
                  ]
                : []),
            ]}
          />
          {job.input ? (
            <JsonView
              value={job.input}
              title={t('jobs.input')}
              label={t('jobs.input')}
              copyLabel={t('common.copy')}
              copiedLabel={t('common.copied')}
            />
          ) : job.hidden_input ? (
            <p className={styles.quiet}>{t('jobs.hiddenInput')}</p>
          ) : null}
        </div>
      )}
    </Drawer>
  );
}
