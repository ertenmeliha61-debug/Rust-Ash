import { useQuery } from '@tanstack/react-query';
import { FileQuestion, MoreHorizontal, Workflow } from 'lucide-react';
import { useNavigate, useParams } from 'react-router';

import { AppLink, MoreLink, Page, PageLoading, Panel, useMediaQuery } from '@aster/kit';
import {
  Breadcrumbs,
  Button,
  Card,
  CardBody,
  CopyText,
  DataTable,
  EmptyState,
  IconButton,
  Menu,
  MenuItem,
  MenuSeparator,
  PageHeader,
  PropertyList,
} from '@aster/ui';

import { api, Failure } from '@/lib/api';
import { useResource, useSchema, useSection } from '@/lib/context';
import { LoadFailed, useTitle } from '@/lib/Notice';
import {
  type ActionDoc,
  called,
  type FieldDoc,
  type Fields,
  fits,
  isAboutRecord,
  isAddress,
  isFinal,
  keyFrom,
  keyOf,
  ownerOf,
  paths,
  type RelationshipDoc,
  type ResourceDoc,
  titleOf,
} from '@/lib/schema';
import { isNested, isState } from '@/lib/values';
import { useWords } from '@/lib/words';
import styles from '@/Admin.module.css';
import { NoSuchPage } from '@/NoSuchPage';

import { useActions } from './ActionForm';
import { columnsOf, mainDate } from './columns';
import { controlOf } from './form';
import { RecordLink, Shown } from './Shown';

export function RecordPage() {
  const { resource: id, key } = useParams();
  const resource = useResource(id);
  return resource && key ? <OneRecord key={`${id} ${key}`} resource={resource} text={key} /> : <NoSuchPage />;
}

function OneRecord({ resource, text }: { resource: ResourceDoc; text: string }) {
  const { t, lang } = useWords();
  const { title: app } = useSchema();
  const key = keyFrom(resource, text);
  const found = useQuery({
    queryKey: ['records', resource.id, 'one', key],
    queryFn: ({ signal }) => api.record(resource.id, key, signal),
  });
  const record = found.data?.record;
  const isGone = found.error instanceof Failure && found.error.status === 404;
  useTitle(record ? titleOf(resource, record, lang) : '', called(resource, lang), app);
  if (found.isPending) return <PageLoading />;
  const crumbs = (
    <Breadcrumbs
      renderLink={(to, label) => (
        <AppLink to={to} quiet>
          {label}
        </AppLink>
      )}
      items={[{ label: called(resource, lang), to: paths.list(resource) }]}
    />
  );
  if (!record || isGone) {
    return (
      <>
        <PageHeader sticky="edge" breadcrumbs={crumbs} title={called(resource, lang)} />
        <Page>
          {isGone ? (
            <Card>
              <EmptyState icon={<FileQuestion />} title={t('record.gone')}>
                {t('record.goneText')}
              </EmptyState>
            </Card>
          ) : (
            <LoadFailed error={found.error} busy={found.isFetching} onRetry={() => void found.refetch()} />
          )}
        </Page>
      </>
    );
  }
  return (
    <>
      <Head resource={resource} record={record} crumbs={crumbs} />
      <Page>
        <Body resource={resource} record={record} />
      </Page>
    </>
  );
}

function Head({ resource, record, crumbs }: { resource: ResourceDoc; record: Fields; crumbs: React.ReactNode }) {
  const { t, lang } = useWords();
  const navigate = useNavigate();
  const phone = useMediaQuery('(max-width: 640px)');
  const actions = useActions((result) => {
    if (result.deleted) void navigate(paths.list(resource));
  });
  const usable = resource.actions.filter((action) => isAboutRecord(action) && fits(resource, action, record));
  const moves = (action: ActionDoc) =>
    resource.states.some((machine) => machine.transitions.some((one) => one.action === action.name));
  // What comes next for the record, then what changes it, and at the end what can not be taken back.
  const rank = (action: ActionDoc) =>
    isFinal(action) ? (action.type === 'destroy' ? 9 : 8) : moves(action) ? 0 : action.primary ? 1 : hasFiles(action) ? 3 : 2;
  const sorted = usable.toSorted((a, b) => rank(a) - rank(b));
  const shown = sorted.filter((action) => !isFinal(action)).slice(0, phone ? 1 : 2);
  const others = sorted.filter((action) => !shown.includes(action));
  const start = (action: ActionDoc) => actions.start({ resource, action, record });
  const view = resource.views[0];
  const isDeveloper = useSection('developer') && view !== undefined;
  const state = resource.fields.find(isState);
  const finals = others.filter(isFinal);
  const item = (action: ActionDoc) => (
    <MenuItem key={action.name} tone={isFinal(action) ? 'danger' : 'default'} onSelect={() => start(action)}>
      {called(action, lang)}
    </MenuItem>
  );
  return (
    <>
      <PageHeader
        sticky="edge"
        breadcrumbs={crumbs}
        title={titleOf(resource, record, lang)}
        badge={state ? <Shown field={state} value={record[state.name]} /> : null}
        actions={
          <>
            {others.length > 0 || isDeveloper ? (
              <Menu
                align="end"
                trigger={<IconButton variant="secondary" label={t('common.more')} icon={<MoreHorizontal />} />}
              >
                {others.filter((action) => !isFinal(action)).map(item)}
                {isDeveloper ? (
                  <MenuItem icon={<Workflow />} onSelect={() => void navigate(paths.works(resource.id, view.name))}>
                    {t('dev.works')}
                  </MenuItem>
                ) : null}
                {finals.length > 0 && (finals.length < others.length || isDeveloper) ? <MenuSeparator /> : null}
                {finals.map(item)}
              </Menu>
            ) : null}
            {shown.toReversed().map((action) => (
              <Button
                key={action.name}
                variant={action === shown[0] ? 'primary' : 'secondary'}
                loading={actions.running === action.name}
                onClick={() => start(action)}
              >
                {called(action, lang)}
              </Button>
            ))}
          </>
        }
      />
      {actions.elements}
    </>
  );
}

