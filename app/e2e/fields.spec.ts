import { expect, test, type Page } from "@playwright/test";
import type { DemoLog } from "../src/demo/ipc";
import { answered, startEinzel, step } from "./demo";

const PROJECT = "C:\\Users\\demo\\Documents\\SimRep\\einzel\\Einzel lens.simrep";

// Numeric fields show a rounded value: what they commit must be what was typed, never the rounding.

test.beforeEach(({ page }) => page.addInitScript(() => localStorage.setItem("simrep.tour", "seen")));

async function flown(page: Page) {
  const job = await startEinzel(page);
  while ((await step(page, job)) !== null);
  await answered(page, "fly", 1);
}

interface Source { massAmu: number; energyEv: number; position: number[] }
/** The ion source as Save writes it. */
async function source(page: Page): Promise<Source> {
  await page.getByRole("button", { name: "Save", exact: true }).click();
  const text = () => page.evaluate((p) => (window as unknown as { __simrepDemo: DemoLog }).__simrepDemo.text(p), PROJECT);
  await expect.poll(text).toBeTruthy();
  return (JSON.parse((await text())!) as { arrays: { source: Source }[] }).arrays[0]!.source;
}

test("passing through a field keeps the digits it does not show", async ({ page }) => {
  await flown(page);
  const mass = page.getByRole("textbox", { name: "Mass", exact: true });
  await mass.fill("0.00054858");
  await mass.press("Enter");
  await mass.focus();
  await mass.press("Tab");
  const energy = page.getByRole("textbox", { name: "Energy", exact: true });
  await energy.fill("77");
  await energy.press("Enter");
  expect(await source(page)).toMatchObject({ energyEv: 77, massAmu: 0.00054858 });
});

test("arrow keys step a focused field and the step stays when it is left", async ({ page }) => {
  await flown(page);
  const energy = page.getByRole("textbox", { name: "Energy", exact: true });
  await energy.fill("50");
  await energy.press("Enter");
  await energy.focus();
  await energy.press("ArrowUp");
  await expect(energy).toHaveValue("51.0");
  await energy.press("Tab");
  await expect(energy).toHaveValue("51.0");
  expect((await source(page)).energyEv).toBe(51);
});

test("an emptied field goes back to its value; Escape drops what was typed", async ({ page }) => {
  await flown(page);
  const energy = page.getByRole("textbox", { name: "Energy", exact: true });
  await energy.fill("50");
  await energy.press("Enter");
  await energy.fill("");
  await energy.press("Enter");
  await expect(energy).toHaveValue("50.0");
  const x = page.getByRole("textbox", { name: "Position X", exact: true });
  await x.fill("3");
  await x.press("Enter");
  await x.fill(" ");
  await x.press("Enter");
  await expect(x).toHaveValue("3");
  await x.fill("8");
  await x.press("Escape");
  await expect(x).toHaveValue("3");
  expect((await source(page)).position[0]).toBe(3);
});
