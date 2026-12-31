export type TokenKind = 'comment' | 'string' | 'atom' | 'number' | 'keyword' | 'text'
export interface Token {
  kind: TokenKind
  text: string
}

const KEYWORDS =
  'as|async|await|break|const|continue|dyn|else|enum|export|false|fn|for|if|impl|in|interface|let|loop|match|mod|move|mut|None|Ok|Err|pub|ref|return|self|Self|Some|static|struct|super|trait|true|type|unsafe|use|where|while'

/** Rust, with the atoms of the macros of Ash. `a::b` has no atom, `'a` is no string, and the keys of JSON are text. */
const TOKENS = new RegExp(
  [
    String.raw`(?<text>"[^"\\]*"(?=\s*:(?!:)))`,
    String.raw`(?<comment>//[^\n]*|/\*[\s\S]*?\*/)`,
    String.raw`(?<string>r(?<hashes>#*)"[\s\S]*?"\k<hashes>|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\])')`,
    String.raw`(?<atom>(?<![:\w]):[a-z_]\w*[?!]?)`,
    String.raw`(?<number>\b\d[\d_]*(?:\.\d+)?\w*)`,
    String.raw`(?<keyword>\b(?:${KEYWORDS})\b)`,
  ].join('|'),
  'g',
)

export function tokensOf(code: string): Token[] {
  const tokens: Token[] = []
  let at = 0
  for (const match of code.matchAll(TOKENS)) {
    if (match.index > at) tokens.push({ kind: 'text', text: code.slice(at, match.index) })
    const { hashes: _, ...groups } = match.groups!
    const kind = Object.keys(groups).find((name) => groups[name] !== undefined) as TokenKind
    tokens.push({ kind, text: match[0] })
    at = match.index + match[0].length
  }
  if (at < code.length) tokens.push({ kind: 'text', text: code.slice(at) })
  return tokens
}

/** Takes away the indentation that all lines have. The first one often has none, as code begins in the middle of a line. */
export function dedent(code: string): string {
  const [first = '', ...rest] = code.replace(/^\s*\n|\s+$/g, '').split('\n')
  const indents = rest.filter((line) => line.trim()).map((line) => /^\s*/.exec(line)![0].length)
  const own = /^\s*/.exec(first)![0].length
  const indent = Math.min(...(own ? [own] : []), ...indents)
  return [first.slice(own), ...rest.map((line) => line.slice(indent))].join('\n')
}
