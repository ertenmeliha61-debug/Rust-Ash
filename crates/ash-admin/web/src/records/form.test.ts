import { type ActionDoc, type InputDoc, type TypeDoc } from '@/lib/schema';

import { begin, check, controlOf, filesFrom, inputFrom } from './form';

const type = (kind: string, more: Partial<TypeDoc> = {}): TypeDoc => ({
  kind,
  values: null,
  item: null,
  min: null,
  max: null,
  min_length: null,
  max_length: null,
  ...more,
});
export const input = (name: string, of: TypeDoc, more: Partial<InputDoc> = {}): InputDoc => ({
  name,
  labels: {},
  type: of,
  required: false,
  nullable: true,
  sensitive: false,
  default: null,
  to: null,
  ...more,
});
const action = (inputs: InputDoc[], of: ActionDoc['type'] = 'create'): ActionDoc => ({
  name: 'save',
  labels: {},
  type: of,
  primary: true,
  about: null,
  inputs,
});
const open = { value: 'open', label: 'Open', labels: null };

test('each type has a control that fits', () => {
  const controls = [
    input('name', type('string')),
    input('note', type('string')),
    input('body_html', type('string', { max_length: 5000 })),
    input('password', type('string'), { sensitive: true }),
    input('customer_id', type('uuid'), { to: 'Shop.Customer' }),
    input('status', type('enum', { values: [open] })),
    input('vip', type('boolean'), { nullable: false }),
    input('vip', type('boolean')),
    input('count', type('integer')),
    input('price', type('decimal')),
    input('day', type('date')),
    input('at', type('utc_datetime')),
    input('tags', type('array', { item: type('string') })),
    input('address', type('map')),
  ].map(controlOf);
  expect(controls).toEqual([
    'text', 'long', 'long', 'secret', 'reference', 'choice', 'switch', 'yesno',
    'integer', 'decimal', 'date', 'moment', 'tags', 'json',
  ]);
});

test('problems are found before anything is sent', () => {
  const wrong = (one: InputDoc, draft: string) => check(one, draft)?.word ?? null;
  expect(wrong(input('name', type('string'), { required: true }), '  ')).toBe('form.required');
  expect(wrong(input('name', type('string')), '')).toBeNull();
  expect(wrong(input('name', type('string', { min_length: 3 })), 'ab')).toBe('form.minLength');
  expect(wrong(input('count', type('integer')), '1.5')).toBe('form.integer');
  expect(wrong(input('count', type('integer', { max: 9 })), '10')).toBe('form.max');
  expect(wrong(input('price', type('decimal', { min: '0' })), '-1')).toBe('form.min');
  expect(wrong(input('price', type('decimal')), '12,5')).toBe('form.number');
  expect(wrong(input('address', type('map')), '{"city"')).toBe('form.json');
  expect(wrong(input('address', type('map')), '["Taipei"]')).toBe('form.jsonObject');
});

test('values keep their types, and what is empty is left to the action', () => {
  const inputs = [
    input('price', type('decimal')),
    input('count', type('integer')),
    input('note', type('string')),
    input('address', type('map')),
  ];
  const create = action(inputs);
  const drafts = { price: '0.10000000000000000001', count: '3', note: '', address: '{"city": "Taipei"}' };
  expect(inputFrom(create, drafts, begin(create, null))).toEqual({
    price: '0.10000000000000000001',
    count: 3,
    address: { city: 'Taipei' },
  });
});

test('defaults are filled in, and an untouched switch is left to the action', () => {
  const create = action([
    input('count', type('integer'), { default: 1 }),
    input('news', type('boolean'), { nullable: false }),
  ]);
  const first = begin(create, null);
  expect(first).toEqual({ count: '1', news: false });
  expect(inputFrom(create, first, first)).toEqual({ count: 1 });
  expect(inputFrom(create, { ...first, news: true }, first)).toEqual({ count: 1, news: true });
});

test('files are sent next to the other inputs', () => {
  const photo = input('photo', type('file'), { required: true });
  const change = action([photo, input('note', type('string'))], 'update');
  const first = begin(change, { photo: { filename: 'old.png' }, note: null });
  expect(first).toEqual({ photo: [], note: '' });
  expect(check(photo, first.photo)?.word).toBe('form.required');
  const file = new File(['x'], 'new.png', { type: 'image/png' });
  const drafts = { photo: [file], note: 'better' };
  expect(check(photo, drafts.photo)).toBeNull();
  expect(inputFrom(change, drafts, first)).toEqual({ note: 'better' });
  expect(filesFrom(change, drafts)).toEqual([['photo', file]]);
});

test('an update only sends what was changed', () => {
  const update = action([input('name', type('string')), input('note', type('string')), input('count', type('integer'))], 'update');
  const first = begin(update, { name: 'Ada', note: 'old', count: 2 });
  expect(first).toEqual({ name: 'Ada', note: 'old', count: '2' });
  expect(inputFrom(update, { ...first, note: '' }, first)).toEqual({ note: null });
});
