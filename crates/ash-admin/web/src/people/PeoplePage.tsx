import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Check, ShieldCheck, UserRoundSearch } from 'lucide-react';
import { type FormEvent, useState } from 'react';

import { Page, useAction, useKitText, useMediaQuery, useTableQuery } from '@aster/kit';
import {
  Badge,
  Button,
  Card,
  type Column,
  DataTable,
  Drawer,
  EmptyState,
  FilterBar,
  PageHeader,
  Pagination,
  Switch,
  useLingering,
  VisuallyHidden,
  Well,
} from '@aster/ui';

import styles from '@/Admin.module.css';
import { api, type Person } from '@/lib/api';
import { useSchema } from '@/lib/context';
import { LoadFailed, useTitle } from '@/lib/Notice';
import { reason } from '@/lib/problems';
import { type Section } from '@/lib/schema';
import { momentText } from '@/lib/values';
import { type Translate, useWords } from '@/lib/words';

const SIZE = 25;

/** Who may see which section. Only owners get here. */
export function PeoplePage() {
  const { t, locale } = useWords();
  const { title, sections = [] } = useSchema();
  const phone = useMediaQuery('(max-width: 640px)');
  const query = useTableQuery({ pageSize: SIZE });
  const { page, search } = query.params;
  const [chosen, setChosen] = useState<Person | null>(null);
  useTitle(t('nav.people'), title);
  const found = useQuery({
    queryKey: ['people', search, page],
    queryFn: ({ signal }) => api.people(search, page - 1, SIZE, signal),
    placeholderData: keepPreviousData,
  });
  const { people = [], count = 0, known = true } = found.data ?? {};
  const has = (person: Person, section: Section) => person.sections.includes(section);
  const columns: Column<Person>[] = [
    {
      id: 'name',
      header: t('people.name'),
      cell: (person) => (
        <span className={styles.job}>
          <span className={styles.person}>
            <button
              type="button"
              className={styles.open}
              onClick={(event) => {
                event.stopPropagation();
                setChosen(person);
              }}
            >
              {person.name}
            </button>
            {person.owner ? <Badge tone="accent">{t('people.owner')}</Badge> : null}
          </span>
          {phone ? (
            <span className={styles.quiet}>
              {sections.filter((one) => has(person, one)).map((one) => t(`section.${one}`)).join(' · ') || '—'}
            </span>
          ) : null}
        </span>
      ),
    },
    ...sections.map(
      (section): Column<Person> => ({
        id: section,
        header: t(`section.${section}`),
        align: 'center',
        nowrap: true,
        cell: (person) => {
          const isOn = has(person, section);
          const text = t(isOn ? 'people.has' : 'people.hasNot', { name: person.name, section: t(`section.${section}`) });
          return (
            <span className={styles.mark} data-on={isOn || undefined}>
              {isOn ? <Check aria-hidden /> : '—'}
              <VisuallyHidden>{text}</VisuallyHidden>
            </span>
          );
        },
      }),
    ),
  ];
  const isEmpty = found.isSuccess && count === 0 && !search;
  return (
    <>
      <PageHeader sticky="edge" title={t('nav.people')} />
      <Page>
        {found.error ? (
          <LoadFailed error={found.error} busy={found.isFetching} onRetry={() => void found.refetch()} />
        ) : null}
        {isEmpty ? (
          <Card>
            <EmptyState icon={<ShieldCheck />} title={t(known ? 'people.empty' : 'people.unknown')}>
              {t(known ? 'people.emptyText' : 'people.unknownText')}
            </EmptyState>
          </Card>
        ) : found.error && !found.data ? null : (
          <Card padding="none">
            <Well className={styles.index}>
              {count > SIZE || search ? (
                <div className={styles.filters}>
                  <FilterBar
                    label={t('people.search')}
                    {...query.searchProps}
                    searchName="q"
                    searchPlaceholder={t('people.search')}
                    clearSearchLabel={t('common.clear')}
                  />
                </div>
              ) : null}
              <DataTable
                label={t('nav.people')}
                columns={columns}
                hiddenColumns={new Set(phone ? sections : [])}
                rows={people}
                rowKey={(person) => JSON.stringify(person.key)}
                loading={found.isPending}
                refreshing={found.isPlaceholderData}
                onRowClick={setChosen}
                empty={<EmptyState size="sm" icon={<UserRoundSearch />} title={t('list.noMatch')} />}
              />
              {count > SIZE ? (
                <div className={styles.pages}>
                  <Pagination
                    {...query.paginationProps}
                    onPageSizeChange={undefined}
                    total={count}
                    variant={phone ? 'compact' : 'full'}
                    label={t('page.label')}
                    rangeLabel={(from, to, all) => t('page.range', { from, to, total: all })}
                    pageLabel={(n) => t('page.number', { n })}
                    previousLabel={t('page.previous')}
                    nextLabel={t('page.next')}
                    formatNumber={(n) => new Intl.NumberFormat(locale).format(n)}
                  />
                </div>
              ) : null}
            </Well>
          </Card>
        )}
      </Page>
      <PersonDrawer person={chosen} sections={sections} onClose={() => setChosen(null)} />
    </>
  );
}

