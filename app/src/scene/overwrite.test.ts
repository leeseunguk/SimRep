import { beforeEach, expect, it, vi } from "vitest";

const dialog = vi.hoisted(() => {
  Object.assign(globalThis, { window: globalThis, addEventListener: () => undefined });
  return { asked: [] as string[], answer: true };
});
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async (body: string) => (dialog.asked.push(body), dialog.answer) }));

import { writeAsking } from "./overwrite";

const exists = (...names: string[]) => ({ code: "export", detail: "filesExist", reason: { code: "filesExist", params: { files: names.join(", "), names } } });

beforeEach(() => {
  dialog.asked.length = 0;
  dialog.answer = true;
});

it("asks about the existing files by name and writes once they are confirmed", async () => {
  const tried: string[][] = [];
  const files = ["out.pa1", "out.pa2"];
  const result = await writeAsking(async (overwrite) => {
    tried.push(overwrite);
    // out.pa2 appears after the first question.
    const blocked = files.slice(0, tried.length).filter((f) => !overwrite.includes(f));
    if (blocked.length) throw exists(...blocked);
    return "written";
  });
  expect(result).toEqual({ value: "written", overwrite: files });
  expect(tried).toEqual([[], ["out.pa1"], files]);
  expect(dialog.asked).toHaveLength(2);
  expect(dialog.asked[0]).toContain("out.pa1");
  expect(dialog.asked[1]).toContain("out.pa2");
});

it("does not write when the user declines, and passes other errors on", async () => {
  dialog.answer = false;
  const write = vi.fn(async () => Promise.reject(exists("out.pa1")));
  expect(await writeAsking(write)).toBeNull();
  expect(write).toHaveBeenCalledTimes(1);
  const other = { code: "export", detail: "disk full" };
  await expect(writeAsking(async () => Promise.reject(other))).rejects.toBe(other);
  expect(dialog.asked).toHaveLength(1);
});
