import {
  Building2,
  CalendarDays,
  Database,
  FileText,
  FolderOpen,
  type LucideIcon,
  MessageSquare,
  Package,
  Paperclip,
  Receipt,
  ShoppingCart,
  Tags,
  Truck,
  Users,
} from 'lucide-react';

import { type ResourceDoc } from './schema';

const ICONS: [RegExp, LucideIcon][] = [
  [/customer|user|member|person|people|account|author|employee|patient|student|contact/i, Users],
  [/order|cart|purchase|sale/i, ShoppingCart],
  [/product|item|goods|stock|inventory|variant/i, Package],
  [/invoice|payment|bill|refund|charge|receipt|expense|transaction/i, Receipt],
  [/comment|message|ticket|chat|review|conversation|feedback/i, MessageSquare],
  [/shipment|delivery|parcel/i, Truck],
  [/category|tag|label/i, Tags],
  [/team|organi[sz]ation|company|tenant|department|store|shop/i, Building2],
  [/event|booking|reservation|appointment|schedule|shift/i, CalendarDays],
  [/file|attachment|image|photo|upload|media/i, Paperclip],
  [/project|folder|collection/i, FolderOpen],
  [/post|article|page|document|note|report|contract/i, FileText],
];
export function ResourceIcon({ resource }: { resource: ResourceDoc }) {
  const Icon = ICONS.find(([words]) => words.test(resource.name))?.[1] ?? Database;
  return <Icon />;
}
