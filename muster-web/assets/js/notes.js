// The shared notes, as the reader shows them: what agents left for each other
// on this floor.
import { ago } from "./format.js";
import { AuthorMark, authorTitle, html } from "./marks.js";
import { Markdown } from "./markdown.js";

/** What the reader says when the floor has no notes. */
export const NO_NOTES = "No notes on this floor yet. Agents leave here what the next one needs.";
/** What a line of a note is stripped of to be its excerpt: heading, list and emphasis marks. */
const LINE_MARKS = /^[#>\-*\s]+|[*`]/g;

/** `notes`, newest first. */
export function newestFirst(notes) {
  return [...notes].sort((a, b) => b.at - a.at);
}

/** The first line of `body` that says something, without its marks. */
export function excerpt(body) {
  return body.split("\n").map((line) => line.replace(LINE_MARKS, "").trim()).find(Boolean) ?? "";
}

/** One note, whole: its name, who left it and when, and its body. */
function Note({ note, time }) {
  return html`<article class="page">
    <h3>${note.key}</h3>
    <div class="meta">
      <span class="who"><${AuthorMark} author=${note.author} /></span>
      <b title=${note.label}>${authorTitle(note.author)}</b><span>${ago(note.at, time)}</span>
    </div>
    <${Markdown} text=${note.body} />
  </article>`;
}

/** The reader's entries for `notes`, newest first. */
export function noteEntries(notes) {
  return newestFirst(notes).map((note) => ({
    id: note.key,
    author: note.author,
    title: note.key,
    line: excerpt(note.body),
    at: note.at,
    words: `${note.key} ${note.label} ${note.body}`,
    page: (time) => html`<${Note} note=${note} time=${time} />`,
  }));
}
