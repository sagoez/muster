import { expect, test } from "@playwright/test";

import { face, floor, letter, recorded, snapshot, startFake } from "./fake.mjs";

const MARKUP_LINE = "<img src=x onerror=window.__pwned=1>";
const SIZES = [
  { width: 1280, height: 800 },
  { width: 1024, height: 640 },
  { width: 820, height: 1100 },
  { width: 390, height: 844 },
];
/** A phone's screen. */
const PHONE = { width: 390, height: 844 };
const BANNERS = {
  loading: "Reading muster's state",
  absent: "The muster service is not running",
  starting: "The muster service is starting",
  "other-version": "Another version of muster's service is running",
  unresponsive: "The muster service is not answering",
  "no-state": "muster has no state yet",
  "older-schema": "An older muster wrote this database",
  "newer-schema": "A newer muster wrote this database",
  unreadable: "muster's database could not be read",
};
/** Each way a card can lead into its command, with a process that earns it. */
const NEXT_STEPS = [
  {
    case: "paused",
    fields: { room: "off", mark: "paused", state: "paused" },
    next: { verb: "resume", command: "muster -p demo resume web" },
    lead: "Resume it with",
  },
  {
    case: "unsupervised",
    fields: { room: "running", mark: "muted", state: "unsupervised" },
    next: { verb: "stop", command: "muster -p demo stop web" },
    lead: "Stop it with",
  },
  {
    case: "blocked",
    fields: { room: "failed", state: "blocked" },
    next: { verb: "notices", command: "muster -p demo notices" },
    lead: "See why with",
  },
  {
    case: "crashed",
    fields: { room: "failed", state: "crashed" },
    next: { verb: "logs", command: "muster -p demo logs web" },
    lead: "See why with",
  },
  {
    case: "exited",
    fields: { room: "off", state: "exited" },
    next: { verb: "start", command: "muster -p demo start web" },
    lead: "Start it with",
  },
];

let fake;
test.beforeEach(async () => {
  fake = await startFake();
});
test.afterEach(async () => {
  await fake.close();
});

/** The face of `name` in room `room`. */
const faceIn = (page, room, name) =>
  page.locator(`section.room[data-room="${room}"] button.person[data-name="${name}"]`);

test("a state message moves the face to the right room", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web"), face("api")])])];
  await page.goto(fake.url);
  await expect(faceIn(page, "running", "web")).toBeVisible();

  fake.send({
    kind: "process",
    seq: 2,
    project: "demo",
    process: face("web", { room: "failed", state: "crashed", ended: { text: "exit 1", at: null } }),
  });

  await expect(faceIn(page, "failed", "web")).toBeVisible();
  await expect(faceIn(page, "running", "web")).toHaveCount(0);
  await expect(faceIn(page, "running", "api")).toBeVisible();
});

test("a stale message is ignored", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web"), face("api")])])];
  await page.goto(fake.url);
  await expect(faceIn(page, "running", "web")).toBeVisible();

  const moved = (name, room, seq) => ({
    kind: "process",
    seq,
    project: "demo",
    process: face(name, { room, state: room === "off" ? "stopped" : "crashed" }),
  });
  fake.send(moved("web", "failed", 5));
  fake.send(moved("web", "off", 4));
  fake.send(moved("api", "failed", 6));

  await expect(faceIn(page, "failed", "api")).toBeVisible();
  await expect(faceIn(page, "failed", "web")).toBeVisible();
  await expect(faceIn(page, "off", "web")).toHaveCount(0);
});

test("a log line with markup renders as text", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web")])])];
  fake.lines = [MARKUP_LINE];
  await page.goto(fake.url);

  await page.locator('button.person[data-name="web"]').click();

  await expect(page.locator("aside.desk pre.log")).toContainText(MARKUP_LINE);
  expect(await page.evaluate(() => window.__pwned)).toBeUndefined();
  await expect(page.locator("aside.desk img")).toHaveCount(0);
});

