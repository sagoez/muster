// Markdown as agents write it in notes, drawn as elements holding text: the
// page never parses HTML, so nothing a note says can become markup. Only what
// helps reading is drawn (headings, lists, quotes, code, tables as written);
// a link stays text, as anyone on the machine can write a note.
import { html } from "./marks.js";

/** What opens and closes a block of code. */
const FENCE = /^\s*(```|~~~)/;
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
/** Spaces of indent one level of a list takes. */
const INDENT = 2;
/** The deepest a list is drawn. */
const DEEPEST = 4;

/** `text` with its code and bold spans drawn. */
function spans(text) {
  return text.split(SPANS).map((part) => {
    if (part.length > 2 && part.startsWith(CODE_MARK) && part.endsWith(CODE_MARK)) {
      return html`<code>${part.slice(1, -1)}</code>`;
    }
    if (part.length > 4 && part.startsWith(BOLD_MARK) && part.endsWith(BOLD_MARK)) {
      return html`<strong>${part.slice(2, -2)}</strong>`;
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

/** `text` as blocks, each `{ kind, lines }`: a run of lines of one kind. */
function blocks(text) {
  const found = [];
  let fenced = false;
  for (const line of text.split("\n")) {
    const last = found.at(-1);
    if (FENCE.test(line)) {
      if (!fenced) found.push({ kind: "code", lines: [] });
      fenced = !fenced;
      continue;
    }
    if (fenced) {
      last.lines.push(line);
      continue;
    }
    const kind = kindOf(line);
    const wrapped = kind === "text" && last?.kind === "item";
    if (wrapped) last.lines.push(`${last.lines.pop()} ${line.trim()}`);
    else if (last?.kind === kind && kind !== "heading") last.lines.push(line);
    else found.push({ kind, lines: [line] });
  }
  return found.filter((block) => block.kind !== "blank");
}

/** One list item, indented by its depth, wearing the mark it was written with. */
function Item({ line }) {
  const [, indent, mark, text] = line.match(ITEM);
  const depth = Math.min(DEEPEST, Math.floor(indent.length / INDENT));
  return html`<li style=${{ "--depth": depth }} data-mark=${/\d/.test(mark) ? mark : "\u2022"}>${spans(text)}</li>`;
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
        ${lines.map((line) => html`<${Item} line=${line} />`)}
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

/** `text`, written in Markdown, drawn for reading. */
export function Markdown({ text }) {
  return html`<div class="prose">${blocks(text).map((block) => html`<${Block} block=${block} />`)}</div>`;
}
