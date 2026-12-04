import { Fragment, useMemo, type ReactNode } from "react";
import { Lexer, type MarkedToken, type Token, type Tokens } from "marked";

import styles from "./Markdown.module.css";

/** How a run of prose is drawn: as it is, or with something marked in it. Never applied to code. */
type Draw = (text: string) => ReactNode;

const asIs: Draw = (text) => text;

/** `null` when the parser gives up on a text: it is then shown as written. */
function parse(text: string): Token[] | null {
  try {
    return new Lexer({ gfm: true, breaks: true }).lex(text);
  } catch {
    return null;
  }
}

/** Whether a link's words already are its address: a bare URL, an e-mail address, `www.…`. */
function bare({ href, text }: Tokens.Link): boolean {
  return href === text || href === `mailto:${text}` || href === `http://${text}`;
}

function nodes(tokens: Token[], draw: Draw): ReactNode {
  return tokens.map((token, index) => <Fragment key={index}>{node(token as MarkedToken, draw)}</Fragment>);
}

function node(token: MarkedToken, draw: Draw): ReactNode {
  switch (token.type) {
    case "space":
      return null;
    case "paragraph":
      return <p>{nodes(token.tokens, draw)}</p>;
    case "heading": {
      // Below the headings of the page.
      const Level = `h${Math.min(token.depth + 2, 6)}` as "h3" | "h4" | "h5" | "h6";
      return <Level>{nodes(token.tokens, draw)}</Level>;
    }
    case "code":
      return <pre>{token.text}</pre>;
    case "blockquote":
      return <blockquote>{nodes(token.tokens, draw)}</blockquote>;
    case "hr":
      return <hr />;
    case "list": {
      const items = token.items.map((item, index) => (
        <li key={index} className={item.task ? styles.task : undefined}>
          {nodes(item.tokens, draw)}
        </li>
      ));
      return token.ordered ? <ol start={token.start === "" ? undefined : token.start}>{items}</ol> : <ul>{items}</ul>;
    }
    case "checkbox":
      return <input type="checkbox" checked={token.checked} disabled readOnly aria-label={token.checked ? "Done" : "Not done"} />;
    case "table": {
      const align = (column: number) => ({ textAlign: token.align[column] ?? undefined });
      return (
        <div className={styles.table}>
          <table>
            <thead>
              <tr>
                {token.header.map((cell, column) => (
                  <th key={column} style={align(column)}>
                    {nodes(cell.tokens, draw)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {token.rows.map((row, index) => (
                <tr key={index}>
                  {row.map((cell, column) => (
                    <td key={column} style={align(column)}>
                      {nodes(cell.tokens, draw)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
    case "text":
      return "tokens" in token && token.tokens ? nodes(token.tokens, draw) : draw(token.text);
    case "escape":
      return token.text;
    case "strong":
      return <strong>{nodes(token.tokens, draw)}</strong>;
    case "em":
      return <em>{nodes(token.tokens, draw)}</em>;
    case "del":
      return <del>{nodes(token.tokens, draw)}</del>;
    case "codespan":
      return <code>{token.text}</code>;
    case "br":
      return <br />;
    case "link":
      // The window cannot open a browser, and a link must never take it away from the app: the address is shown.
      return bare(token as Tokens.Link) ? (
        <span className={styles.address}>{token.text}</span>
      ) : (
        <>
          {nodes(token.tokens ?? [], draw)} <span className={styles.address}>({token.href})</span>
        </>
      );
    case "image":
      // Never loaded: an address written by a model could carry data out.
      return (
        <>
          [image: {token.text}] <span className={styles.address}>({token.href})</span>
        </>
      );
    default: {
      // HTML, a `[name]: address` line and anything unknown: shown as written, so nothing an agent said goes missing.
      const { raw } = token as Tokens.Generic;
      const block = token.type === "def" || (token.type === "html" && token.block);
      return block ? <p>{raw.trimEnd()}</p> : raw;
    }
  }
}

/**
 * Agent text as Markdown (GitHub flavoured, every line break kept). The text is untrusted: it only ever becomes React
 * elements made here, never an HTML string.
 */
export function Markdown({ text, draw = asIs }: { text: string; draw?: Draw }) {
  const tokens = useMemo(() => parse(text), [text]);
  return <div className={styles.markdown}>{tokens ? nodes(tokens, draw) : <p>{text}</p>}</div>;
}
