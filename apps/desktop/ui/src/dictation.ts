/**
 * Smart dictation (WIT-48): what the speech engine heard, made ready to send. Local rules only, so it is instant and
 * nothing leaves the machine: noise markers and hesitations go, involuntary repeats collapse, spoken punctuation
 * becomes punctuation, sentences start with a capital and end with a stop, and the names Cortex knows (agents, files,
 * tasks, skills) keep their spelling. It fixes the obvious; the person reviews the text before it is sent.
 */

export interface DictationVocabulary {
  /** Agent names: "arroba Builder" becomes `@Builder`, and a name keeps its spelling. */
  agents: string[];
  /** Other names kept as Cortex spells them: file paths, task titles, and skills as `/name`. */
  terms: string[];
}

/** Markers engines write for sounds that are not speech: `[BLANK_AUDIO]`, `(risos)`, `*cough*`. */
const NOISE = /\[[^\]]*\]|\*[^*\n]{1,40}\*|\((?:[^()\w]*(?:m[uú]sica|music|risos?|laughs?|laughter|tosse|coughs?|aplausos|applause|sil[eê]ncio|silence|inaud[ií]vel|inaudible|ru[ií]do|noise|suspiros?|sighs?|respira[çc][ãa]o|breathing)[^()\w]*)\)/giu;

/** Spoken punctuation, longest first: replaced only as whole words. */
const SPOKEN: [RegExp, string][] = [
  [/\bnovo par[áa]grafo\b|\bnew paragraph\b/giu, "\n\n"],
  [/\bnova linha\b|\bnew line\b/giu, "\n"],
  [/\bponto de interroga[çc][ãa]o\b|\bquestion mark\b/giu, "?"],
  [/\bponto de exclama[çc][ãa]o\b|\bexclamation (?:mark|point)\b/giu, "!"],
  [/\bponto e v[íi]rgula\b|\bsemicolon\b/giu, ";"],
  [/\bponto final\b|\bfull stop\b/giu, "."],
  [/\bv[íi]rgula\b|\bcomma\b/giu, ","],
];

/** Hesitations, as whole words; `um` only when the text is not Portuguese, where it is "a". */
const FILLER = /^(?:a+h+[nm]*|ã+h*|h+ã+|hum+|h+m+|m{2,}|u+h+m*|e+r+m*|e+h{2,}|é{2,}|e{3,}|a{3,})$/iu;
const FILLER_EN = /^u+m+$/iu;
const PORTUGUESE = /(?<!\p{L})(?:que|não|para|com|uma|você|está|isso|então|por|de|do|da|em|no|na|o|os|as)(?!\p{L})/giu;

/** Words that join the parts of a name: "auth ponto service ponto ts" is `auth.service.ts`. */
const JOINERS = new Set(["ponto", "dot", "barra", "slash", "underline", "underscore", "traço", "hífen", "hifen", "dash", "hyphen"]);
const SKILL_PREFIX = new Set(["barra", "slash"]);
const MENTION_PREFIX = new Set(["arroba"]);
/** The most words a spoken name may take. */
const MAX_NAME_WORDS = 6;

/** A name as compared: lower case, letters and digits only. */
function key(text: string): string {
  return text.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "").replace(/[^\p{L}\p{N}]/gu, "");
}

interface Name {
  /** As Cortex spells it. */
  text: string;
  kind: "agent" | "term" | "skill";
}

function names(vocabulary: DictationVocabulary): Map<string, Name> {
  const known = new Map<string, Name>();
  const add = (text: string, kind: Name["kind"]) => {
    const found = key(text);
    // Too short to tell from an ordinary word.
    if (found.length >= 3 && !known.has(`${kind === "skill" ? "/" : ""}${found}`)) {
      known.set(`${kind === "skill" ? "/" : ""}${found}`, { text, kind });
    }
  };
  for (const agent of vocabulary.agents) add(agent, "agent");
  for (const term of vocabulary.terms) {
    if (term.startsWith("/")) add(term, "skill");
    else add(term, "term");
  }
  return known;
}

/** A word with its punctuation apart, so "Builder," still matches `Builder`. */
interface Token {
  lead: string;
  word: string;
  trail: string;
}

function tokens(line: string): Token[] {
  return line
    .split(/\s+/u)
    .filter((part) => part !== "")
    .map((part) => {
      const match = /^([^\p{L}\p{N}@/]*)(.*?)([,.;:!?]*)$/u.exec(part);
      return match ? { lead: match[1], word: match[2], trail: match[3] } : { lead: "", word: part, trail: "" };
    });
}

