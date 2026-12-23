// The reader: the notes, the ledger and the mail, each a list beside the
// entry being read. Where there is no room for both, it shows one at a time.
import { useEffect, useRef, useState } from "./vendor/preact/hooks.mjs";
import { focusLost } from "./focus.js";
import { ago } from "./format.js";
import { AuthorMark, Icon, PANEL, html, line } from "./marks.js";
import { NO_LEDGER, ledgerEntries } from "./ledger.js";
import { NO_MAIL, mailEntries } from "./mail.js";
import { NO_NOTES, noteEntries } from "./notes.js";
import { now } from "./stream.js";

/** Each tab: the panel it is, its title, line icon and what it says when empty. */
export const TABS = [
  { panel: PANEL.notes, title: "Notes", icon: line("sticky-note"), none: NO_NOTES },
  { panel: PANEL.ledger, title: "Ledger", icon: line("scroll-text"), none: NO_LEDGER },
  { panel: PANEL.mail, title: "Messages", icon: line("message-square"), none: NO_MAIL },
];
/** The reader's own line icons. */
const CLOSE_ICON = line("x");
const BACK_ICON = line("arrow-left");
/** The words of its controls. */
const TABS_LABEL = "What to read";
const FILTER = "Filter";
const CLOSE = "Close";
const BACK = "Back to the list";
/** What the list says when the filter leaves nothing. */
const NO_MATCH = "Nothing matches.";

/** What the reader lists under the tab `panel`. */
function entriesOf(panel, { notes, ledger, mail }) {
  switch (panel) {
    case PANEL.ledger:
      return ledgerEntries(ledger);
    case PANEL.mail:
      return mailEntries(mail);
    default:
      return noteEntries(notes);
  }
}

/** One line of the list, a button that opens its entry. */
function Row({ entry, current, time, onOpen }) {
  return html`<button type="button" class="row" aria-current=${current ? "true" : undefined} onClick=${onOpen}>
    <span class="who"><${AuthorMark} author=${entry.author} /></span>
    <span class="about">
      <span class="top"><b>${entry.title}</b>${entry.at !== null && html`<small>${ago(entry.at, time)}</small>`}</span>
      <span class="line">${entry.tag && html`<span class="tag" data-tag=${entry.tag.id}>${entry.tag.word}</span>`}${entry.issue && html`<span class="tag" data-tag="issue">${entry.issue}</span>`}${entry.line}</span>
    </span>
  </button>`;
}

/** The tabs, the open one marked, each with how many it holds. */
function Tabs({ panel, counts, onTab }) {
  return html`<div class="tabs" role="group" aria-label=${TABS_LABEL}>
    ${TABS.map(
      (tab) =>
        html`<button
          type="button"
          key=${tab.panel}
          data-tab=${tab.panel}
          aria-pressed=${tab.panel === panel ? "true" : "false"}
          onClick=${() => onTab(tab.panel)}
        >
          <${Icon} name=${tab.icon} /><span>${tab.title}</span>${counts[tab.panel] && html`<small>${counts[tab.panel].number}</small>`}
        </button>`,
    )}
  </div>`;
}

/**
 * The reader open on `panel`, holding the `notes` and `ledger` of `project`
 * and the `mail` of every floor. It reads the entry picked, and the first
 * one, which follows the newest, until one is. A pick lasts while its tab
 * and floor stay open, it is still there and the filter is not typed in; the
 * filter as long as its tab. Focus moves into the reader as it opens and back
 * to its chip as it closes.
 */
export function Reader({ project, panel, notes, ledger, mail, counts, onTab, onClose }) {
  const ref = useRef(null);
  const pageRef = useRef(null);
  const listRef = useRef(null);
  const opener = useRef(null);
  const returning = useRef(false);
  const arriving = useRef(false);
  const [typed, setTyped] = useState({ panel, words: "" });
  const [picked, setPicked] = useState(null);
  const time = now.value;
  const tab = TABS.find((known) => known.panel === panel);
  const all = entriesOf(panel, { notes, ledger, mail });
  const filter = typed.panel === panel ? typed.words : "";
  const wanted = filter.trim().toLowerCase();
  const entries = wanted ? all.filter((entry) => entry.words.toLowerCase().includes(wanted)) : all;
  const scope = JSON.stringify([project, panel]);
  const chosen = picked?.scope === scope ? entries.find((entry) => entry.id === picked.id) : null;
  const reading = chosen ?? entries[0];
  const opened = useRef(panel);
  opened.current = panel;

  useEffect(() => {
    const reader = ref.current;
    reader?.focus({ preventScroll: true });
    return () => {
      if (focusLost(reader)) document.getElementById(`${opened.current}-chip`)?.focus({ preventScroll: true });
    };
  }, []);

  useEffect(() => {
    if (pageRef.current) pageRef.current.scrollTop = 0;
  }, [scope, reading?.id]);

  // With room for one at a time, picking a row hides the list it was on.
  useEffect(() => {
    if (!arriving.current) return;
    arriving.current = false;
    if (!listRef.current?.offsetParent) pageRef.current?.focus({ preventScroll: true });
  }, [picked]);

  /** Filters by `words`, showing the list they narrow. */
  function filterBy(words) {
    setTyped({ panel, words });
    setPicked(null);
  }

  /** Shows the list again, with focus on the row that was picked. */
  function goBack() {
    returning.current = true;
    setPicked(null);
  }

  useEffect(() => {
    if (picked || !returning.current) return;
    returning.current = false;
    const row = opener.current;
    (row?.isConnected ? row : ref.current)?.focus({ preventScroll: true });
  }, [picked]);

  return html`<section
    class="reader"
    id=${panel}
    ref=${ref}
    tabindex="-1"
    aria-label=${tab.title}
    data-reading=${chosen ? "" : undefined}
    onClick=${(event) => event.stopPropagation()}
  >
    <header>
      <${Tabs}
        panel=${panel}
        counts=${counts}
        onTab=${onTab}
      />
      <input
        type="search"
        placeholder=${FILTER}
        aria-label=${`${FILTER} ${tab.title.toLowerCase()}`}
        value=${filter}
        onInput=${(event) => filterBy(event.currentTarget.value)}
      />
      <button type="button" class="close" aria-label=${CLOSE} onClick=${onClose}><${Icon} name=${CLOSE_ICON} /></button>
    </header>
    ${all.length === 0
      ? html`<p class="none">${tab.none}</p>`
      : html`<div class="shelf">
          <nav class="list" ref=${listRef} aria-label=${tab.title}>
            ${entries.map(
              (entry) =>
                html`<${Row}
                  key=${entry.id}
                  entry=${entry}
                  current=${entry === reading}
                  time=${time}
                  onOpen=${(event) => {
                    opener.current = event.currentTarget;
                    arriving.current = true;
                    setPicked({ scope, id: entry.id });
                  }}
                />`,
            )}
            ${entries.length === 0 && html`<p class="none">${NO_MATCH}</p>`}
          </nav>
          <div class="reading" ref=${pageRef} tabindex="0" role="region" aria-label=${reading?.title}>
            <button type="button" class="back" onClick=${goBack}><${Icon} name=${BACK_ICON} />${BACK}</button>
            ${reading?.page(time)}
          </div>
        </div>`}
  </section>`;
}
