import { beforeEach, describe, expect, it, vi } from "vitest";
import { defaultSlice, type PaInfo } from "../scene/pa";
import { defaultSource, type Flight } from "../scene/flight";
import type { FlyRequest } from "../scene/backend";
import { UNTITLED, useApp, type PaObject } from "./store";

/** What the native core does here, with hooks that let a test act while a command is running. */
const native = vi.hoisted(() => {
  // state/history.ts watches the pointer; the app's unit tests run without a DOM.
  Object.assign(globalThis, { window: globalThis, addEventListener: () => undefined, document: { title: "" } });
  return {
    text: new Map<string, string>(),
    project: new Map<string, Uint8Array | string>(),
    removed: [] as string[],
    onWriteText: null as null | (() => Promise<void> | void),
    onWriteProject: null as null | ((path: string) => Promise<void> | void),
    onHash: null as null | (() => Promise<void> | void),
    onList: null as null | (() => Promise<void> | void),
    exists: null as null | ((path: string) => boolean),
    onImport: null as null | ((path: string) => Promise<string | null>),
  };
});

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true, invoke: vi.fn(async () => undefined), Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setTitle: async () => undefined }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async () => true, open: async () => null, save: async () => "/p/picked.simrep" }));
vi.mock("../scene/importFiles", () => ({
  importPaths: async (paths: string[]) => Promise.all(paths.map((p) => native.onImport?.(p) ?? null)),
}));
vi.mock("../scene/backend", async (original) => ({
  ...(await original<typeof import("../scene/backend")>()),
  writeText: async (path: string, contents: string) => {
    await native.onWriteText?.();
    native.text.set(path, contents);
  },
  readText: async (path: string) => {
    if (!native.text.has(path)) throw { code: "notFound", detail: path };
    return native.text.get(path)!;
  },
  removeFile: async (path: string) => {
    native.removed.push(path);
    native.text.delete(path);
  },
  recoveryPath: async () => "/cfg/recovery.simrep",
  pathInfo: async (paths: string[]) => paths.filter((p) => native.exists?.(p) ?? true).map((path) => ({ path, name: path, size: 1 })),
  flightVelocities: async () => new Float64Array([1, 0, 0]),
  closeSession: () => undefined,
}));
vi.mock("../scene/simulation", () => ({
  flyRequest: (o: PaObject): FlyRequest => ({
    id: o.id, voltages: Object.entries(o.voltages).map(([n, v]) => [Number(n), v]),
    source: { kind: "beam", count: 1, massAmu: 1, chargeE: 1, energyEv: 1, positionMm: [0, 0, 0], direction: [1, 0, 0], coneDeg: 0, shape: "line", widthMm: 0 },
    bounds: null, placement: null, durationUs: 1, relativistic: true, precision: "live", collision: "allCorners", draw: 0, surfaces: true,
  }),
  setFlightListener: vi.fn(),
  setRequestOf: vi.fn(),
  flyNow: vi.fn(async () => undefined),
  startRefine: vi.fn(),
  waitForRefine: vi.fn(),
}));
vi.mock("./projectDir", () => ({
  fileSha256: async (path: string) => {
    await native.onHash?.();
    return `sha-${path}`;
  },
  listProjectFiles: async (_prefix: string, project: string) => {
    await native.onList?.();
    return [...native.project.keys()].filter((k) => k.startsWith(`${project}|`)).map((k) => ({ path: k.split("|")[1]!, size: 1 }));
  },
  readProjectFile: async () => null,
  readProjectText: async (path: string, project: string) => native.project.get(`${project}|${path}`) as string,
  writeProjectFile: async (path: string, data: Uint8Array | string, project: string) => {
    await native.onWriteProject?.(path);
    native.project.set(`${project}|${path}`, data);
  },
  deleteProjectFile: async () => undefined,
}));

import { initProjects, newFromFiles, openProject, restoreRecovery, saveProject } from "./project";
import { resetHistory } from "./history";
import { DEFAULT_RUNS_CONFIG, openRuns, recordFlight, resetRuns, saveRuns, useRuns } from "./runs";

