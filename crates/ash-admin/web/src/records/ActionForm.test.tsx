import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

import { LanguageProvider } from '@aster/kit';
import { ToastProvider, TooltipProvider } from '@aster/ui';

import { SchemaContext } from '@/lib/context';
import { type ActionDoc, type InputDoc, type ResourceDoc, type SchemaDoc } from '@/lib/schema';

import { ActionForm } from './ActionForm';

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

const input = (name: string, kind: string, ko: string, more: Partial<InputDoc> = {}): InputDoc => ({
  name,
  labels: { ko },
  type: { kind, values: null, item: null, min: null, max: null, min_length: null, max_length: null },
  required: true,
  nullable: false,
  sensitive: false,
  default: null,
  to: null,
  ...more,
});
const place: ActionDoc = {
  name: 'place',
  labels: { ko: '주문 추가' },
  type: 'create',
  primary: false,
  about: null,
  inputs: [input('number', 'string', '주문 번호'), input('total', 'decimal', '합계')],
};
const orders: ResourceDoc = {
  id: 'Shop.Order',
  name: 'Order',
  labels: { ko: '주문' },
  key: ['id'],
  title: ['number'],
  fields: [],
  relationships: [],
  states: [],
  views: [],
  actions: [place],
};
const schema: SchemaDoc = {
  title: 'Shop',
  me: { name: null, sign_out: null, owner: false, sections: ['records'] },
  domains: [],
  resources: [orders],
  jobs: false,
  max_upload: 1000,
};

test('problems are shown at their inputs, those of the server as well', async () => {
  const answers = [
    { status: 422, body: { errors: [{ code: 'invalid', field: 'number', message: 'has already been taken' }] } },
    // Each of them is fine without the other one, so both have to be marked.
    { status: 422, body: { errors: [{ code: 'invalid', fields: ['number', 'total'], message: 'is not free' }] } },
    { status: 200, body: { record: { id: '1', number: 'B-2' } } },
  ];
  const sent: unknown[] = [];
  vi.stubGlobal('fetch', async (_: string, init: RequestInit) => {
    sent.push(JSON.parse(String(init.body)));
    const { status, body } = answers.shift()!;
    return new Response(JSON.stringify(body), { status });
  });
  const done = vi.fn();
  render(
    <LanguageProvider lang="ko">
      <QueryClientProvider client={new QueryClient()}>
        <TooltipProvider>
          <ToastProvider closeLabel="닫기">
            <SchemaContext value={schema}>
              <ActionForm target={{ resource: orders, action: place, record: null }} onClose={() => {}} onDone={done} />
            </SchemaContext>
          </ToastProvider>
        </TooltipProvider>
      </QueryClientProvider>
    </LanguageProvider>,
  );
  const user = userEvent.setup();
  const [number, total] = [screen.getByLabelText(/주문 번호/), screen.getByLabelText(/합계/)];
  const submit = screen.getByRole('button', { name: '주문 추가', hidden: true });

  await user.type(total, '12,5');
  await user.click(submit);
  expect(screen.getByText('필수 항목입니다.')).toBeTruthy();
  expect(screen.getByText('숫자를 입력해 주세요.')).toBeTruthy();
  expect(sent).toEqual([]);

  await user.type(number, 'A-1');
  await user.clear(total);
  await user.type(total, '12.50');
  await user.click(submit);
  await waitFor(() => expect(screen.getByText('이미 사용 중입니다.')).toBeTruthy());
  expect(number.getAttribute('aria-invalid')).toBe('true');

  await user.clear(number);
  await user.type(number, 'B-2');
  expect(screen.queryByText('이미 사용 중입니다.')).toBeNull();
  await user.click(submit);
  await waitFor(() => expect(screen.getAllByText('is not free')).toHaveLength(2));
  expect([number, total].map((one) => one.getAttribute('aria-invalid'))).toEqual(['true', 'true']);

  await user.click(submit);
  await waitFor(() => expect(done).toHaveBeenCalled());
  expect(sent[2]).toEqual({ resource: 'Shop.Order', action: 'place', input: { number: 'B-2', total: '12.50' } });
});
