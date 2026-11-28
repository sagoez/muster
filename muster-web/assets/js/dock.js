// The dock: the notes and mail chips, and how many of the floor stand in each room.
import { atLeast, counted } from "./format.js";
import { Icon, PANEL, ROOM, html, line } from "./marks.js";
import { newestFirst } from "./notes.js";

/** The order the counters read in, the rooms that need a look first. */
const TALLY_ORDER = [ROOM.failed, ROOM.restarting, ROOM.starting, ROOM.running, ROOM.off];
/** The notes chip: its icon, title, what it counts, the panel it opens, and what it says with none. */
const NOTES_CHIP = {
  icon: line("sticky-note"),
  title: "Notes",
  noun: "note",
  panel: PANEL.notes,
  none: "Nothing left yet",
};
/** The mail chip, likewise. */
const MAIL_CHIP = {
  icon: line("message-square"),
  title: "Messages",
  noun: "message",
  panel: PANEL.mail,
  none: "No agent has written yet",
};

/**
 * A chip that opens the panel `chip` names, showing the body of `newest`,
 * with `count` of them, or at least that many when `more` are kept.
 */
function Chip({ chip, newest, count, more, open, onToggle }) {
  return html`<button
    type="button"
    class="chip"
    id=${`${chip.panel}-chip`}
    aria-expanded=${open ? "true" : "false"}
    aria-controls=${chip.panel}
    onClick=${(event) => {
      event.stopPropagation();
      onToggle();
    }}
  >
    <span class="note-icon"><${Icon} name=${chip.icon} /></span>
    <p>${chip.title}<span>${newest ? newest.body : chip.none}</span></p>
    ${count > 0 && html`<span class="more">${more ? atLeast(count, chip.noun) : counted(count, chip.noun)}</span>`}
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
 * The dock under the floor; `moreMail` says more messages are kept than
 * `mail` holds, `open` names the panel open, if any, and `onToggle` flips
 * one by name.
 */
export function Dock({ processes, notes, mail, moreMail, open, onToggle }) {
  return html`<div class="dock">
    <div class="chips">
      <${Chip}
        chip=${NOTES_CHIP}
        newest=${newestFirst(notes)[0]}
        count=${notes.length}
        more=${false}
        open=${open === NOTES_CHIP.panel}
        onToggle=${() => onToggle(NOTES_CHIP.panel)}
      />
      <${Chip}
        chip=${MAIL_CHIP}
        newest=${mail[0]}
        count=${mail.length}
        more=${moreMail}
        open=${open === MAIL_CHIP.panel}
        onToggle=${() => onToggle(MAIL_CHIP.panel)}
      />
    </div>
    <${Tally} processes=${processes} />
  </div>`;
}
