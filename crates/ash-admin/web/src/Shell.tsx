import { CirclePlay, ListChecks, Network, Plus, ShieldCheck, Workflow } from 'lucide-react';
import { useMemo, useState } from 'react';
import { Outlet, useLocation, useParams } from 'react-router';

import { AppFrame, type Brand, CommandPalette, type PaletteTools, Sidebar, usePaletteKeys } from '@aster/kit';
import { CommandItem } from '@aster/ui';

import { DeveloperCommands } from '@/developer';
import { useSchema, useSection } from '@/lib/context';
import { ResourceIcon } from '@/lib/icons';
import { called, isAboutRecord, paths } from '@/lib/schema';
import { useWords } from '@/lib/words';

/** The frame around all pages: what there is at the side, and the search for it. */
export function Shell() {
  const { t, lang } = useWords();
  const schema = useSchema();
  const [palette, setPalette] = useState(false);
  usePaletteKeys(setPalette);
  const { pathname } = useLocation();
  const { resource: active, key } = useParams();
  const brand: Brand = { logo: useMemo(() => logoOf(schema.title), [schema.title]), name: schema.title, home: '/' };

  const domains = schema.domains.map((domain) => ({
    ...domain,
    resources: schema.resources.filter((resource) => domain.resources.includes(resource.id)),
  }));
  const sections = domains
    .filter((domain) => domain.resources.length > 0)
    .map((domain) => ({
      id: domain.id,
      title: called(domain, lang),
      items: domain.resources.map((resource) => ({
        id: resource.id,
        label: called(resource, lang),
        icon: <ResourceIcon resource={resource} />,
        href: paths.list(resource),
      })),
    }));
  const system = [
    ...(schema.jobs ? [{ id: 'jobs', label: t('nav.jobs'), icon: <ListChecks />, href: paths.jobs }] : []),
    ...(schema.me.owner ? [{ id: 'people', label: t('nav.people'), icon: <ShieldCheck />, href: paths.people }] : []),
  ];
  if (system.length > 0) sections.push({ id: 'system', title: t('nav.system'), items: system });
  const isDeveloper = useSection('developer');
  if (isDeveloper) {
    const map = { id: 'map', label: t('nav.map'), icon: <Workflow />, href: paths.developer };
    const data = { id: 'data', label: t('nav.data'), icon: <Network />, href: paths.data };
    sections.push({ id: 'developer', title: t('nav.developer'), items: [map, data] });
  }
  const isDeveloping = pathname.startsWith(paths.developer);
  const place = isDeveloping
    ? pathname === paths.data
      ? 'data'
      : 'map'
    : { [paths.jobs]: 'jobs', [paths.people]: 'people' }[pathname];
  const signOut = schema.me.sign_out;
  const leave = signOut ? () => location.assign(signOut) : undefined;
  return (
    <AppFrame
      look="liquid"
      brand={brand}
      page={isDeveloping ? 'developer' : (place ?? (key ? 'record' : 'list'))}
      onSearch={() => setPalette(true)}
      sidebar={
        <Sidebar
          brand={brand}
          sections={sections}
          activeId={place ?? active}
          user={{ name: schema.me.name ?? schema.title }}
          onSearch={() => setPalette(true)}
          onSignOut={leave}
        />
      }
      overlays={
        <CommandPalette
          open={palette}
          onClose={() => setPalette(false)}
          pages={sections.flatMap((section) =>
            section.items.map((item) => ({ ...item, keywords: [section.title, item.id] })),
          )}
          actions={({ go }) =>
            schema.resources.flatMap((resource) =>
              resource.actions
                .filter((action) => !isAboutRecord(action))
                .map((action) => (
                  <CommandItem
                    key={`${resource.id}.${action.name}`}
                    value={`action ${resource.id}.${action.name}`}
                    keywords={[called(action, lang), called(resource, lang), action.name]}
                    icon={action.type === 'create' ? <Plus /> : <CirclePlay />}
                    title={called(action, lang)}
                    meta={called(resource, lang)}
                    onSelect={go(paths.list(resource, `?do=${encodeURIComponent(action.name)}`))}
                  />
                )),
            )
          }
          onSignOut={leave}
        >
          {(tools: PaletteTools) => (isDeveloper && palette ? <DeveloperCommands tools={tools} /> : null)}
        </CommandPalette>
      }
    >
      <Outlet />
    </AppFrame>
  );
}

/** The first letter of the application on its colour, since it has no picture here. */
function logoOf(title: string): string {
  const letter = [...title.trim()][0]?.toUpperCase().replace(/[<&>]/g, '') ?? 'A';
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><defs><linearGradient id="a" x2="0" y2="1"><stop stop-color="#4f7ff3"/><stop offset="1" stop-color="#2a5cf5"/></linearGradient></defs><rect width="40" height="40" rx="11" fill="url(#a)"/><text x="20" y="27.5" font-family="system-ui,sans-serif" font-size="21" font-weight="650" fill="#fff" text-anchor="middle">${letter}</text></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