test("the page reconnects after the stream drops and shows the new snapshot", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web")])])];
  await page.goto(fake.url);
  await expect(faceIn(page, "running", "web")).toBeVisible();
  expect(fake.streams).toBe(1);

  fake.script = [snapshot(2, [floor("demo", [face("worker", { room: "failed", state: "crashed" })])])];
  fake.drop();

  await expect(faceIn(page, "failed", "worker")).toBeVisible({ timeout: 15_000 });
  await expect(page.locator('button.person[data-name="web"]')).toHaveCount(0);
  expect(fake.streams).toBe(2);
});

for (const size of SIZES) {
  test(`the document never scrolls on a crowded floor at ${size.width}x${size.height}`, async ({
    page,
  }) => {
    const rooms = ["running", "failed", "starting", "restarting", "off"];
    const projects = Array.from({ length: 12 }, (_, p) =>
      floor(
        `project-${p}`,
        Array.from({ length: 5 }, (_, i) => {
          const room = rooms[(p + i) % rooms.length];
          return face(`proc-${p}-${i}`, { room, state: room === "off" ? "stopped" : room });
        }),
      ),
    );
    const notes = {
      "project-0": Array.from({ length: 40 }, (_, n) => ({
        key: `note-${n}`,
        body: `A note body number ${n} with enough words to wrap across a line or two of the panel.`,
        author: "claude",
        label: "claude",
        at: Math.floor(Date.now() / 1000) - n * 60,
      })),
    };
    fake.script = [snapshot(1, projects, { here: "project-0", notes })];
    await page.setViewportSize(size);
    await page.goto(fake.url);
    await expect(page.locator("button.person").first()).toBeVisible();

    await page.locator("button#notes-chip").click();
    await expect(page.locator("section#notes .row").first()).toBeVisible();

    const overflow = await page.evaluate(() => {
      const root = document.scrollingElement;
      return {
        vertical: root.scrollHeight - root.clientHeight,
        horizontal: root.scrollWidth - root.clientWidth,
      };
    });
    expect(overflow).toEqual({ vertical: 0, horizontal: 0 });
  });
}

test("the page fetches nothing it does not serve", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web")])])];
  fake.lines = ["hello"];
  const failed = [];
  const refused = [];
  const foreign = [];
  page.on("requestfailed", (request) => failed.push(request.url()));
  page.on("request", (request) => {
    if (!request.url().startsWith(fake.origin) && !request.url().startsWith("data:")) {
      foreign.push(request.url());
    }
  });
  page.on("response", (response) => {
    if (response.status() >= 400) refused.push(response.url());
  });

  await page.goto(fake.url);
  await page.locator('button.person[data-name="web"]').click();
  await expect(page.locator("aside.desk pre.log")).toContainText("hello");
  await page.waitForLoadState("networkidle").catch(() => {});

  expect(failed).toEqual([]);
  expect(refused).toEqual([]);
  expect(foreign).toEqual([]);
  expect(fake.unserved).toEqual([]);
});

for (const [health, title] of Object.entries(BANNERS)) {
  test(`the ${health} health shows its banner`, async ({ page }) => {
    fake.script = [snapshot(1, [], { health, here: null })];
    await page.goto(fake.url);

    await expect(page.locator(`div.banner[data-health="${health}"]`)).toContainText(title);
  });
}

for (const step of NEXT_STEPS) {
  test(`a ${step.case} process's card suggests ${step.next.verb}`, async ({ page }) => {
    fake.script = [snapshot(1, [floor("demo", [face("web", { ...step.fields, next: step.next })])])];
    await page.goto(fake.url);

    await page.locator('button.person[data-name="web"]').click();

    const next = page.locator("aside.desk p.next");
    await expect(next).toHaveAttribute("data-verb", step.next.verb);
    await expect(next).toHaveText(`${step.lead} ${step.next.command}`);
  });
}

test("a project whose stack did not read says so, and the other floors still show", async ({ page }) => {
  fake.script = [
    snapshot(1, [floor("demo", [face("web")]), floor("broken", [], { unreadable: true })]),
  ];
  await page.goto(fake.url);
  await expect(faceIn(page, "running", "web")).toBeVisible();
  await expect(page.locator('nav.side button[data-project="broken"]')).toContainText("Unreadable");

  await page.locator('nav.side button[data-project="broken"]').click();

  await expect(page.locator(".floor > .empty[data-unreadable]")).toContainText("could not be read");
  await expect(page.locator("div.banner")).toHaveCount(0);
});

