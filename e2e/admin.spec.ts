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
  await timeout.fill("1234");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status")).toContainText("Saved");

  expect(await display.next("settings-changed")).toMatchObject({
    blank_timeout_seconds: 1234,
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

  await page.getByLabel("Title").fill("E2E page");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const card = page.locator("section.page", {
    has: page.getByRole("heading", { name: "E2E page" }),
  });
  await card.getByRole("link", { name: "Add a pane" }).click();

  await page.getByLabel("Type").selectOption({ label: "Demo (HTTP)" });
  await page.getByLabel("URL").fill("http://127.0.0.1:9/data.json");
  await page.getByLabel("Access token").fill(secret);
  await page.getByRole("button", { name: "Save" }).click();

  await expect(card.getByRole("link", { name: "Demo (HTTP)" })).toBeVisible();
  await display.next("layout-changed", (data) =>
    JSON.stringify(data).includes("E2E page"),
  );

  await card.getByRole("link", { name: "Demo (HTTP)" }).click();
  const token = page.getByLabel("Access token");
  await expect(token).toHaveValue("");
  await expect(token).toHaveAttribute("placeholder", "(set, hidden)");

  for (const body of await Promise.all(bodies)) {
    expect(body).not.toContain(secret);
  }
  for (const event of display.events) {
    expect(event.data).not.toContain(secret);
  }
});
