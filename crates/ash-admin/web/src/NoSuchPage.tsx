import { NotFound } from '@/kit';

import { useSchema } from '@/lib/context';

export function NoSuchPage() {
  return <NotFound appName={useSchema().title} home="/" />;
}