/** What was changed, in a sentence. */
export function changeText(before: Person, after: Person, t: Translate): string {
  const { name } = after;
  const names = (sections: Section[]) => sections.map((one) => t(`section.${one}`)).join(', ');
  const added = names(after.sections.filter((one) => !before.sections.includes(one)));
  const removed = names(before.sections.filter((one) => !after.sections.includes(one)));
  if (!after.stored) return t('people.back', { name });
  if (added && removed) return t('people.changed', { name, added, removed });
  return added ? t('people.added', { name, sections: added }) : t('people.removed', { name, sections: removed });
}

/** A switch for each section of one person. */
export function PersonDrawer({
  person,
  sections,
  onClose,
}: {
  person: Person | null;
  sections: Section[];
  onClose: () => void;
}) {
  const shown = useLingering(person);
  if (!shown) return null;
  // Somebody else has nothing of what was chosen here and not saved.
  return <OnePerson key={JSON.stringify(shown.key)} {...{ sections, onClose }} person={shown} open={person !== null} />;
}
function OnePerson({
  person,
  sections,
  open,
  onClose,
}: {
  person: Person;
  sections: Section[];
  open: boolean;
  onClose: () => void;
}) {
  const { t, locale } = useWords();
  const { t: kit } = useKitText();
  const [chosen, setChosen] = useState<Section[]>(person.sections);
  const save = useAction((next: Section[] | null) => api.give(person.key, next), {
    success: ({ person: after }) => changeText(person, after, t),
    invalidate: [['people']],
    error: (error) => reason(error, t),
    onDone: onClose,
  });
  const isSame = sections.every((one) => chosen.includes(one) === person.sections.includes(one));
  const time = person.given_at ? momentText(person.given_at, locale) : '';
  const isResetting = save.isPending && save.variables === null;
  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={person.name}
      closeLabel={kit('common.close')}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        if (!isSame) save.mutate(chosen);
      }}
      footer={
        person.owner ? undefined : (
          <>
            {person.stored ? (
              <Button variant="ghost" loading={isResetting} onClick={() => save.mutate(null)}>
                {t('people.reset')}
              </Button>
            ) : null}
            <Button type="submit" variant="primary" disabled={isSame} loading={save.isPending && !isResetting}>
              {t('common.save')}
            </Button>
          </>
        )
      }
    >
      <div className={styles.form}>
        {person.owner ? <p className={styles.note}>{t('people.ownerText')}</p> : null}
        <div className={styles.switches}>
          {sections.map((section) => {
            const isFixed = person.fixed.includes(section);
            // Nothing to switch: a switch that can not be used is hard to read.
            if (person.owner || isFixed) {
              return (
                <div key={section} className={styles.has}>
                  <span className={styles.mark} data-on>
                    <Check aria-hidden />
                  </span>
                  <span className={styles.job}>
                    <span className={styles.name}>{t(`section.${section}`)}</span>
                    <span className={styles.note}>{t(isFixed ? 'people.fixed' : `section.${section}.text`)}</span>
                  </span>
                </div>
              );
            }
            return (
              <Switch
                key={section}
                name={section}
                label={t(`section.${section}`)}
                description={t(`section.${section}.text`)}
                checked={chosen.includes(section)}
                onChange={(event) => {
                  const { checked } = event.target;
                  setChosen((all) => [...all.filter((one) => one !== section), ...(checked ? [section] : [])]);
                }}
              />
            );
          })}
        </div>
        {person.owner ? null : (
          <p className={styles.note}>
            {!person.stored
              ? t('people.isDefault')
              : person.given_by
                ? t('people.givenBy', { name: person.given_by, time })
                : t('people.givenAt', { time })}
          </p>
        )}
      </div>
    </Drawer>
  );
}
