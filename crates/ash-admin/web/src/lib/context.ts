import { createContext, use } from 'react';

import { type ResourceDoc, type SchemaDoc, type Section } from './schema';

export const SchemaContext = createContext<SchemaDoc | null>(null);
export function useSchema(): SchemaDoc {
  const schema = use(SchemaContext);
  if (!schema) throw new Error('useSchema needs the schema above it');
  return schema;
}
export function useResource(id: string | null | undefined): ResourceDoc | undefined {
  return useSchema().resources.find((resource) => resource.id === id);
}
/** Whether somebody has a section. The server decides again for each call. */
export const useSection = (section: Section): boolean => useSchema().me.sections.includes(section);
