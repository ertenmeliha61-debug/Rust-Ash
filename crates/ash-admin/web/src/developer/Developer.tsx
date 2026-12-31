// Ash Studio inside of these pages. This file and all that it needs is only loaded when somebody opens it, and only in
// the program with the feature `studio`.

import { namesOf, type Route, StudioView, useBlueprint } from '@ash/studio';
import { Braces, Workflow } from 'lucide-react';
import { useMemo } from 'react';
import { useHref, useNavigate, useParams } from 'react-router';

import { AppLink, type PaletteTools, useMediaQuery, useTheme } from '@aster/kit';
import { Breadcrumbs, CommandGroup, CommandItem } from '@aster/ui';

import { useSchema, useSection } from '@/lib/context';
import { useTitle } from '@/lib/Notice';
import { paths } from '@/lib/schema';
import { useWords } from '@/lib/words';

import styles from './Developer.module.css';

/** Next to the other data of these pages, wherever they are mounted. */
const BASE = 'data/studio/';

const pathOf = (route: Route) => {
  if (route.view === 'action') {
    return `/developer/action/${encodeURIComponent(route.id)}${route.tab ? `/${route.tab}` : ''}`;
  }
  return route.view === 'data' ? paths.data : paths.developer;
};

/** The map, the data model, or one action. It has all of the room that there is. */
export function DeveloperPage({ view }: { view: 'map' | 'data' | 'action' | 'fields' }) {
  const { t, lang } = useWords();
  const { title } = useSchema();
  const { action = '' } = useParams();
  const navigate = useNavigate();
  const root = useHref('/').replace(/\/$/, '');
  const { theme } = useTheme();
  const isLight = useMediaQuery('(prefers-color-scheme: light)');
  const route = useMemo<Route>(() => {
    if (view === 'action') return { view, id: action };
    return view === 'fields' ? { view: 'action', id: action, tab: 'fields' } : { view };
  }, [view, action]);
  useTitle(view === 'map' ? t('nav.map') : view === 'data' ? t('nav.data') : '', t('nav.developer'), title);
  return (
    <div className={styles.page}>
      {route.view === 'action' ? <Place id={route.id} isFields={route.tab === 'fields'} /> : null}
      {route.view === 'action' ? null : <h1 className={styles.unseen}>{t(view === 'data' ? 'nav.data' : 'nav.map')}</h1>}
      <div className={styles.studio}>
        <StudioView
          base={BASE}
          route={route}
          onNavigate={(next) => void navigate(pathOf(next))}
          hrefOf={(next) => root + pathOf(next)}
          language={lang}
          theme={theme === 'system' ? (isLight ? 'light' : 'dark') : theme}
          besideResource={(resource) => <Records resource={resource.id} />}
          besideAction={({ resource }) => <Records resource={resource} />}
        />
      </div>
    </div>
  );
}

/** Which action it is, and the way to the others of its resource. */
function Place({ id, isFields }: { id: string; isFields: boolean }) {
  const { t, lang } = useWords();
  const { title } = useSchema();
  const blueprint = useBlueprint(BASE);
  const all = useMemo(() => (blueprint ? namesOf(blueprint, lang) : []), [blueprint, lang]);
  const action = all.find((one) => one.id === id);
  const resource = blueprint?.resources.find((one) => blueprint.actions.some((other) => other.id === id && other.resource === one.id));
  const name = action ? (action.label ?? action.name) : '';
  const resourceName = resource ? (resource.labels[lang] ?? resource.name) : '';
  useTitle(name, resourceName, title);
  if (!blueprint) return <div className={styles.place} />;
  const others = all.filter((one) => one.resource === action?.resource);
  return (
    <div className={styles.place}>
      <h1 className={styles.unseen}>{name || t('dev.other')}</h1>
      <Breadcrumbs
        renderLink={(to, label) => (
          <AppLink to={to} quiet>
            {label}
          </AppLink>
        )}
        items={[
          { label: resourceName || t('nav.map'), to: paths.developer },
          {
            label: <strong className={styles.action}>{name || t('dev.other')}</strong>,
            menu: others.map((other) => ({
              label: other.label ?? other.name,
              to: pathOf({ view: 'action', id: other.id, ...(isFields && { tab: 'fields' }) }),
              current: other.id === id,
            })),
            menuLabel: t('dev.others'),
          },
        ]}
      />
      {action?.label ? <code className={styles.code}>{action.name}</code> : null}
    </div>
  );
}

/** From how it works to what there is. */
function Records({ resource: id }: { resource: string }) {
  const { t } = useWords();
  const { resources } = useSchema();
  const canSee = useSection('records');
  const resource = resources.find((one) => one.id === id && one.views.length > 0);
  if (!canSee || !resource) return null;
  return (
    <AppLink to={paths.list(resource)} className={styles.records}>
      {t('dev.records')}
    </AppLink>
  );
}

/** All actions for the search, by the names in the code and what people call them. */
export function DeveloperCommands({ tools }: { tools: PaletteTools }) {
  const { t, lang } = useWords();
  const blueprint = useBlueprint(BASE);
  const all = useMemo(() => (blueprint ? namesOf(blueprint, lang) : []), [blueprint, lang]);
  // There are hundreds of them, so they wait until something is typed.
  if (!blueprint || tools.query.trim() === '') return null;
  const labels = new Map(blueprint.actions.map((action) => [action.id, Object.values(action.labels)]));
  return (
    <CommandGroup heading={t('nav.developer')}>
      {all.map((action) => (
        <CommandItem
          key={action.id}
          value={`works ${action.id}`}
          keywords={[action.name, action.resource, `${action.resource}.${action.name}`, ...(labels.get(action.id) ?? [])]}
          icon={action.label ? <Workflow /> : <Braces />}
          title={action.label ?? action.name}
          meta={`${action.resource}.${action.name}`}
          onSelect={tools.go(pathOf({ view: 'action', id: action.id }))}
        />
      ))}
    </CommandGroup>
  );
}
