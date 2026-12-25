import { expect, test } from "@playwright/test";
import { answered, startEinzel, step } from "./demo";

test.beforeEach(({ page }) => page.addInitScript(() => localStorage.setItem("simrep.tour", "seen")));

test("a result older than the settings says so until they match again", async ({ page }) => {
  const job = await startEinzel(page);
  while ((await step(page, job)) !== null);
  await answered(page, "fly", 1);
  const badge = page.getByTestId("results-outdated");
  await expect(badge).toHaveCount(0);
  await page.getByRole("switch", { name: "Re-fly on change" }).click();
  const energy = page.getByRole("textbox", { name: "Energy", exact: true });
  await energy.fill("77");
  await energy.press("Enter");
  await expect(badge).toBeVisible();
  await expect(badge).toHaveText("Older settings");
  await page.keyboard.press("Control+z");
  await expect(badge).toHaveCount(0);
});
