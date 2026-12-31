import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';

import { LanguageProvider } from '@aster/kit';
import { ToastProvider, TooltipProvider } from '@aster/ui';

import { type PeopleDoc, type Person } from '@/lib/api';
import { SchemaContext } from '@/lib/context';
import { type SchemaDoc } from '@/lib/schema';

import { PeoplePage } from './PeoplePage';

// What jsdom does not have.
beforeAll(() => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
  };
  window.matchMedia ??= () =>
    ({ matches: false, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList;
  window.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});
afterEach(cleanup);

const person = (name: string, more: Partial<Person> = {}): Person => ({
  key: { id: name },
  name,
  owner: false,
  sections: ['records', 'jobs'],
  stored: false,
  fixed: [],
  given_by: null,
  given_at: null,
  ...more,
});
const schema: SchemaDoc = {
  title: 'Shop',
  me: { name: 'Minji', sign_out: null, owner: true, sections: ['records', 'jobs', 'developer'] },
  sections: ['records', 'jobs', 'developer'],
  domains: [],
  resources: [],
  jobs: true,
  max_upload: 1000,
};

test('an owner gives a section to somebody, and can not change another owner', async () => {
  let ada = person('Ada');
  const minji = person('Minji', { owner: true, sections: ['records', 'jobs', 'developer'] });
  const given: unknown[] = [];
  vi.stubGlobal('fetch', async (path: string, init: RequestInit) => {
    const body = JSON.parse(String(init.body));
    if (path === 'data/people/give') {
      given.push(body);
      const more = { stored: true, given_by: 'Minji', given_at: '2026-12-31T05:00:00Z' };
      ada = body.sections ? { ...ada, ...more, sections: body.sections } : person('Ada');
      return new Response(JSON.stringify({ person: ada }));
    }
    const answer: PeopleDoc = { people: [ada, minji], count: 2, known: true };
    return new Response(JSON.stringify(answer));
  });
  render(
    <LanguageProvider lang="ko">
      <QueryClientProvider client={new QueryClient()}>
        <TooltipProvider>
          <ToastProvider closeLabel="닫기">
            <SchemaContext value={schema}>
              <MemoryRouter>
                <PeoplePage />
              </MemoryRouter>
            </SchemaContext>
          </ToastProvider>
        </TooltipProvider>
      </QueryClientProvider>
    </LanguageProvider>,
  );
  const user = userEvent.setup();
  await screen.findByText('Ada: 개발자 사용 불가');
  expect(screen.getByText('Minji: 개발자 사용 가능')).toBeTruthy();

  await user.click(screen.getByRole('button', { name: 'Ada' }));
  const drawer = within(screen.getByRole('dialog', { hidden: true }));
  const save = drawer.getByRole('button', { name: '저장', hidden: true }) as HTMLButtonElement;
  expect(save.disabled).toBe(true);
  await user.click(drawer.getByLabelText(/개발자/));
  await user.click(drawer.getByLabelText(/백그라운드 작업/));
  await user.click(save);
  await screen.findByText('Ada: 개발자 권한을 추가하고 백그라운드 작업 권한을 제거했습니다.');
  expect(given).toEqual([{ key: { id: 'Ada' }, sections: ['records', 'developer'] }]);
  await waitFor(() => expect(screen.getByText('Ada: 개발자 사용 가능')).toBeTruthy());

  await user.click(screen.getByRole('button', { name: 'Minji' }));
  await waitFor(() => expect(screen.getAllByText(/소유자는 항상 모든 메뉴/)).toBeTruthy());
  const owner = screen.getByText(/소유자는 항상 모든 메뉴/).closest('dialog')!;
  expect(within(owner).getByText('개발자')).toBeTruthy();
  expect(owner.querySelector('input')).toBeNull();
  expect(within(owner).queryByRole('button', { name: '저장', hidden: true })).toBeNull();
});