test("a project named after an Object key, added after the snapshot, shows its floor", async ({ page }) => {
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  fake.script = [snapshot(1, [floor("demo", [face("web")])])];
  await page.goto(fake.url);
  await expect(page.locator('button.person[data-name="web"]')).toBeVisible();

  fake.send({
    kind: "projects",
    seq: 2,
    here: "demo",
    projects: [floor("demo", [face("web")]), floor("constructor", [face("api")])],
  });
  await page.locator('nav.side button[data-project="constructor"]').click();

  await expect(page.locator('button.person[data-name="api"]')).toBeVisible();
  await expect(page.locator("button#notes-chip")).toContainText("Nothing left yet");
  expect(errors).toEqual([]);
});

test("the mail panel shows what agents told each other, as text, and follows new mail", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { mail: [letter(1, "bob", MARKUP_LINE)] })];
  await page.goto(fake.url);
  await expect(page.locator("button#mail-chip")).toContainText(MARKUP_LINE);

  await page.locator("button#mail-chip").click();
  const panel = page.locator("section#mail");
  await expect(panel).toContainText("to bob");
  await expect(panel).toContainText(MARKUP_LINE);
  await expect(panel.locator("img")).toHaveCount(0);
  expect(await page.evaluate(() => window.__pwned)).toBeUndefined();

  fake.send({
    kind: "mail",
    seq: 2,
    messages: [letter(2, "carol", "the api is up"), letter(1, "bob", MARKUP_LINE)],
    more: false,
  });
  await expect(panel.locator(".row")).toHaveCount(2);
  await expect(panel.locator(".row").first()).toContainText("the api is up");
  await expect(panel.locator("article")).toContainText("the api is up");
  await expect(page.locator("button#mail-chip")).toContainText("2 messages");

  fake.send({ kind: "mail", seq: 3, messages: [letter(3, "dave", "and tested"), letter(2, "carol", "the api is up")], more: true });
  await expect(page.locator("button#mail-chip")).toContainText("2+ messages");

  const fromCli = { ...letter(4, "erin", "from a terminal"), sender: "human", label: "human" };
  fake.send({ kind: "mail", seq: 4, messages: [fromCli], more: false });
  await expect(panel.locator("article .meta b")).toHaveText("muster CLI");

  await page.locator("button#notes-chip").click();
  await expect(panel).toHaveCount(0);
  await expect(page.locator("section#notes")).toBeVisible();
});

test("a broadcast is one message that names everyone it reached", async ({ page }) => {
  const sent = { ...letter(2, "bob", "main is broken"), to: ["bob", "carol"], broadcast: true };
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { mail: [sent, letter(1, "dave", "hello")] })];
  await page.goto(fake.url);
  await page.locator("button#mail-chip").click();
  const panel = page.locator("section#mail");

  await expect(panel.locator(".row").first()).toContainText("Claude to 2 agents");
  await expect(panel.locator(".row").first().locator(".tag")).toHaveText("Broadcast");
  await expect(panel.locator(".recipients li")).toHaveText(["bob", "carol"]);

  await panel.locator(".row").nth(1).click();
  await expect(panel.locator("article")).toContainText("to dave");
  await expect(panel.locator(".recipients")).toHaveCount(0);
});

