// How well a command menu item answers what was typed. cmdk's own score is
// a fuzzy one: it put "copy-orders" before "orders" for the query "orders",
// and Enter opened the wrong service. This one is plain: the whole name
// first, then a name that starts with the query, then a part of a name,
// then text anywhere, then the letters in order.

const WORDS = /\s+/;
const PARTS = /[\s\-_./:@]+/;

/** rankTerm scores one lower-case term against one lower-case query, 0 (no match) to 1. */
function rankTerm(term: string, query: string): number {
  if (term === query) return 1;
  const words = term.split(WORDS);
  if (words.includes(query)) return 0.95;
  if (words.some((w) => w.startsWith(query))) return 0.85;
  const parts = term.split(PARTS);
  if (parts.includes(query)) return 0.75;
  if (parts.some((p) => p.startsWith(query))) return 0.65;
  if (term.includes(query)) return 0.5;
  // The letters in order, as an abbreviation: "cpo" finds "copy-orders".
  let at = 0;
  for (const ch of term) {
    if (ch === query[at]) at++;
    if (at === query.length) return 0.2;
  }
  return 0;
}

/**
 * commandRank is cmdk's `filter`: 0 hides the item, higher comes first (items
 * that score the same keep their order). `value` is what the item is, say
 * "service orders"; keywords count a little less. Every word typed must match
 * something.
 */
export function commandRank(value: string, search: string, keywords: readonly string[] = []): number {
  const queries = search.trim().toLowerCase().split(WORDS).filter(Boolean);
  if (queries.length === 0) return 1;
  const terms = [value, ...keywords].map((s) => s.toLowerCase());
  let score = 1;
  for (const query of queries) {
    let best = 0;
    terms.forEach((term, i) => {
      best = Math.max(best, rankTerm(term, query) * (i === 0 ? 1 : 0.9));
    });
    if (best === 0) return 0;
    score = Math.min(score, best);
  }
  return score;
}
