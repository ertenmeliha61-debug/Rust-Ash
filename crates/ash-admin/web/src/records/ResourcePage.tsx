import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { MoreHorizontal, Plus, SearchX, Workflow } from 'lucide-react';
import { useEffect, useMemo, useRef } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router';

import { COMPACT, Page, urlCodecs, useMediaQuery, useTableQuery, useUrlState } from '@aster/kit';
import {
  Button,
  Card,
  DataTable,
  EmptyState,
  FilterBar,
  IconButton,
  Menu,
  MenuItem,
  PageHeader,
  Pager,
  Pagination,
  Tabs,
  Well,
} from '@aster/ui';

import { api } from '@/lib/api';
import { useResource, useSchema, useSection } from '@/lib/context';
import { ResourceIcon } from '@/lib/icons';
import { LoadFailed, useTitle } from '@/lib/Notice';
import { type ActionDoc, called, isAboutRecord, keyOf, paths, type ResourceDoc } from '@/lib/schema';
import { useWords } from '@/lib/words';
import styles from '@/Admin.module.css';

import { useActions } from './ActionForm';
import { columnsOf, mainDate } from './columns';
import { FilterChips, filterFields, filterOf, urlFields } from './filters';
import { NoSuchPage } from '@/NoSuchPage';

export function ResourcePage() {
  const { resource: id } = useParams();
  const resource = useResource(id);
  // The state of one list has nothing to do with that of the next.
  return resource ? <Listing key={resource.id} resource={resource} /> : <NoSuchPage />;
}

const SIZES = [25, 50, 100];

