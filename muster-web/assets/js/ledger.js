// The ledger, as the reader shows it: what agents recorded about their work
// on this floor, a thread for each todo, told from its newest entry back.
import { ago, tally } from "./format.js";
import { AuthorMark, html } from "./marks.js";

/** What the reader says when nothing is recorded. */
export const NO_LEDGER = "Nothing recorded on this floor yet. Agents write here what they set out to do, decide and hand over.";
/** The list's first line, every entry whatever its thread. */
const ALL = { id: "all", title: "All work" };
/** The thread of the entries that belong to no todo. */
const LOOSE = { id: "loose", title: "Outside any todo" };
/** What a thread whose todo was deleted is called. */
const DELETED = "A deleted todo";
/** Before a todo's id, so none reads as one of the lines above. */
const TODO_PREFIX = "todo:";
/** What entries are counted as. */
export const ENTRY = { one: "entry", many: "entries" };
/** What each kind of entry is called. */
const KINDS = {
  "intent": "Intent",
  "status": "Status",
  "decision": "Decision",
  "handover": "Handover",
};
/** What each standing of a todo is called. */
const STATUSES = {
  "pending": "Open",
  "in-progress": "In progress",
  "done": "Done",
};

/** One entry: its kind, who wrote it and when, and what it says; `heading` names its todo. */
function Recorded({ entry, heading, time }) {
  return html`<li class="recorded" data-entry=${entry.entry}>
    <div class="meta">
      <span class="tag" data-tag=${entry.entry}>${KINDS[entry.entry]}</span>
      <span class="who"><${AuthorMark} author=${entry.author} /></span>
      <b>${entry.label}</b><span>${ago(entry.at, time)}</span>
    </div>
    ${heading && html`<div class="from">${heading}</div>`}
    <p class="said">${entry.body}</p>
  </li>`;
}

/** What the todo of `thread` is called. */
function threadTitle(thread) {
  return thread ? (thread.title ?? DELETED) : LOOSE.title;
}

/** A thread, whole: its title, where its todo stands, and its entries, newest first. */
function Thread({ title, status, entries, named, more, time }) {
  return html`<article class="page">
    <h3>${title}</h3>
    <div class="meta">
      ${status && html`<span class="tag" data-tag=${status}>${STATUSES[status]}</span>`}
      <span>${tally(entries.length, more, ENTRY).words}</span>
    </div>
    <ol class="timeline">
      ${entries.map(
        (entry) =>
          html`<${Recorded}
            key=${entry.id}
            entry=${entry}
            heading=${named && entry.thread ? threadTitle(entry.thread) : null}
            time=${time}
          />`,
      )}
    </ol>
  </article>`;
}

/** The entry of the reader's list for the entries `entries`, newest first, of one thread. */
function threadEntry({ id, title, status, entries, named = false, more = false }) {
  const [newest] = entries;
  return {
    id,
    author: newest.author,
    title,
    line: `${KINDS[newest.entry]}: ${newest.body}`,
    at: newest.at,
    tag: status ? { id: status, word: STATUSES[status] } : null,
    words: [title, ...entries.map((entry) => `${entry.label} ${entry.entry} ${entry.body}`)].join(" "),
    page: (time) =>
      html`<${Thread} title=${title} status=${status} entries=${entries} named=${named} more=${more} time=${time} />`,
  };
}

/** The reader's entries for `ledger`: all of it, then each thread, the one written to last first. */
export function ledgerEntries(ledger) {
  const { entries, more } = ledger;
  if (!entries.length) return [];
  const threads = new Map();
  for (const entry of entries) {
    const id = entry.thread ? TODO_PREFIX + entry.thread.id : LOOSE.id;
    if (!threads.has(id)) {
      threads.set(id, { id, title: threadTitle(entry.thread), status: entry.thread?.status, entries: [] });
    }
    threads.get(id).entries.push(entry);
  }
  return [threadEntry({ ...ALL, entries, named: true, more }), ...[...threads.values()].map((thread) => threadEntry({ ...thread, more }))];
}
