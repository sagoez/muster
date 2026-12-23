// The mail, as the reader shows it: what agents told each other, on every
// floor, a broadcast as the one message it was.
import { ago, counted } from "./format.js";
import { AuthorMark, HUMAN_AUTHOR, Icon, authorTitle, html, line } from "./marks.js";

/** What the reader says when no message is kept. */
export const NO_MAIL = "No messages between agents yet.";
/** Between a message's sender and its recipient. */
const TO = "to";
/** A broadcast's tag, what it is called, and its line icon. */
const BROADCAST_TAG = "broadcast";
const BROADCAST = "Broadcast";
const BROADCAST_ICON = line("megaphone");
/** What a broadcast's recipients are counted as. */
const AGENT = { one: "agent", many: "agents" };
/** Credits a message sent through the CLI, as agents read it: anyone on the machine may have run it. */
const VIA_CLI = "muster CLI";

/** Who sent a message of the kind `sender`: the CLI by name, an agent by its kind. */
function senderTitle(sender) {
  return sender === HUMAN_AUTHOR ? VIA_CLI : authorTitle(sender);
}

/** Who `letter` is for: the agent by name, or how many a broadcast reached. */
function recipients(letter) {
  return letter.broadcast ? counted(letter.to.length, AGENT) : letter.to.join(", ");
}

/** One message, whole: who sent it to whom, from where, when, and its body as text. */
function Letter({ letter, time }) {
  return html`<article class="page letter">
    <div class="meta">
      <span class="who"><${AuthorMark} author=${letter.sender} /></span>
      <b title=${letter.label}>${senderTitle(letter.sender)}</b><span>${TO} ${recipients(letter)}</span>
      ${letter.broadcast && html`<span class="tag" data-tag=${BROADCAST_TAG}><${Icon} name=${BROADCAST_ICON} />${BROADCAST}</span>`}
      <span>${ago(letter.at, time)}</span>
    </div>
    ${letter.project && html`<div class="from">${letter.project}</div>`}
    <p class="said">${letter.body}</p>
    ${letter.broadcast &&
    html`<ul class="recipients" aria-label="Sent to">
      ${letter.to.map((agent) => html`<li key=${agent}>${agent}</li>`)}
    </ul>`}
  </article>`;
}

/** The reader's entries for `mail`, newest first as the floor sends it. */
export function mailEntries(mail) {
  return mail.map((letter) => ({
    id: letter.id,
    author: letter.sender,
    title: `${senderTitle(letter.sender)} ${TO} ${recipients(letter)}`,
    line: letter.body,
    at: letter.at,
    tag: letter.broadcast ? { id: BROADCAST_TAG, word: BROADCAST } : null,
    words: `${letter.label} ${letter.to.join(" ")} ${letter.project ?? ""} ${letter.body}`,
    page: (time) => html`<${Letter} letter=${letter} time=${time} />`,
  }));
}
