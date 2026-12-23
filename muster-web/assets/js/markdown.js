// Markdown as agents write it in notes, drawn as elements holding text: the
// page never parses HTML, so nothing a note says can become markup. Only what
// helps reading is drawn (headings, lists, quotes, code, tables as written);
// a link stays text, as anyone on the machine can write a note.
import { useMemo } from "./vendor/preact/hooks.mjs";
import { html } from "./marks.js";

/** Where a line ends, in every form that also stops a pattern's `.`. */
const LINE_END = /\r\n|[\n\r\u2028\u2029]/;
/** What opens a block of code, and closes one when nothing follows it. */
const FENCE = /^\s*(`{3,}|~{3,})([^`]*)$/;
/** A heading: its marks and its text. */
const HEADING = /^(#{1,6})\s+(.*)$/;
/** A list item: its indent, its mark and its text. */
const ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;
/** A quoted line's text. */
const QUOTE = /^\s*>\s?(.*)$/;
/** A table's line, kept as written so its columns line up. */
const TABLE = /^\s*\|/;
/** A rule across the page. */
const RULE = /^\s*([-*_])(\s*\1){2,}\s*$/;
/** The spans drawn inside a line: code, then bold. */
const SPANS = /(`[^`]+`|\*\*[^*]+\*\*)/;
/** What marks a span as code, and as bold. */
const CODE_MARK = "`";
const BOLD_MARK = "**";
/** Spaces of indent one level of a list takes, and a tab stands for. */
const INDENT = 2;
const TAB = " ".repeat(INDENT);
/** The deepest a list is drawn. */
const DEEPEST = 4;
/** The mark an unnumbered item wears. */
const BULLET = "\u2022";

/** `text` with its code and bold spans drawn. */
function spans(text) {
  return text.split(SPANS).map((part) => {
    if (part.length > 2 && part.startsWith(CODE_MARK) && part.endsWith(CODE_MARK)) {
      return html`<code>${part.slice(1, -1)}</code>`;
    }
    if (part.length > 4 && part.startsWith(BOLD_MARK) && part.endsWith(BOLD_MARK)) {
      return html`<strong>${spans(part.slice(2, -2))}</strong>`;
    }
    return part;
  });
}

/** The kind of block `line` belongs to, a paragraph when nothing marks it. */
function kindOf(line) {
  if (!line.trim()) return "blank";
  if (HEADING.test(line)) return "heading";
  if (RULE.test(line)) return "rule";
  if (ITEM.test(line)) return "item";
  if (QUOTE.test(line)) return "quote";
  if (TABLE.test(line)) return "table";
  return "text";
}

/** Whether `line` closes the block of code `opened` opened: the same mark, no shorter, and nothing after it. */
function closes(line, opened) {
  const [, mark, after] = line.match(FENCE) ?? [];
  return Boolean(mark?.startsWith(opened)) && !after.trim();
}

/** The list item `line` writes: how deep it stands, the mark it wears and its text. */
function item(line) {
  const [, indent, mark, text] = line.match(ITEM);
  const depth = Math.min(DEEPEST, Math.floor(indent.replaceAll("\t", TAB).length / INDENT));
  return { depth, mark: /\d/.test(mark) ? mark : BULLET, text };
}

/** `text` as blocks, each `{ kind, lines }`: a run of lines of one kind, a list's as its items. */
function blocks(text) {
  const found = [];
  let fence = null;
  for (const line of text.split(LINE_END)) {
    const last = found.at(-1);
    if (fence) {
      if (closes(line, fence)) fence = null;
      else last.lines.push(line);
      continue;
    }
    const opened = line.match(FENCE);
    if (opened) {
      fence = opened[1];
      found.push({ kind: "code", lines: [] });
      continue;
    }
    const kind = kindOf(line);
    const entry = kind === "item" ? item(line) : line;
    if (kind === "text" && last?.kind === "item") last.lines.at(-1).text += ` ${line.trim()}`;
    else if (last?.kind === kind && kind !== "heading") last.lines.push(entry);
    else found.push({ kind, lines: [entry] });
  }
  return found.filter((block) => block.kind !== "blank");
}

/** One block, drawn by its kind. */
function Block({ block }) {
  const { kind, lines } = block;
  switch (kind) {
    case "heading":
      return html`<h4>${spans(lines[0].match(HEADING)[2])}</h4>`;
    case "rule":
      return html`<hr />`;
    case "item":
      return html`<ul>
        ${lines.map(({ depth, mark, text }) => html`<li style=${{ "--depth": depth }} data-mark=${mark}>${spans(text)}</li>`)}
      </ul>`;
    case "quote":
      return html`<blockquote>${spans(lines.map((line) => line.match(QUOTE)[1]).join("\n"))}</blockquote>`;
    case "code":
    case "table":
      return html`<pre>${lines.join("\n")}</pre>`;
    default:
      return html`<p>${spans(lines.join("\n"))}</p>`;
  }
}

/** `text`, written in Markdown, drawn for reading; read again only when it changes, never by the page's clock. */
export function Markdown({ text }) {
  return useMemo(
    () => html`<div class="prose">${blocks(text).map((block) => html`<${Block} block=${block} />`)}</div>`,
    [text],
  );
}
