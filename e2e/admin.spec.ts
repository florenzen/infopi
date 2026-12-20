// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

import { expect, test, type Page } from "@playwright/test";
import { DisplayEvents } from "./display.ts";
import { PASSWORD, USER } from "./env.ts";

let display: DisplayEvents;

test.beforeEach(async ({ page }) => {
  display = await DisplayEvents.connect();
  await login(page);
});

test.afterEach(() => {
  display.close();
});

// all browsers share one server, so each picks its own names and values
function project(): string {
  return test.info().project.name;
}

function projectIndex(): number {
  return test.info().config.projects.findIndex((p) => p.name === project());
}

async function login(page: Page): Promise<void> {
  await page.goto("/login");
  await page.getByLabel("User name").fill(USER);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Log in" }).click();
  await expect(
    page.getByRole("heading", { name: "Pages", level: 1 }),
  ).toBeVisible();
}

test("a changed setting reaches the display right away", async ({ page }) => {
  await page.getByRole("link", { name: "Settings" }).click();
  const timeout = page.getByLabel("Blank the screen after");
  await expect(timeout).not.toHaveValue("");
  const seconds = 1234 + projectIndex();
  await timeout.fill(String(seconds));
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status")).toContainText("Saved");

  expect(await display.next("settings-changed")).toMatchObject({
    blank_timeout_seconds: seconds,
  });
});

test("invalid values are explained next to the field", async ({ page }) => {
  await page.getByRole("link", { name: "Settings" }).click();
  const zone = page.getByLabel("Time zone");
  await zone.fill("Europe/Atlantis");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("alert")).toContainText(
    "check the marked fields",
  );
  await expect(zone.locator("xpath=..").locator(".field-error")).toBeVisible();
});

test("panes come from a generated form, their secrets stay on the server", async ({
  page,
}) => {
  const secret = `secret-${String(Date.now())}`;
  const bodies: Promise<string>[] = [];
  page.on("response", (response) => {
    if (new URL(response.url()).pathname.startsWith("/api/")) {
      bodies.push(response.text().catch(() => ""));
    }
  });

  await page.getByLabel("Title").fill(`E2E page ${project()}`);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const card = page.locator("section.page", {
    has: page.getByRole("heading", { name: `E2E page ${project()}` }),
  });
  await card.getByRole("link", { name: "Add a pane" }).click();

  await page.getByLabel("Type").selectOption({ label: "Timetable (WebUntis)" });
  await page.getByLabel("Server").fill("http://127.0.0.1:9");
  await page.getByLabel("School name").fill("test-school");
  await page.getByLabel("User name").fill("8m3");
  await page.getByLabel("Password").fill(secret);
  await page.getByRole("button", { name: "Save" }).click();

  await expect(
    card.getByRole("link", { name: "Timetable (WebUntis)" }),
  ).toBeVisible();
  await display.next("layout-changed", (data) =>
    JSON.stringify(data).includes(`E2E page ${project()}`),
  );

  await card.getByRole("link", { name: "Timetable (WebUntis)" }).click();
  const password = page.getByLabel("Password");
  await expect(password).toHaveValue("");
  await expect(password).toHaveAttribute("placeholder", "(set, hidden)");

  for (const body of await Promise.all(bodies)) {
    expect(body).not.toContain(secret);
  }
  for (const event of display.events) {
    expect(event.data).not.toContain(secret);
  }
});

test("a calendar pane holds a list of calendars", async ({ page }) => {
  await page.getByLabel("Title").fill(`E2E calendars ${project()}`);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const card = page.locator("section.page", {
    has: page.getByRole("heading", { name: `E2E calendars ${project()}` }),
  });
  await card.getByRole("link", { name: "Add a pane" }).click();
  await page.getByLabel("Type").selectOption({ label: "Calendar" });

  // a required list starts with one entry
  const entries = page.locator("fieldset.record");
  await expect(entries).toHaveCount(1);
  await entries.nth(0).getByLabel("Name").fill("Family");
  await entries
    .nth(0)
    .getByLabel("Calendar address")
    .fill("http://127.0.0.1:9/a.ics");
  await entries.nth(0).getByLabel("Hide events").fill("private\ninternal");
  await page.getByRole("button", { name: "Add entry" }).click();
  await entries.nth(1).getByLabel("Name").fill("School");
  await entries
    .nth(1)
    .getByLabel("Calendar address")
    .fill("webcal://127.0.0.1:9/b.ics");
  await entries.nth(1).getByLabel("Colour").selectOption("orange");
  await page.getByRole("button", { name: "Save" }).click();

  // the server names the entry and field
  await expect(entries.nth(1).locator(".field-error")).toBeVisible();
  await expect(entries.nth(0).locator(".field-error")).toHaveCount(0);
  await entries
    .nth(1)
    .getByLabel("Calendar address")
    .fill("http://127.0.0.1:9/b.ics");
  await entries.nth(1).getByRole("button", { name: "Move up" }).click();
  await expect(entries.nth(0).getByLabel("Name")).toHaveValue("School");
  await page.getByRole("button", { name: "Save" }).click();

  await expect(card.getByRole("link", { name: "Calendar" })).toBeVisible();
  const event = await display.next("layout-changed", (data) =>
    JSON.stringify(data).includes(`E2E calendars ${project()}`),
  );
  expect(JSON.stringify(event)).not.toContain("127.0.0.1:9");

  await card.getByRole("link", { name: "Calendar" }).click();
  await expect(entries).toHaveCount(2);
  await expect(entries.nth(0).getByLabel("Name")).toHaveValue("School");
  await expect(entries.nth(0).getByLabel("Colour")).toHaveValue("orange");
  await expect(entries.nth(1).getByLabel("Hide events")).toHaveValue(
    "private\ninternal",
  );

  await entries.nth(0).getByRole("button", { name: "Remove entry" }).click();
  await expect(entries).toHaveCount(1);
  await expect(entries.nth(0).getByLabel("Name")).toHaveValue("Family");
});

test("a departures pane picks its stop from a search", async ({ page }) => {
  await page.getByLabel("Title").fill(`E2E departures ${project()}`);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const card = page.locator("section.page", {
    has: page.getByRole("heading", { name: `E2E departures ${project()}` }),
  });
  await card.getByRole("link", { name: "Add a pane" }).click();
  await page.getByLabel("Type").selectOption({ label: "Departures" });

  const stop = page.locator(".search-field");
  await expect(stop.locator(".picked")).toHaveText("Nothing picked yet");
  await stop.getByRole("searchbox", { name: "Stop" }).fill("Muster");
  // Enter searches instead of saving the form
  await stop.getByRole("searchbox", { name: "Stop" }).press("Enter");
  await stop.getByRole("button", { name: "S+U Musterplatz (Berlin)" }).click();
  await expect(stop.locator(".picked")).toHaveText("S+U Musterplatz (Berlin)");
  await expect(stop.getByRole("listitem")).toHaveCount(0);
  await page.getByLabel("Only these lines").fill("U2");
  await page.getByRole("button", { name: "Save" }).click();

  await expect(card.getByRole("link", { name: "Departures" })).toBeVisible();
  const pane = await display.pane(
    `E2E departures ${project()}`,
    (pane) => pane.layout.kind === "departures",
  );
  expect(pane.layout.stop).toBe("S+U Musterplatz");

  await card.getByRole("link", { name: "Departures" }).click();
  await expect(stop.locator(".picked")).toHaveText("S+U Musterplatz (Berlin)");
  await expect(page.getByLabel("Only these lines")).toHaveValue("U2");
});