test("the ledger reads by thread, follows new entries and filters", async ({ page }) => {
  const thread = { id: "t1", title: "Port the store", status: "in-progress" };
  const entries = [
    recorded(3, "waiting on CI"),
    recorded(2, "keep SQLite", { thread, entry: "decision" }),
    recorded(1, MARKUP_LINE, { thread, entry: "intent" }),
  ];
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { ledgers: { demo: { entries, more: false } } })];
  await page.goto(fake.url);
  await expect(page.locator("button#ledger-chip")).toContainText("3 entries");
  await page.locator("button#ledger-chip").click();
  const panel = page.locator("section#ledger");
  await expect(panel.locator(".row b")).toHaveText(["All work", "Outside any todo", "Port the store"]);
  await expect(panel.locator(".recorded")).toHaveCount(3);

  await panel.locator(".row").nth(2).click();
  await expect(panel.locator("article h3")).toHaveText("Port the store");
  await expect(panel.locator(".recorded .tag")).toHaveText(["Decision", "Intent"]);
  await expect(panel.locator(".recorded").nth(1)).toContainText(MARKUP_LINE);
  await expect(panel.locator("img")).toHaveCount(0);

  const more = [recorded(4, "ported", { thread, entry: "handover" }), ...entries];
  fake.send({ kind: "ledger", seq: 2, project: "demo", ledger: { entries: more, more: true } });
  await expect(panel.locator("article h3")).toHaveText("Port the store");
  await expect(panel.locator(".recorded .tag")).toHaveText(["Handover", "Decision", "Intent"]);
  await expect(page.locator("button#ledger-chip")).toContainText("4+ entries");

  await panel.locator("input").fill("waiting");
  await expect(panel.locator(".row b")).toHaveText(["All work", "Outside any todo"]);
  await panel.locator("input").fill("no such words");
  await expect(panel.locator(".list")).toContainText("Nothing matches.");
});

test("the ledger shows the tracker it is sent to and each linked issue", async ({ page }) => {
  const thread = { id: "t1", title: "Port the store", status: "in-progress" };
  const quiet = { id: "t2", title: "Write the docs", status: "pending" };
  const entries = [recorded(1, "keep SQLite", { thread, entry: "decision" })];
  const tracker = { kind: "linear", team: "ENG" };
  const sent = { todo: "t1", thread, issue: "ENG-1", url: "https://linear.app/x/issue/ENG-1", sent: 1, waiting: 2, refused: 1, failure: MARKUP_LINE };
  const odd = { todo: "t2", thread: quiet, issue: "ENG-2", url: "javascript:alert(1)", sent: 0, waiting: 0, refused: 0 };
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { ledgers: { demo: { entries, more: false, tracker, links: [sent, odd] } } })];
  await page.goto(fake.url);
  await page.locator("button#ledger-chip").click();
  const panel = page.locator("section#ledger");
  await expect(panel.locator(".row b")).toHaveText(["All work", "Linear ENG", "Port the store"]);

  await panel.locator(".row").nth(1).click();
  await expect(panel.locator(".links > li > b")).toHaveText(["Port the store", "Write the docs"]);
  await expect(panel.locator("a.issue")).toHaveCount(1);
  await expect(panel.locator(".failure")).toHaveText(MARKUP_LINE);
  await expect(panel.locator("img")).toHaveCount(0);

  await panel.locator(".row").nth(2).click();
  await expect(panel.locator("a.issue")).toHaveAttribute("href", sent.url);
  await expect(panel.locator("a.issue")).toHaveAttribute("rel", "noopener noreferrer");
  await expect(panel.locator(".delivery")).toContainText("1 sent, 2 waiting, 1 refused");

  const paused = { ...tracker, paused: "the tracker rejected the token" };
  fake.send({ kind: "ledger", seq: 2, project: "demo", ledger: { entries, more: false, tracker: paused, links: [sent] } });
  await expect(panel.locator(".delivery .tag")).toHaveText("Paused");
  await panel.locator(".row").nth(1).click();
  await expect(panel.locator("article")).toContainText("muster tracker resume");
});

test("a connected floor shows its tracker before anything is recorded", async ({ page }) => {
  const tracker = { kind: "linear", team: "ENG" };
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { ledgers: { demo: { entries: [], more: false, tracker, links: [] } } })];
  await page.goto(fake.url);
  await page.locator("button#ledger-chip").click();
  await expect(page.locator("section#ledger .row b")).toHaveText(["Linear ENG"]);
  await expect(page.locator("section#ledger article")).toContainText("No todo is linked");
});

test("a Jira connection shows its site", async ({ page }) => {
  const tracker = { kind: "jira", site: "acme.atlassian.net", team: "SHOP" };
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { ledgers: { demo: { entries: [], more: false, tracker, links: [] } } })];
  await page.goto(fake.url);
  await page.locator("button#ledger-chip").click();
  await expect(page.locator("section#ledger .row b")).toHaveText(["Jira SHOP"]);
  await expect(page.locator("section#ledger article")).toContainText("acme.atlassian.net");
});

