// Where the keyboard's focus is left as something the page opened goes away.

/** Whether focus has nowhere to be: on the page itself, or inside `leaving` as it goes. */
export function focusLost(leaving) {
  const active = document.activeElement;
  return !active || active === document.body || Boolean(leaving?.contains(active));
}