const info: PaInfo = {
  mode: -2, symmetry: "cylindrical", nx: 3, ny: 3, nz: 1, dx: 1, dy: 1, dz: 1,
  mirror: { x: false, y: true, z: false }, antiMirror: { x: false, y: false, z: false },
  field: "electrostatic", refinable: true, maxVoltage: 1000, ng: 100, points: 9, electrodePoints: 0,
  potentialMin: 0, potentialMax: 0, electrodeMin: null, electrodeMax: null, electrodeValues: [], distinctElectrodeValues: 0,
  pa0: null, cuts: null,
};
function array(id: string, path = `/p/${id}.pa`): PaObject {
  return {
    id, kind: "pa", fileName: `${id}.pa`, fileSize: 128, visible: true, formatId: "pa", info: { ...info },
    path, fast: null, voltages: {}, grid: { potentials: new Float32Array(9), electrodes: new Uint8Array(9) },
    surface: { quads: new Float32Array(), count: 0, step: 1 }, showMirrors: true, slice: defaultSlice(info),
    electrodeSet: null, electrodeNames: {}, hiddenElectrodes: [], template: null, source: defaultSource(info),
    liveFly: false, showTrajectories: true, outputDir: null, refine: null, flight: { status: "idle", result: null, error: null },
  };
}
const flight = (): Flight => ({
  header: {
    ions: 1, drawn: 0, points: 0, surfaces: [{ surface: { kind: "wall", face: "+x" }, count: 1, tofMean: 1 }],
    tof: { n: 1, min: 1, max: 1, mean: 1, std: 0 }, keMean: 1, device: { kind: "cpu", name: "CPU" },
    precision: "live", executed: { device: "cpu", precision: "f64", surfaces: "exact" }, fallback: null,
    surface: { file: null as never, accuracy: "source" }, fieldMs: 0, prepareMs: 0, flyMs: 1, transferMs: 0, pathsMs: 0,
    pathsGpu: false, totalMs: 1, thinned: false, gpuBytes: 0, dispatchIons: 0, surfaceBytes: 1, token: 1,
  },
  offsets: new Uint32Array(2), points: new Float32Array(), ends: new Float64Array([1, 0, 0, 1]),
  surface: new Uint32Array(1), ke: new Float64Array([1]), velocities: new Float64Array([1, 0, 0]), roundTripMs: 1,
});
const request = {
  source: { kind: "beam" }, voltages: [], bounds: null, placement: null, durationUs: 1, relativistic: true, precision: "live", collision: "allCorners", draw: 0, surfaces: false,
} as unknown as FlyRequest;

const rename = (id: string, name: string) => useApp.getState().updatePa(id, () => ({ customName: name }));
const saved = (path: string) => JSON.parse(native.text.get(path)!) as { arrays: { name: string | null; file: { absolute: string } }[] };

beforeEach(() => {
  native.text.clear();
  native.project.clear();
  native.removed.length = 0;
  native.onWriteText = native.onWriteProject = native.onHash = native.onList = native.onImport = native.exists = null;
  resetRuns("/p/a.simrep");
  useApp.setState({ objects: [array("a")], project: { name: "a", nameKey: null, path: "/p/a.simrep", dir: "/p" }, selectedId: null, busy: null });
  resetHistory();
});

describe("saving", () => {
  it("keeps an edit made while the save is running marked unsaved, with its autosave", async () => {
    rename("a", "first");
    native.onWriteText = () => rename("a", "second");
    expect(await saveProject()).toBe(true);
    expect(saved("/p/a.simrep").arrays[0]!.name).toBe("first");
    expect(useApp.getState().dirty).toBe(true);
    expect(native.removed).toEqual([]);
  });

  it("does not hand its path to a project opened while the save was running", async () => {
    rename("a", "first");
    native.onImport = async (path) => {
      useApp.getState().addObject(array("b", path));
      return "b";
    };
    native.onWriteText = async () => {
      native.onWriteText = null;
      await newFromFiles(["/q/b.pa"]);
    };
    await saveProject();
    expect(useApp.getState().project).toEqual(UNTITLED);
    expect(useApp.getState().dirty).toBe(true);
    expect(useRuns.getState().project).toBeNull();
    // Ctrl+S on the new project must not overwrite the first one.
    await saveProject();
    expect(saved("/p/a.simrep").arrays.map((a) => a.file.absolute)).toEqual(["/p/a.pa"]);
    expect(saved("/p/picked.simrep").arrays.map((a) => a.file.absolute)).toEqual(["/q/b.pa"]);
  });

  it("two saves in a row end with the newer document", async () => {
    rename("a", "first");
    let slow = true;
    native.onWriteText = async () => {
      if (!slow) return;
      slow = false;
      await new Promise((r) => setTimeout(r, 20));
    };
    const one = saveProject();
    await Promise.resolve();
    rename("a", "second");
    await Promise.all([one, saveProject()]);
    expect(saved("/p/a.simrep").arrays[0]!.name).toBe("second");
    expect(useApp.getState().dirty).toBe(false);
  });

  it("refuses to save a project that is still being opened", async () => {
    await saveProject();
    const whole = JSON.parse(native.text.get("/p/a.simrep")!);
    whole.arrays = [whole.arrays[0], { ...whole.arrays[0], file: { path: "b.pa", absolute: "/p/b.pa" } }];
    native.text.set("/p/a.simrep", JSON.stringify(whole));
    let n = 0;
    native.onImport = async (path) => {
      if (n++ === 1) await saveProject(); // Ctrl+S between the first and the second array
      const id = `n${n}`;
      useApp.getState().addObject(array(id, path));
      return id;
    };
    await openProject("/p/a.simrep");
    expect(saved("/p/a.simrep").arrays).toHaveLength(2);
  });
});