test("a note is drawn from its Markdown and never as markup", async ({ page }) => {
  const body = ["# Plan", "Do **this** with `just ci`:", "", "- one", "  - deeper", "", "```", "# kept", "```", "", MARKUP_LINE].join("\n");
  const note = { key: "plan", body, author: "claude", label: "claude", at: 1 };
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { notes: { demo: [note] } })];
  await page.goto(fake.url);
  await page.locator("button#notes-chip").click();
  const prose = page.locator("section#notes .prose");

  await expect(prose.locator("h4")).toHaveText("Plan");
  await expect(prose.locator("strong")).toHaveText("this");
  await expect(prose.locator("p code")).toHaveText("just ci");
  await expect(prose.locator("li")).toHaveText(["one", "deeper"]);
  await expect(prose.locator("pre")).toHaveText("# kept");
  await expect(prose).toContainText(MARKUP_LINE);
  await expect(prose.locator("img")).toHaveCount(0);
  expect(await page.evaluate(() => window.__pwned)).toBeUndefined();
});

test("a phone shows the list, then the entry picked, and back", async ({ page }) => {
  const left = (key) => ({ key, body: `body of ${key}`, author: "claude", label: "claude", at: 1 });
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { notes: { demo: [left("plan"), left("trap")] } })];
  await page.setViewportSize(PHONE);
  await page.goto(fake.url);
  await page.locator("button#notes-chip").click();
  const panel = page.locator("section#notes");
  await expect(panel.locator(".list")).toBeVisible();
  await expect(panel.locator(".reading")).toBeHidden();

  await panel.locator(".row", { hasText: "trap" }).first().click();
  await expect(panel.locator(".list")).toBeHidden();
  await expect(panel.locator("article h3")).toHaveText("trap");
  await expect(panel.locator(".reading")).toBeFocused();

  await panel.locator("button.back").click();
  await expect(panel.locator(".list")).toBeVisible();
  await expect(panel.locator(".row", { hasText: "trap" }).first()).toBeFocused();
  await panel.locator("button.close").click();
  await expect(panel).toHaveCount(0);
  await expect(page.locator("button#notes-chip")).toBeFocused();
});

test("a note with stray line ends neither breaks the reader nor holds it up", async ({ page }) => {
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const note = (key, body, at) => ({ key, body, author: "claude", label: "claude", at });
  const padded = " ".repeat(65_000);
  const notes = [
    note("stray", "- item\nfoo\rbar\u2028baz", 3),
    note("windows", "# Plan\r\n- one\r\n- two", 2),
    note("padded", `#${padded}x\ry\n-${padded}x\u2028y`, 1),
  ];
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { notes: { demo: notes } })];
  await page.goto(fake.url);
  await page.locator("button#notes-chip").click();
  const panel = page.locator("section#notes");
  await expect(panel.locator(".prose")).toContainText("item foo bar baz");

  await panel.locator(".row", { hasText: "windows" }).click();
  await expect(panel.locator(".prose h4")).toHaveText("Plan");
  await expect(panel.locator(".prose li")).toHaveText(["one", "two"]);

  const started = Date.now();
  await panel.locator(".row", { hasText: "padded" }).click();
  await expect(panel.locator("article h3")).toHaveText("padded");
  expect(Date.now() - started).toBeLessThan(1000);

  await page.locator('section#notes button[data-tab="mail"]').click();
  await expect(page.locator("section#mail")).toBeVisible();
  expect(errors).toEqual([]);
});

test("a block of code ends only at its own fence", async ({ page }) => {
  const body = ["````", "```", "inner", "```", "````", "after **`just ci`**"].join("\n");
  const note = { key: "plan", body, author: "claude", label: "claude", at: 1 };
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { notes: { demo: [note] } })];
  await page.goto(fake.url);
  await page.locator("button#notes-chip").click();
  const prose = page.locator("section#notes .prose");

  await expect(prose.locator("pre")).toHaveText("```\ninner\n```");
  await expect(prose.locator("p strong code")).toHaveText("just ci");
});

