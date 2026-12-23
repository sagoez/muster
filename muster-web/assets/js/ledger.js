// The ledger, as the reader shows it: what agents recorded about their work
// on this floor, a thread for each todo, told from its newest entry back.
import { ago, counted, tally } from "./format.js";
import { AuthorMark, Prose, html } from "./marks.js";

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

/** What each tracker is called. */
const TRACKERS = {
  "linear": "Linear",
  "jira": "Jira",
};
/** The list's line for the tracker the ledger is sent to. */
const CONNECTION = "connection";
/** Who connects a floor to a tracker. */
const CONNECTOR = "human";
/** What linked todos are counted as. */
const LINKED = { one: "todo linked", many: "todos linked" };
/** The words of a paused connection. */
const PAUSED = { word: "Paused", next: "Once it is fixed, run `muster tracker resume` in this project." };
/** What a connection says while no todo is linked. */
const NO_LINKS = "No todo is linked to an issue yet. `muster todo link` links one.";
/** What the address of an issue the page links to starts with. */
const HTTPS = "https://";

/** What `tracker` is called, with its team. */
function trackerTitle(tracker) {
  return `${TRACKERS[tracker.kind] ?? tracker.kind} ${tracker.team}`;
}

/** The issue of `link`, opening in a tab of its own once its address is known. */
function Issue({ link }) {
  if (!link.url?.startsWith(HTTPS)) return html`<b>${link.issue}</b>`;
  return html`<a class="issue" href=${link.url} target="_blank" rel="noopener noreferrer">${link.issue}</a>`;
}

/** How the delivery of the entries of `link` stands, in words. */
function delivery(link) {
  const counts = [`${link.sent} sent`];
  if (link.waiting) counts.push(`${link.waiting} waiting`);
  if (link.refused) counts.push(`${link.refused} refused`);
  return counts.join(", ");
}

/** The issue a thread is sent to, how that stands, and why its newest failed entry did. */
function Delivery({ link, paused }) {
  return html`<div class="delivery">
    <div class="meta">
      <${Issue} link=${link} /><span>${delivery(link)}</span>
      ${paused && html`<span class="tag" data-tag="paused">${PAUSED.word}</span>`}
    </div>
    ${link.failure && html`<p class="failure">${link.failure}</p>`}
  </div>`;
}

/** The connection, whole: its site, why it is paused, and each linked todo with its issue. */
function Connection({ tracker, links }) {
  return html`<article class="page">
    <h3>${trackerTitle(tracker)}</h3>
    <div class="meta">
      ${tracker.paused && html`<span class="tag" data-tag="paused">${PAUSED.word}</span>`}
      ${tracker.site && html`<span>${tracker.site}</span>`}
      <span>${counted(links.length, LINKED)}</span>
    </div>
    ${tracker.paused && html`<p class="said">${`${tracker.paused}. `}<${Prose} text=${PAUSED.next} /></p>`}
    ${links.length === 0 && html`<p class="said"><${Prose} text=${NO_LINKS} /></p>`}
    <ul class="links">
      ${links.map(
        (link) =>
          html`<li key=${link.todo}><b>${threadTitle(link.thread)}</b><${Delivery} link=${link} /></li>`,
      )}
    </ul>
  </article>`;
}

/** The entry of the reader's list for the tracker `tracker` and its linked todos. */
function connectionEntry(tracker, links) {
  const title = trackerTitle(tracker);
  return {
    id: CONNECTION,
    author: CONNECTOR,
    title,
    line: tracker.paused ?? counted(links.length, LINKED),
    at: null,
    tag: tracker.paused ? { id: "paused", word: PAUSED.word } : null,
    words: [title, ...links.map((link) => `${link.issue} ${threadTitle(link.thread)}`)].join(" "),
    page: () => html`<${Connection} tracker=${tracker} links=${links} />`,
  };
}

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

/** A thread, whole: its title, where its todo stands, the issue it is sent to, and its entries, newest first. */
function Thread({ title, status, entries, named, more, link, paused, time }) {
  return html`<article class="page">
    <h3>${title}</h3>
    <div class="meta">
      ${status && html`<span class="tag" data-tag=${status}>${STATUSES[status]}</span>`}
      <span>${tally(entries.length, more, ENTRY).words}</span>
    </div>
    ${link && html`<${Delivery} link=${link} paused=${paused} />`}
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
function threadEntry({ id, title, status, entries, named = false, more = false, link = null, paused = false }) {
  const [newest] = entries;
  return {
    id,
    author: newest.author,
    title,
    line: `${KINDS[newest.entry]}: ${newest.body}`,
    at: newest.at,
    tag: status ? { id: status, word: STATUSES[status] } : null,
    issue: link?.issue,
    words: [title, link?.issue ?? "", ...entries.map((entry) => `${entry.label} ${entry.entry} ${entry.body}`)].join(" "),
    page: (time) =>
      html`<${Thread}
        title=${title}
        status=${status}
        entries=${entries}
        named=${named}
        more=${more}
        link=${link}
        paused=${paused}
        time=${time}
      />`,
  };
}

/** The reader's entries for `ledger`: all of it, the tracker it is sent to, then each thread, the one written to last first. */
export function ledgerEntries(ledger) {
  const { entries, more, tracker = null, links = [] } = ledger;
  const connection = tracker ? [connectionEntry(tracker, links)] : [];
  if (!entries.length) return connection;
  const linked = new Map(links.map((link) => [TODO_PREFIX + link.todo, link]));
  const threads = new Map();
  for (const entry of entries) {
    const id = entry.thread ? TODO_PREFIX + entry.thread.id : LOOSE.id;
    if (!threads.has(id)) {
      threads.set(id, { id, title: threadTitle(entry.thread), status: entry.thread?.status, entries: [] });
    }
    threads.get(id).entries.push(entry);
  }
  return [
    threadEntry({ ...ALL, entries, named: true, more }),
    ...connection,
    ...[...threads.values()].map((thread) =>
      threadEntry({ ...thread, more, link: linked.get(thread.id), paused: Boolean(tracker?.paused) }),
    ),
  ];
}
