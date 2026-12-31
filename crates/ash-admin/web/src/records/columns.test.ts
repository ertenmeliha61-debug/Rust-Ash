import { type FieldDoc, type RelationshipDoc, type ResourceDoc } from '@/lib/schema';

import { partsOf } from './columns';

const field = (name: string, kind: string): FieldDoc => ({
  name,
  labels: {},
  type: { kind, values: null, item: null, min: null, max: null, min_length: null, max_length: null },
  computed: false,
  filterable: true,
  sortable: true,
});
const link = (name: string, to: string, attribute: string, owner: boolean): RelationshipDoc => ({
  name,
  labels: {},
  to,
  many: false,
  owner,
  attribute,
  there: null,
});
const resource = (id: string, title: string[], fields: FieldDoc[], relationships: RelationshipDoc[] = []): ResourceDoc => ({
  id,
  name: id,
  labels: {},
  key: ['id'],
  title,
  fields: [field('id', 'uuid'), ...fields],
  relationships,
  states: [],
  views: [],
  actions: [],
});
const customer = resource('Customer', ['name'], [field('name', 'string')]);
const payment = resource('Payment', [], [field('order_id', 'uuid'), field('amount', 'decimal')], [link('order', 'Order', 'order_id', true)]);
const order = resource(
  'Order',
  [],
  ['shipping:decimal', 'gift_note:string', 'placed_at:utc_datetime', 'shipped_at:utc_datetime', 'status:enum', 'customer_id:uuid', 'photo:attachment', 'item_count:integer', 'subtotal:decimal', 'total:decimal'].map(
    (one) => field(...(one.split(':') as [string, string])),
  ),
  [link('payment', 'Payment', 'id', false), link('customer', 'Customer', 'customer_id', true)],
);
const names = (of: ResourceDoc, most: number) =>
  partsOf(of, [customer, payment, order], most).map((part) => ('field' in part ? part.field.name : part.relationship.name));

test('a list shows what matters, and never the key of a record without a name', () => {
  expect(names(order, 6)).toEqual(['status', 'customer', 'item_count', 'total', 'placed_at']);
  expect(names(order, 2)).toEqual(['status', 'customer']);
  expect(names(payment, 6)).toEqual(['amount']);
});