test("typing in the filter on a phone brings the list back and keeps focus", async ({ page }) => {
  const note = (key, at) => ({ key, body: "later", author: "claude", label: "claude", at });
  fake.script = [snapshot(1, [floor("demo", [face("web")])], { notes: { demo: [note("trap", 2), note("plan", 1)] } })];
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(fake.url);
  await page.locator("button#notes-chip").click();
  const panel = page.locator("section#notes");
  await panel.locator(".row", { hasText: "trap" }).click();
  await expect(panel.locator(".list")).toBeHidden();

  await panel.locator("input").fill("plan");
  await expect(panel.locator(".row")).toHaveCount(1);
  await expect(panel.locator(".row")).toBeVisible();
  await panel.locator("input").fill("");

  await expect(panel.locator(".row")).toHaveCount(2);
  await expect(panel.locator(".list")).toBeVisible();
  await expect(panel.locator("input")).toBeFocused();
});

test("a filter goes with its tab, however the tab is changed", async ({ page }) => {
  const note = { key: "plan", body: "later", author: "claude", label: "claude", at: 1 };
  fake.script = [
    snapshot(1, [floor("demo", [face("web")])], { notes: { demo: [note] }, mail: [letter(1, "dave", "hello")] }),
  ];
  await page.goto(fake.url);
  await page.locator("button#notes-chip").click();
  await page.locator("section#notes input").fill("plan");
  await page.locator("button#mail-chip").click();

  await expect(page.locator("section#mail .row")).toHaveCount(1);
  await expect(page.locator("section#mail input")).toHaveValue("");
});

for (const [attached, words] of [
  [1, "1 client"],
  [2, "2 clients"],
]) {
  test(`a card counts ${words} attached`, async ({ page }) => {
    fake.script = [snapshot(1, [floor("demo", [face("web", { attached })])])];
    await page.goto(fake.url);
    await faceIn(page, "running", "web").click();
    await expect(page.locator("aside.desk dl")).toContainText(words);
  });
}

test("a removed project's notes do not show on a new project of that name", async ({ page }) => {
  const old = { key: "plan", body: "left by the old project", author: "claude", label: "claude", at: 1 };
  fake.script = [snapshot(1, [floor("demo", [face("web")]), floor("shop", [face("api")])], { notes: { shop: [old] } })];
  await page.goto(`${fake.url}#/shop`);
  await expect(page.locator("button#notes-chip")).toContainText(old.body);

  fake.send({ kind: "projects", seq: 2, here: "demo", projects: [floor("demo", [face("web")])] });
  fake.send({
    kind: "projects",
    seq: 3,
    here: "demo",
    projects: [floor("demo", [face("web")]), floor("shop", [face("worker")])],
  });

  await expect(page.locator('button.person[data-name="worker"]')).toBeVisible();
  await expect(page.locator("button#notes-chip")).toContainText("Nothing left yet");
});

test("the floor shown by default stays put as its processes change", async ({ page }) => {
  fake.script = [
    snapshot(1, [floor("quiet", [face("db", { room: "off", state: "exited" })]), floor("busy", [face("web")])], {
      here: null,
    }),
  ];
  await page.goto(fake.url);
  await expect(page.locator('button.person[data-name="web"]')).toBeVisible();

  fake.send({ kind: "process", seq: 2, project: "busy", process: face("web", { room: "off", state: "exited" }) });
  fake.send({ kind: "process", seq: 3, project: "quiet", process: face("db") });

  await expect(page.locator('section.room[data-room="off"] button.person[data-name="web"]')).toBeVisible();
  await expect(page.locator('button.person[data-name="db"]')).toHaveCount(0);
});

test("the default floor is not chosen while the statuses load", async ({ page }) => {
  fake.script = [snapshot(1, [floor("quiet", []), floor("busy", [])], { here: null, health: "loading" })];
  await page.goto(fake.url);
  await expect(page.locator("div.banner")).toContainText(BANNERS.loading);

  fake.send(
    snapshot(2, [floor("quiet", [face("db", { room: "off", state: "exited" })]), floor("busy", [face("web")])], {
      here: null,
    }),
  );

  await expect(page.locator('section.room[data-room="running"] button.person[data-name="web"]')).toBeVisible();
  await expect(page.locator('button.person[data-name="db"]')).toHaveCount(0);
});