it("does not autosave a half-loaded project over the recovery file", async () => {
  vi.useFakeTimers();
  try {
    initProjects();
    await saveProject();
    const whole = JSON.parse(native.text.get("/p/a.simrep")!);
    whole.arrays = [whole.arrays[0], { ...whole.arrays[0], file: { path: "b.pa", absolute: "/p/b.pa" } }];
    whole.recovery = { meta: { name: "a", nameKey: null, path: "/p/a.simrep", dir: "/p" } };
    native.text.set("/cfg/recovery.simrep", JSON.stringify(whole));
    let n = 0;
    const during: number[] = [];
    native.onImport = async (path) => {
      if (n++ === 1) {
        await new Promise((r) => setTimeout(r, 5000)); // a big array takes a while
        during.push(saved("/cfg/recovery.simrep").arrays.length);
      }
      const id = `n${n}`;
      useApp.getState().addObject(array(id, path));
      return id;
    };
    const done = restoreRecovery();
    await vi.advanceTimersByTimeAsync(6000);
    await done;
    expect(during).toEqual([2]);
    await vi.advanceTimersByTimeAsync(2000);
    expect(saved("/cfg/recovery.simrep").arrays).toHaveLength(2);
  } finally {
    vi.useRealTimers();
  }
});

describe("run history", () => {
  it("does not add a flight of the previous project to the one opened meanwhile", async () => {
    native.onHash = () => {
      native.onHash = null;
      resetRuns("/p/b.simrep");
    };
    await recordFlight("a", request, flight());
    expect(useRuns.getState().runs).toEqual([]);
    expect([...native.project.keys()]).toEqual([]);
  });

  it("ignores the stored runs of a project closed while they were being read", async () => {
    const run = await recordFlight("a", request, flight());
    native.onList = () => {
      native.onList = null;
      resetRuns(null);
    };
    await openRuns("/p/a.simrep", DEFAULT_RUNS_CONFIG);
    expect(run).not.toBeNull();
    expect(useRuns.getState().runs).toEqual([]);
  });

  it("writes a run recorded while the history is being saved", async () => {
    resetRuns(null);
    const first = await recordFlight("a", request, flight());
    let second: Awaited<ReturnType<typeof recordFlight>> = null;
    native.onWriteProject = async (path) => {
      if (!path.endsWith("run.json")) return;
      native.onWriteProject = null;
      second = await recordFlight("a", request, flight());
    };
    await saveRuns("/p/a.simrep");
    expect(second).not.toBeNull();
    for (const r of [first!, second!]) {
      expect(native.project.has(`/p/a.simrep|runs/${r.id}/run.json`)).toBe(true);
      expect(useRuns.getState().onDisk[r.id]).toBe(true);
    }
  });
});

describe("files of a project on a network share", () => {
  it("are found next to the project after the share was renamed", async () => {
    const file = { path: "arrays/a.pa", absolute: "\\\\old\\share\\p\\arrays\\a.pa" };
    native.text.set("\\\\new\\share\\p\\x.simrep", JSON.stringify({ format: "simrep-project", version: 2, view: { projection: "perspective", grid: true }, meshes: [], arrays: [{ file }] }));
    native.exists = (path) => path === "\\\\new\\share\\p\\arrays\\a.pa";
    const imported: string[] = [];
    native.onImport = async (path) => {
      imported.push(path);
      return null;
    };
    await openProject("\\\\new\\share\\p\\x.simrep");
    expect(imported).toEqual(["\\\\new\\share\\p\\arrays\\a.pa"]);
  });

  it("on another server are stored by their full path", async () => {
    useApp.setState({ objects: [array("a", "\\\\lab\\data\\a.pa")], project: { name: "a", nameKey: null, path: "\\\\home\\me\\a.simrep", dir: null } });
    await saveProject();
    const doc = JSON.parse(native.text.get("\\\\home\\me\\a.simrep")!) as { arrays: { file: { path: string } }[] };
    expect(doc.arrays[0]!.file.path).toBe("\\\\lab\\data\\a.pa");
  });
});
