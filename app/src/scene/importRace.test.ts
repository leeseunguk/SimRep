import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FileFormat } from "./formats";

/** The native core: commands wait until the test answers them. */
const native = vi.hoisted(() => {
  Object.assign(globalThis, { window: globalThis, addEventListener: () => undefined });
  interface Call { path: string; units: string | null; resolve(v: unknown): void; reject(e: unknown): void }
  return { inspect: [] as Call[], build: [] as Call[], open: [] as (() => void)[], closed: [] as string[], surfaceFails: false, overwrite: [] as unknown[], asked: [] as string[], replace: false };
});

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true, invoke: vi.fn(async () => undefined), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async (body: string) => (native.asked.push(body), native.replace) }));
vi.mock("@tauri-apps/api/path", () => ({ documentDir: async () => "/docs", join: async (...p: string[]) => p.join("/") }));
vi.mock("./backend", async (original) => ({
  ...(await original<typeof import("./backend")>()),
  inspectGeometry: (path: string, units: string | null) => new Promise((resolve, reject) => native.inspect.push({ path, units, resolve, reject })),
  buildGeometry: ({ path, overwrite }: { path: string; overwrite?: string[] }) => new Promise((resolve, reject) => (native.overwrite.push(overwrite), native.build.push({ path, units: null, resolve, reject }))),
  openPa: () => new Promise((resolve) => native.open.push(() => resolve(new ArrayBuffer(0)))),
  closeSession: (id: string) => void native.closed.push(id),
}));
vi.mock("./geometry", () => ({ parseGeometryPacket: (p: unknown) => p }));
vi.mock("./importFiles", () => ({ importPaths: async () => [null] }));
vi.mock("./simulation", () => ({ startRefine: async () => undefined, waitForRefine: async () => true }));
vi.mock("./electrodes", () => ({ computeLabels: async () => ({ labels: null }) }));
vi.mock("./pa", async (original) => ({
  ...(await original<typeof import("./pa")>()),
  parsePacket: () => ({ info: { nx: 3, ny: 3, nz: 1, dx: 1, dy: 1, dz: 1, points: 9, potentialMin: 0, potentialMax: 1, mirror: [false, false, false], field: "electrostatic" }, grid: { potentials: new Float32Array(9), electrodes: new Uint8Array(9) } }),
}));
vi.mock("./pa.worker?worker", () => ({
  default: class {
    onmessage: ((e: unknown) => void) | null = null;
    postMessage({ id }: { id: number }) {
      queueMicrotask(() => this.onmessage?.({ data: native.surfaceFails ? { id, ok: false, code: "unexpected", detail: "no memory" } : { id, ok: true, type: "surface", quads: new Float32Array(0), count: 0, step: 1 } }));
    }
  },
}));

const { useApp } = await import("../state/store");
const { useWizard } = await import("../state/wizard");
const { closeWizard, openWizard, reinspect, runWizard } = await import("./importWizard");
const { importPaPath } = await import("./importPa");

const entry = (name: string) => ({ path: `/m/${name}`, name, size: 1 });
const model = (spacing: number) => ({ info: { parts: [], previewTriangles: 0, ms: 1, gem: null, suggestion: { spacing, origin: [0, 0, 0], dims: [3, 3, 3] } }, meshes: [] });
const settle = () => new Promise((r) => setTimeout(r, 5));
const wizard = () => useWizard.getState().wizard!;

beforeEach(() => {
  native.inspect.length = native.build.length = native.open.length = native.closed.length = native.overwrite.length = native.asked.length = 0;
  native.surfaceFails = false;
  useWizard.getState().close();
  useApp.setState({ objects: [], logs: [] });
});

describe("import wizard", () => {
  it("keeps the inspection of the units chosen last, whichever answer comes last", async () => {
    void openWizard(entry("a.stl"));
    void reinspect({ units: "inch" });
    void reinspect({ units: "mm" });
    native.inspect[2]!.resolve(model(1));
    await settle();
    native.inspect[1]!.resolve(model(25.4));
    native.inspect[0]!.resolve(model(7));
    await settle();
    expect(wizard()).toMatchObject({ units: "mm", spacing: 1, status: "ready" });
  });

  it("still rescales the grid when repair is switched while the units are read", async () => {
    void openWizard(entry("a.stl"));
    native.inspect[0]!.resolve(model(1));
    await settle();
    void reinspect({ units: "inch" });
    void reinspect({ repair: false });
    native.inspect[2]!.resolve(model(25.4));
    native.inspect[1]!.resolve(model(25.4));
    await settle();
    expect(wizard()).toMatchObject({ units: "inch", repair: false, spacing: 25.4 });
  });

  it("shows the failure of a closed wizard's file nowhere", async () => {
    void openWizard(entry("bad.stl"));
    closeWizard();
    void openWizard(entry("good.stl"));
    native.inspect[1]!.resolve(model(1));
    await settle();
    native.inspect[0]!.reject({ code: "geometry", detail: "broken" });
    await settle();
    expect(wizard()).toMatchObject({ fileName: "good.stl", status: "ready", error: null });
  });

  it("asks before a build replaces files, and keeps the wizard when declined", async () => {
    const exists = { code: "geometry", detail: "filesExist", reason: { code: "filesExist", params: { files: "a.pa#, a.pa0", names: ["a.pa#", "a.pa0"] } } };
    void openWizard(entry("a.stl"));
    native.inspect[0]!.resolve(model(1));
    await settle();
    useWizard.getState().set({ step: "refine" });
    native.replace = false;
    void runWizard();
    native.build[0]!.reject(exists);
    await settle();
    expect(native.asked[0]).toContain("a.pa#");
    expect(native.build).toHaveLength(1);
    expect(wizard()).toMatchObject({ step: "refine", status: "ready", error: null, objectId: null });
    native.replace = true;
    void runWizard();
    native.build[1]!.reject(exists);
    await settle();
    expect(native.overwrite).toEqual([[], [], ["a.pa#", "a.pa0"]]);
    // A closed wizard asks nothing.
    closeWizard();
    native.build[2]!.reject({ ...exists, reason: { code: "filesExist", params: { files: "a.pa1", names: ["a.pa1"] } } });
    await settle();
    expect(native.asked).toHaveLength(2);
  });

  it("a build of a closed wizard does not touch the one opened since", async () => {
    void openWizard(entry("a.stl"));
    native.inspect[0]!.resolve(model(1));
    await settle();
    void runWizard();
    closeWizard();
    void openWizard(entry("b.stl"));
    native.inspect[1]!.resolve(model(1));
    await settle();
    native.build[0]!.reject({ code: "geometry", detail: "disk full" });
    await settle();
    expect(wizard()).toMatchObject({ fileName: "b.stl", status: "ready", error: null, step: "parts" });
  });
});

describe("opening an array", () => {
  const format = { id: "pa", labelKey: "format.pa" } as unknown as FileFormat;

  it("closes the native array when it was removed while it was read", async () => {
    const opened = importPaPath(entry("a.pa"), format);
    const id = useApp.getState().objects[0]!.id;
    useApp.getState().removeObject(id);
    native.open[0]!();
    expect(await opened).toBeNull();
    expect(native.closed).toEqual([id]);
  });

  it("closes the native array when the UI could not show it", async () => {
    native.surfaceFails = true;
    const opened = importPaPath(entry("a.pa"), format);
    const id = useApp.getState().objects[0]!.id;
    native.open[0]!();
    expect(await opened).toBeNull();
    expect(native.closed).toEqual([id]);
  });
});