/** The words of a line with the names of `known` put back as Cortex spells them. */
function restoreNames(words: Token[], known: Map<string, Name>): Token[] {
  const out: Token[] = [];
  for (let start = 0; start < words.length; start += 1) {
    let matched: { end: number; text: string } | null = null;
    const first = words[start].word.toLowerCase();
    const mention = MENTION_PREFIX.has(first);
    const skill = SKILL_PREFIX.has(first);
    const from = mention || skill ? start + 1 : start;
    // The longest name wins.
    for (let end = Math.min(words.length, from + MAX_NAME_WORDS); end > from; end -= 1) {
      const span = words.slice(from, end);
      // A name ends at punctuation spoken inside it: "Builder, please" is not one name.
      if (span.slice(0, -1).some((token) => token.trail !== "")) continue;
      const spoken = span.filter((token, index) => index === 0 || !JOINERS.has(token.word.toLowerCase()));
      if (JOINERS.has(span[0].word.toLowerCase())) continue;
      const found = known.get(`${skill ? "/" : ""}${key(spoken.map((token) => token.word).join(""))}`);
      if (!found || (skill && found.kind !== "skill") || (!skill && found.kind === "skill")) continue;
      if (mention && found.kind !== "agent") continue;
      matched = { end, text: mention ? `@${found.text}` : found.text };
      break;
    }
    if (matched) {
      out.push({ lead: words[start].lead, word: matched.text, trail: words[matched.end - 1].trail });
      start = matched.end - 1;
    } else {
      out.push(words[start]);
    }
  }
  return out;
}

function isFiller(word: string, portuguese: boolean): boolean {
  return FILLER.test(word) || (!portuguese && FILLER_EN.test(word));
}

/** Without hesitations and involuntary repeats of one or two words. */
function tidyWords(words: Token[], portuguese: boolean): Token[] {
  const out: Token[] = [];
  for (const token of words) {
    const previous = out.at(-1);
    if (isFiller(token.word, portuguese)) {
      // A hesitation that carried punctuation leaves it on the word before.
      if (previous && token.trail !== "" && previous.trail === "") previous.trail = token.trail;
      continue;
    }
    if (previous && previous.trail === "" && token.lead === "" && same(previous.word, token.word)) {
      previous.trail = token.trail;
      continue;
    }
    out.push({ ...token });
  }
  return collapsePairs(out);
}

function same(a: string, b: string): boolean {
  return a !== "" && a.toLowerCase() === b.toLowerCase();
}

/** "eu vou eu vou fazer" becomes "eu vou fazer": a pair of words said again at once, with no punctuation between. */
function collapsePairs(words: Token[]): Token[] {
  const out: Token[] = [];
  for (const token of words) {
    out.push(token);
    const n = out.length;
    if (
      n >= 4 &&
      out[n - 4].trail === "" &&
      out[n - 3].trail === "" &&
      out[n - 2].trail === "" &&
      same(out[n - 4].word, out[n - 2].word) &&
      same(out[n - 3].word, out[n - 1].word)
    ) {
      out.splice(n - 2, 2);
      out[n - 3] = { ...out[n - 3], trail: token.trail };
    }
  }
  return out;
}

function joinUnderscores(text: string): string {
  return text.replace(/(\S)\s+(?:underscore|underline)\s+(\S)/giu, "$1_$2");
}

/** Whether a word is a name to write as is: a mention, a skill, a path or an identifier. */
function verbatim(word: string): boolean {
  return /^[@/]/u.test(word) || /[._/\\]/u.test(word.replace(/[.,;:!?]+$/u, ""));
}

/** A capital at the start of each sentence, except on a name written as is. */
function capitalize(text: string): string {
  return text.replace(/(^|[.!?]\s+|\n+)(\S+)/gu, (whole, gap: string, word: string) =>
    verbatim(word) || !/^\p{Ll}/u.test(word) ? whole : `${gap}${word[0].toUpperCase()}${word.slice(1)}`,
  );
}

/** `raw` as it is ready to review and send. */
export function cleanDictation(raw: string, vocabulary: DictationVocabulary): string {
  const portuguese = (raw.match(PORTUGUESE) ?? []).length >= 2;
  let text = raw.replace(NOISE, " ");
  for (const [spoken, mark] of SPOKEN) text = text.replace(spoken, mark === "\n" || mark === "\n\n" ? ` ${mark} ` : `${mark} `);
  text = joinUnderscores(text);
  const known = names(vocabulary);
  const lines = text
    .split(/(\n+)/u)
    .map((part) => {
      if (part.startsWith("\n")) return part;
      const words = restoreNames(tidyWords(tokens(part), portuguese), known);
      return words
        .map((token) => `${token.lead}${token.word}${token.trail}`)
        .filter((word) => word !== "")
        .join(" ");
    })
    .join("");
  text = lines
    // Punctuation sits against the word before it, once.
    .replace(/\s+([,.;:!?])/gu, "$1")
    .replace(/([,;:])(?:\s*[,;:])+/gu, "$1")
    .replace(/([.!?])(?:\s*[.,;:])+/gu, "$1")
    .replace(/^[\s,.;:]+/u, "")
    .replace(/[ \t]+/gu, " ")
    .replace(/ *\n */gu, "\n")
    .trim();
  text = capitalize(text);
  const last = text.split(/\s+/u).at(-1) ?? "";
  if (text !== "" && /[\p{L}\p{N}]$/u.test(text) && !verbatim(last) && text.split(/\s+/u).length >= 3) text += ".";
  return text;
}
