// The dock: the chips that open the reader, and how many of the floor stand in each room.
import { Icon, ROOM, html } from "./marks.js";
import { TABS } from "./reader.js";

/** The order the counters read in, the rooms that need a look first. */
const TALLY_ORDER = [ROOM.failed, ROOM.restarting, ROOM.starting, ROOM.running, ROOM.off];
/** What each chip says when its tab holds nothing. */
const NONE = { notes: "Nothing left yet", ledger: "Nothing recorded yet", mail: "No agent has written yet" };

/** A chip that opens the reader on `tab`, showing the words of its `newest` entry and its `count`. */
function Chip({ tab, newest, count, open, onToggle }) {
  return html`<button
    type="button"
    class="chip"
    id=${`${tab.panel}-chip`}
    aria-expanded=${open ? "true" : "false"}
    aria-controls=${tab.panel}
    onClick=${(event) => {
      event.stopPropagation();
      onToggle();
    }}
  >
    <span class="note-icon"><${Icon} name=${tab.icon} /></span>
    <p>${tab.title}<span>${newest || NONE[tab.panel]}</span></p>
    ${count && html`<span class="more">${count.words}</span>`}
  </button>`;
}

/** One counter per room anyone stands in. */
function Tally({ processes }) {
  return html`<div class="tally">
    ${TALLY_ORDER.map((room) => {
      const count = processes.filter((process) => process.room === room.id).length;
      return (
        count > 0 &&
        html`<span
          class="count"
          key=${room.id}
          data-room=${room.id}
          title=${`${count} ${room.word.toLowerCase()}`}
          style=${{ "--state": room.color }}
        >
          <${Icon} name=${room.icon} /><b>${count}</b>
        </span>`
      );
    })}
  </div>`;
}

/**
 * The dock under the floor: a chip for each of the reader's tabs, with the
 * words of the `newest` entry and the `counts` of each by panel. `open` names the panel
 * open, if any, and `onToggle` flips one by name.
 */
export function Dock({ processes, newest, counts, open, onToggle }) {
  return html`<div class="dock">
    <div class="chips">
      ${TABS.map(
        (tab) =>
          html`<${Chip}
            key=${tab.panel}
            tab=${tab}
            newest=${newest[tab.panel]}
            count=${counts[tab.panel]}
            open=${open === tab.panel}
            onToggle=${() => onToggle(tab.panel)}
          />`,
      )}
    </div>
    <${Tally} processes=${processes} />
  </div>`;
}
