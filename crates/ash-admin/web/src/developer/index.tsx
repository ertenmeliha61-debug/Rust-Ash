import { lazy, type ReactNode, Suspense } from 'react';

import { PageLoading, type PaletteTools } from '@aster/kit';

import { useSection } from '@/lib/context';
import { NoSuchPage } from '@/NoSuchPage';

const load = () => import('./Developer');
const Page = lazy(async () => ({ default: (await load()).DeveloperPage }));
const Commands = lazy(async () => ({ default: (await load()).DeveloperCommands }));

export function DeveloperPage({ view }: { view: 'map' | 'data' | 'action' | 'fields' }): ReactNode {
  if (!useSection('developer')) return <NoSuchPage />;
  return (
    <Suspense fallback={<PageLoading />}>
      <Page view={view} />
    </Suspense>
  );
}
export function DeveloperCommands({ tools }: { tools: PaletteTools }): ReactNode {
  return (
    <Suspense fallback={null}>
      <Commands tools={tools} />
    </Suspense>
  );
}