const hasFiles = (action: ActionDoc) => action.inputs.some((input) => controlOf(input) === 'file');
const isTime = (field: FieldDoc) => /^(inserted|created|updated)_at$/.test(field.name);
function Body({ resource, record }: { resource: ResourceDoc; record: Fields }) {
  const { t, lang } = useWords();
  const { resources } = useSchema();
  const relationshipOf = (field: FieldDoc) => ownerOf(resource, field.name);
  // Who a record belongs to, its key and its times are next to the rest.
  const isAside = (field: FieldDoc) =>
    isTime(field) || resource.key.includes(field.name) || relationshipOf(field) !== undefined;
  const state = resource.fields.find(isState);
  // The title and the state are at the top of the page.
  const isOnTop = (field: FieldDoc) =>
    field === state || (field.name === resource.title[0] && String(record[field.name] ?? '') !== '');
  const main = resource.fields.filter(
    (field) => !isAside(field) && !isOnTop(field) && !isAddress(resource, field.name),
  );
  const one = (field: FieldDoc) => ({
    key: field.name,
    label: called(field, lang),
    value: <Shown field={field} value={record[field.name]} address={record[`${field.name}_url`]} full />,
    span: isNested(field.type) || String(record[field.name] ?? '').length > 60 ? ('full' as const) : undefined,
  });
  const related = resource.relationships.filter((relationship) => !relationship.many);
  const aside = [
    ...related.map((relationship) => ({
      key: relationship.name,
      label: called(relationship, lang),
      value: (
        <RecordLink
          resource={resources.find((other) => other.id === relationship.to)}
          record={record[relationship.name]}
        />
      ),
    })),
    ...resource.fields.filter(isTime).map(one),
    ...resource.fields
      .filter((field) => resource.key.includes(field.name) && !relationshipOf(field))
      .map((field) => ({
        key: field.name,
        label: called(field, lang),
        value: (
          <CopyText
            text={String(record[field.name] ?? '')}
            truncate="middle"
            copyLabel={t('common.copy')}
            copiedLabel={t('common.copied')}
          />
        ),
      })),
  ];
  const lists = resource.relationships.filter((relationship) => relationship.many && relationship.there);
  return (
    <div className={styles.columns}>
      <div className={styles.column}>
        {main.length > 0 ? (
          <Card>
            <CardBody className={styles.facts}>
              <PropertyList items={main.map(one)} columns="auto" emptyText="—" />
            </CardBody>
          </Card>
        ) : null}
        {lists.map((relationship) => (
          <RelatedList key={relationship.name} record={record} relationship={relationship} />
        ))}
      </div>
      <div className={styles.column}>
        <Card>
          <CardBody className={styles.facts}>
            <PropertyList items={aside} columns={1} emptyText="—" />
          </CardBody>
        </Card>
      </div>
    </div>
  );
}

/** The first records of a relationship to many, and the way to all of them. */
function RelatedList({
  record,
  relationship,
}: {
  record: Fields;
  relationship: RelationshipDoc;
}) {
  const words = useWords();
  const { t, lang } = words;
  const { resources } = useSchema();
  const navigate = useNavigate();
  const phone = useMediaQuery('(max-width: 640px)');
  const to = resources.find((other) => other.id === relationship.to);
  const value = relationship.attribute ? record[relationship.attribute] : null;
  const there = relationship.there!;
  const { columns, fields } = to
    ? columnsOf(to, resources, words, { most: phone ? 3 : 4, without: there, sortable: false })
    : { columns: [], fields: [] };
  const newest = to && mainDate(to);
  const list = useQuery({
    queryKey: ['records', relationship.to, 'of', there, value, fields],
    queryFn: ({ signal }) =>
      api.list(
        {
          resource: relationship.to,
          filter: { [there]: { eq: value ?? null } },
          sort: newest?.sortable ? `-${newest.name}` : undefined,
          fields,
          size: 5,
        },
        signal,
      ),
    enabled: to !== undefined && value !== null && value !== undefined,
  });
  if (!to) return null;
  const records = list.data?.records ?? [];
  return (
    <Panel
      flush
      title={called(relationship, lang)}
      count={list.data?.count ?? undefined}
      actions={
        list.data?.more ? (
          <MoreLink to={paths.list(to, `?by.${there}=${encodeURIComponent(String(value))}`)}>
            {t('common.viewAll')}
          </MoreLink>
        ) : null
      }
    >
      {list.error ? (
        <LoadFailed error={list.error} busy={list.isFetching} onRetry={() => void list.refetch()} />
      ) : (
        <DataTable
          label={called(relationship, lang)}
          columns={columns}
          rows={records}
          rowKey={(one) => JSON.stringify(keyOf(to, one) ?? one)}
          loading={list.isPending}
          onRowClick={(one) => {
            const key = keyOf(to, one);
            if (key) void navigate(paths.record(to, key));
          }}
          empty={<p className={styles.none}>{t('record.none')}</p>}
        />
      )}
    </Panel>
  );
}
