// The mail panel: what agents told each other, on every floor.
import { ago } from "./format.js";
import { AuthorMark, HUMAN_AUTHOR, PANEL, authorTitle, html } from "./marks.js";
import { now } from "./stream.js";

/** The panel's title and what it says under it. */
const TITLE = "Agent messages";
const SUBTITLE = "what agents told each other, on every floor";
/** What the panel says when no message is kept. */
const NO_MAIL = "No messages between agents yet.";
/** Between a message's sender and its recipient. */
const TO = "to";
/** Credits a message sent through the CLI, as agents read it: anyone on the machine may have run it. */
const VIA_CLI = "muster CLI";

/** Who sent a message of the kind `sender`: the CLI by name, an agent by its kind. */
function senderTitle(sender) {
  return sender === HUMAN_AUTHOR ? VIA_CLI : authorTitle(sender);
}

/** One message: who sent it to whom, from where, when, and its body as text. */
function Letter({ letter, time }) {
  return html`<article class="note">
    <span class="who" title=${letter.label}><${AuthorMark} author=${letter.sender} /></span>
    <div>
      <div class="meta">
        <b title=${letter.label}>${senderTitle(letter.sender)}</b><span>${TO} ${letter.to}</span>
        ${letter.project && html`<span>${letter.project}</span>`}<span>${ago(letter.at, time)}</span>
      </div>
      <p>${letter.body}</p>
    </div>
  </article>`;
}

/** The mail panel holding `mail`, newest first as the floor sends it. */
export function Mail({ mail }) {
  const time = now.value;
  return html`<section class="notes open" id=${PANEL.mail} aria-label=${TITLE} onClick=${(event) => event.stopPropagation()}>
    <h3>${TITLE} <small>${SUBTITLE}</small></h3>
    ${mail.length
      ? mail.map((letter) => html`<${Letter} key=${letter.id} letter=${letter} time=${time} />`)
      : html`<p class="none">${NO_MAIL}</p>`}
  </section>`;
}