test("the default floor chosen once a status was confirmed stays put while the service is down", async ({
  page,
}) => {
  const db = (fields = {}) => face("db", { room: "off", state: "exited", ...fields });
  const down = { unconfirmed: "service-down" };
  fake.script = [snapshot(1, [floor("quiet", [db()]), floor("busy", [face("web")])], { here: null })];
  await page.goto(fake.url);
  await expect(page.locator('button.person[data-name="web"]')).toBeVisible();

  fake.send(snapshot(2, [floor("quiet", [db(down)])], { here: null, health: "absent" }));
  await expect(page.locator('button.person[data-name="db"]')).toBeVisible();
  fake.send(
    snapshot(3, [floor("quiet", [db(down)]), floor("busy", [face("web", down)])], { here: null, health: "absent" }),
  );

  await expect(page.locator("div.banner")).toContainText(BANNERS.absent);
  await expect(page.locator('nav.side button[data-project="busy"]')).toBeVisible();
  await expect(page.locator('button.person[data-name="db"]')).toBeVisible();
  await expect(page.locator('button.person[data-name="web"]')).toHaveCount(0);
});

test("a service that is down keeps each process's own word and mark, unconfirmed", async ({ page }) => {
  const unconfirmed = (name, fields) => face(name, { ...fields, unconfirmed: "service-down" });
  fake.script = [
    snapshot(
      1,
      [
        floor("demo", [
          unconfirmed("web", {}),
          unconfirmed("worker", { room: "failed", state: "crashed" }),
          unconfirmed("cron", { room: "off", mark: "paused", state: "paused" }),
        ]),
      ],
      { health: "absent" },
    ),
  ];
  await page.goto(fake.url);
  await expect(page.locator("div.banner")).toContainText(BANNERS.absent);

  for (const [room, name, word, mark] of [
    ["running", "web", "Running", null],
    ["failed", "worker", "Failed", null],
    ["off", "cron", "Paused", "paused"],
  ]) {
    const person = faceIn(page, room, name);
    await expect(person.locator(".face")).toHaveAttribute("data-unconfirmed", "");
    if (mark) await expect(person.locator(".face")).toHaveAttribute("data-mark", mark);
    else await expect(person.locator(".face")).not.toHaveAttribute("data-mark", /.*/);
    await person.click();
    await expect(page.locator("aside.desk p.now")).toHaveText(word);
    await expect(page.locator("aside.desk p.unconfirmed")).toContainText("Not confirmed");
    await page.keyboard.press("Escape");
  }
});

test("a project whose stack stops reading keeps its processes under the note", async ({ page }) => {
  fake.script = [snapshot(1, [floor("demo", [face("web", { unconfirmed: "unreadable-stack" })], { unreadable: true })])];
  await page.goto(fake.url);

  await expect(page.locator(".floor > .empty[data-unreadable]")).toContainText("could not be read");
  await expect(faceIn(page, "running", "web").locator(".face")).toHaveAttribute("data-unconfirmed", "");
});

for (const { reason, health, unreadable, hint, wrong } of [
  {
    reason: "service-down",
    health: "unresponsive",
    unreadable: false,
    hint: "The service is not reporting",
    wrong: "stack does not read",
  },
  { reason: "resting", health: "loading", unreadable: false, hint: "Waiting for a fresh status", wrong: "service" },
  {
    reason: "unreadable-stack",
    health: "running",
    unreadable: true,
    hint: "Its project's stack does not read",
    wrong: "service",
  },
]) {
  test(`an unconfirmed card says why: ${reason}`, async ({ page }) => {
    fake.script = [snapshot(1, [floor("demo", [face("web", { unconfirmed: reason })], { unreadable })], { health })];
    await page.goto(fake.url);

    await faceIn(page, "running", "web").click();
    const note = page.locator("aside.desk p.unconfirmed");
    await expect(note).toHaveAttribute("data-reason", reason);
    await expect(note).toContainText(`Not confirmed: ${hint}`);
    await expect(note).not.toContainText(wrong);
  });
}
