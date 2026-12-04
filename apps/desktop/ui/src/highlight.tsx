import type { ReactNode } from "react";

import styles from "./highlight.module.css";

// One pass over the text: comments, strings, numbers, tags and keywords, in that order of precedence.
const TOKEN =
  /(\/\/[^\n]*|\/\*[\s\S]*?\*\/|^\s*#[^\n]*)|("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\])*`)|(\b\d+(?:\.\d+)?\b)|(<\/?[A-Za-z][\w.-]*|\/?>)|\b(const|let|var|function|return|import|from|export|default|if|else|for|while|class|new|async|await|type|interface|extends|true|false|null|undefined|def|fn|pub|use|mut|impl|struct|enum|match|self|this)\b/gm;

const CLASSES = [styles.comment, styles.string, styles.number, styles.tag, styles.keyword];

/**
 * Code as coloured spans, for the few lines a card or a feed shows. It is a light tokenizer, not a parser: good enough
 * to tell code from prose at a glance, never used to decide anything.
 */
export function highlight(code: string): ReactNode[] {
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of code.matchAll(TOKEN)) {
    const start = match.index;
    if (start > last) parts.push(code.slice(last, start));
    const group = match.slice(1).findIndex((value) => value !== undefined);
    parts.push(
      <span key={start} className={CLASSES[group]}>
        {match[0]}
      </span>,
    );
    last = start + match[0].length;
  }
  if (last < code.length) parts.push(code.slice(last));
  return parts;
}