function Listing({ resource }: { resource: ResourceDoc }) {
  const words = useWords();
  const { t, lang, locale } = words;
  const schema = useSchema();
  const navigate = useNavigate();
  const phone = useMediaQuery('(max-width: 640px)');
  const compact = useMediaQuery(COMPACT);
  const [params, setParams] = useSearchParams();
  const isDeveloper = useSection('developer');
  const name = called(resource, lang);
  useTitle(name, schema.title);

  const view = resource.views.find((one) => one.name === params.get('view')) ?? resource.views[0];
  const fields = useMemo(() => filterFields(resource), [resource]);
  const { columns, fields: wanted } = useMemo(
    () => columnsOf(resource, schema.resources, words, { most: phone ? 3 : compact ? 5 : 7 }),
    [resource, schema.resources, words, phone, compact],
  );
  const made = mainDate(resource);
  const newest = made?.sortable ? made : undefined;
  const query = useTableQuery({
    pageSize: 25,
    pageSizes: SIZES,
    // A read action of its own can have an order of its own.
    sort: view?.primary && newest ? { column: newest.name, direction: 'desc' } : null,
    sortColumns: columns.filter((column) => column.sortable).map((column) => column.id),
    filters: useMemo(() => urlFields(fields), [fields]),
  });
  const { page, pageSize, search, sort, filters } = query.params;
  const [after, setAfter] = useUrlState('after', urlCodecs.string, '');
  const byOffset = view?.by_offset ?? true;
  const request = {
    resource: resource.id,
    view: view?.name,
    filter: filterOf(fields, filters),
    search: search || undefined,
    sort: sort ? `${sort.direction === 'desc' ? '-' : ''}${sort.column}` : undefined,
    fields: wanted,
    page: page - 1,
    size: pageSize,
    after: byOffset ? undefined : after || undefined,
  };
  // Where the next page begins means nothing in another order or with another filter.
  const order = JSON.stringify([request.filter, search, sort]);
  const known = useRef(order);
  useEffect(() => {
    if (known.current === order) return;
    known.current = order;
    setAfter('');
  }, [order, setAfter]);
  const list = useQuery({
    queryKey: ['records', resource.id, 'list', request],
    queryFn: ({ signal }) => api.list(request, signal),
    placeholderData: keepPreviousData,
    enabled: view !== undefined,
  });
  const records = list.data?.records ?? [];
  const total = list.data?.count ?? null;

  const actions = useActions((result, target) => {
    const key = target.action.type === 'create' && result.record ? keyOf(resource, result.record) : null;
    if (key) void navigate(paths.record(resource, key));
  });
  const own = resource.actions.filter((action) => !isAboutRecord(action));
  const [first, ...rest] = own.sort((a, b) => rank(a) - rank(b));
  const start = (action: ActionDoc) => actions.start({ resource, action, record: null });

  // The command palette leads here with the action to start.
  const wantedAction = params.get('do');
  const latest = useRef(start);
  latest.current = start;
  useEffect(() => {
    if (!wantedAction) return;
    const action = resource.actions.find((one) => one.name === wantedAction && !isAboutRecord(one));
    setParams(
      (all) => {
        all.delete('do');
        return all;
      },
      { replace: true },
    );
    if (action) latest.current(action);
  }, [wantedAction, resource, setParams]);

  const canSearch = resource.title.some((title) =>
    fields.some(({ field }) => field.name === title && ['string', 'ci_string', 'integer'].includes(field.type.kind)),
  );
  const isEmpty = list.isSuccess && records.length === 0 && !query.active && page === 1 && !after;
  const isShort = total !== null ? total <= SIZES[0]! : !list.data?.more && page === 1 && !after;

  return (
    <>
      <PageHeader
        sticky="edge"
        title={name}
        actions={
          view && (first || isDeveloper) ? (
            <>
              {rest.length > 0 || isDeveloper ? (
                <Menu
                  align="end"
                  trigger={<IconButton variant="secondary" label={t('common.more')} icon={<MoreHorizontal />} />}
                >
                  {rest.map((action) => (
                    <MenuItem key={action.name} onSelect={() => start(action)}>
                      {called(action, lang)}
                    </MenuItem>
                  ))}
                  {isDeveloper ? (
                    <MenuItem icon={<Workflow />} onSelect={() => void navigate(paths.works(resource.id, view.name))}>
                      {t('dev.works')}
                    </MenuItem>
                  ) : null}
                </Menu>
              ) : null}
              {first ? <Button
                variant={first.type === 'create' ? 'primary' : 'secondary'}
                icon={first.type === 'create' ? <Plus /> : undefined}
                loading={actions.running === first.name}
                onClick={() => start(first)}
              >
                {called(first, lang)}
              </Button> : null}
            </>
          ) : null
        }
      />
      <Page>
        {list.error ? (
          <LoadFailed error={list.error} busy={list.isFetching} onRetry={() => void list.refetch()} />
        ) : null}
        {view === undefined && own.length > 0 ? (
          // Without records, what is left are the actions.
          <Card padding="none">
            {own.map((action) => (
              <div key={action.name} className={styles.runs}>
                <span className={styles.name}>{called(action, lang)}</span>
                <Button size="sm" loading={actions.running === action.name} onClick={() => start(action)}>
                  {t('common.run')}
                </Button>
              </div>
            ))}
          </Card>
        ) : view === undefined ? (
          <Card>
            <EmptyState icon={<ResourceIcon resource={resource} />} title={t('list.noView')}>
              {t('list.noViewText')}
            </EmptyState>
          </Card>
        ) : isEmpty && resource.views.length === 1 ? (
          <Card>
            <EmptyState icon={<ResourceIcon resource={resource} />} title={t('list.empty', { name })}>
              {t('list.emptyText')}
            </EmptyState>
          </Card>
        ) : list.error && !list.data ? null : (
          <Card padding="none">
            <Well className={styles.index}>
              {resource.views.length > 1 ? (
                <div className={styles.views}>
                  <Tabs
                    size="sm"
                    variant="pills"
                    label={name}
                    value={view.name}
                    onChange={(next) =>
                      setParams((all) => {
                        ['page', 'after'].forEach((one) => all.delete(one));
                        if (next === resource.views[0]!.name) all.delete('view');
                        else all.set('view', next);
                        return all;
                      })
                    }
                    items={resource.views.map((one) => ({
                      value: one.name,
                      label: one.primary ? t('common.all') : called(one, lang),
                    }))}
                  />
                </div>
              ) : null}
              {canSearch || fields.length > 0 ? (
                <div className={styles.filters}>
                  <FilterBar
                    label={t('list.filter')}
                    {...(canSearch
                      ? {
                          ...query.searchProps,
                          searchName: 'q',
                          searchPlaceholder: t('list.search', { names: name }),
                          clearSearchLabel: t('common.clear'),
                        }
                      : {})}
                    active={query.active}
                    onClearAll={query.clearFilters}
                    clearAllLabel={t('list.clearAll')}
                  >
                    <FilterChips fields={fields} filters={filters} onChange={query.setFilter} />
                  </FilterBar>
                </div>
              ) : null}
              <DataTable
                label={name}
                columns={columns}
                rows={records}
                rowKey={(record) => JSON.stringify(keyOf(resource, record) ?? record)}
                loading={list.isPending}
                refreshing={list.isPlaceholderData}
                {...query.tableProps}
                onRowClick={(record) => {
                  const key = keyOf(resource, record);
                  if (key) void navigate(paths.record(resource, key));
                }}
                empty={
                  <EmptyState size="sm" icon={<SearchX />} title={t('list.noMatch')}>
                    {query.active ? t('list.noMatchText') : null}
                  </EmptyState>
                }
              />
              {isShort || records.length === 0 ? null : total !== null ? (
                <div className={styles.pages}>
                  <Pagination
                    {...query.paginationProps}
                    total={total}
                    variant={phone ? 'compact' : 'full'}
                    label={t('page.label')}
                    pageSizeLabel={t('page.size')}
                    rangeLabel={(from, to, all) => t('page.range', { from, to, total: all })}
                    pageLabel={(n) => t('page.number', { n })}
                    previousLabel={t('page.previous')}
                    nextLabel={t('page.next')}
                    formatNumber={(n) => new Intl.NumberFormat(locale).format(n)}
                  />
                </div>
              ) : byOffset ? (
                <div className={styles.pages}>
                  <Pager
                    page={page - 1}
                    pageCount={list.data?.more ? page + 1 : page}
                    onPage={(next) => query.setPage(next + 1)}
                    status={t('page.number', { n: page })}
                    previousLabel={t('page.previous')}
                    nextLabel={t('page.next')}
                  />
                </div>
              ) : list.data?.more && list.data.after ? (
                <div className={styles.pages}>
                  <Button size="sm" onClick={() => setAfter(list.data!.after!, { history: 'push' })}>
                    {t('page.next')}
                  </Button>
                </div>
              ) : null}
            </Well>
          </Card>
        )}
      </Page>
      {actions.elements}
    </>
  );
}
const rank = (action: ActionDoc) => (action.type === 'create' ? (action.primary ? 0 : 1) : 2);
