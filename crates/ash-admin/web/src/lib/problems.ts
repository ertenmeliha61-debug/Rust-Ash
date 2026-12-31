// What to say when a call has failed. The server answers in English, for developers.

import { Failure, type Problem } from './api';
import { type Translate, type Word } from './words';

const SENTENCES: Record<string, Word> = {
  offline: 'problem.offline',
  not_found: 'problem.not_found',
  forbidden: 'problem.forbidden',
  not_staff: 'notStaff.text',
  no_section: 'problem.no_section',
  not_owner: 'problem.not_owner',
  is_owner: 'people.ownerText',
  conflict: 'problem.conflict',
  too_late: 'problem.too_late',
  too_many_requests: 'problem.too_many_requests',
  timeout: 'problem.timeout',
  unavailable: 'problem.unavailable',
  no_queue: 'problem.no_queue',
  tenant_required: 'problem.tenant_required',
  internal: 'problem.internal',
  unauthenticated: 'problem.unauthenticated',
  required: 'form.required',
  too_large: 'form.tooLarge',
};
/** The usual messages of types and validations. Those of the application stay as they are. */
const MESSAGES: [RegExp, Word][] = [
  [/^(must be|is) (present|required)$/, 'form.required'],
  [/^length must be greater than or equal to (\d+)$/, 'form.minLength'],
  [/^length must be less than or equal to (\d+)$/, 'form.maxLength'],
  [/^must be (?:more|greater) than or equal to (\S+)$/, 'form.min'],
  [/^must be less than or equal to (\S+)$/, 'form.max'],
  [/^has already been taken$/, 'form.taken'],
  [/^is invalid$/, 'form.invalid'],
  [/^is larger than (.+)$/, 'form.largerThan'],
  [/^has to be ((?:an? )?(?:PNG|JPE?G|WebP|GIF|PDF|CSV|ZIP)\b.*)$/i, 'form.fileType'],
];
export function sentence(problem: Problem, t: Translate): string {
  const known = SENTENCES[problem.code];
  if (known) return t(known);
  for (const [pattern, word] of MESSAGES) {
    const found = pattern.exec(problem.message);
    // `PNG, JPEG or WebP` is a list in all languages without the `or`.
    if (found) return t(word, { n: (found[1] ?? '').replace(/ or /g, ', ') });
  }
  return problem.message;
}
/** The names of all fields that a problem is about. */
export const fieldsOf = (problem: Problem): string[] => problem.fields ?? (problem.field ? [problem.field] : []);
/** The sentence, after the names of the fields. */
export function named(problem: Problem, t: Translate): string {
  const names = fieldsOf(problem).join(', ');
  return names ? `${names}: ${sentence(problem, t)}` : sentence(problem, t);
}
export function reason(error: unknown, t: Translate): string {
  if (!(error instanceof Failure)) return t('problem.internal');
  return error.problems.map((problem) => named(problem, t)).join(' ');
}
