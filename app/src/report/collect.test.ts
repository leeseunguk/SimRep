import { expect, it, vi } from "vitest";

const loaded = vi.hoisted(() => ({ run: null as unknown }));
vi.hoisted(() => Object.assign(globalThis, { window: globalThis, addEventListener: () => undefined, document: { title: "" } }));
vi.mock("../viewport/viewState", () => ({ captureViewport: () => null }));
vi.mock("../state/project", () => ({ projectTitle: () => "p" }));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true, invoke: vi.fn(async () => undefined), Channel: class {} }));

vi.mock("../state/runs", async (original) => ({ ...(await original<typeof import("../state/runs")>()), loadRun: async () => loaded.run }));
vi.mock("./summary", () => ({ summarize: () => ({}) }));

import { defaultSlice, type PaInfo } from "../scene/pa";
import { defaultSource, type Flight } from "../scene/flight";
import { flyRequest, setRequestOf } from "../scene/simulation";
import { useApp, type PaObject } from "../state/store";
import { useRuns, type StoredRun } from "../state/runs";
import { collectReport } from "./collect";

it("names the size cap in the warning about a run stored without its results", async () => {
  // Over the cap everything is dropped: 0 bytes were stored.
  const run = { id: "r1", seq: 1, label: "", createdAt: "2026-01-01T00:00:00.000Z", stored: { results: false, trajectories: false, velocities: false, bytes: 0, dropped: "results" }, plots: { histogram: null, detectorMap: null } } as unknown as StoredRun;
  useRuns.setState((s) => ({ runs: [run], config: { ...s.config, capMb: 150 } }));
  const { warnings } = await collectReport({ runIds: ["r1"], include3d: false, transcript: null });
  expect(warnings.find((w) => w.key === "report.warn.runDropped")?.params?.detail).toEqual({ key: "log.runResultsDropped", params: { cap: 150 } });
});

const info = {
  mode: -2, symmetry: "cylindrical", nx: 3, ny: 3, nz: 1, dx: 1, dy: 1, dz: 1, mirror: { x: false, y: true, z: false }, antiMirror: { x: false, y: false, z: false },
  field: "electrostatic", refinable: true, maxVoltage: 1000, ng: 100, points: 9, electrodePoints: 0, potentialMin: 0, potentialMax: 0, electrodeMin: null, electrodeMax: null,
  electrodeValues: [], distinctElectrodeValues: 0, pa0: null, cuts: null,
} as PaInfo;
const array = (): PaObject => ({
  id: "lens", kind: "pa", fileName: "lens.pa0", fileSize: 1, visible: true, formatId: "pa0", info, path: "/p/lens.pa0",
  fast: { state: "ready", electrodes: [{ number: 1, voltage: 0 }] }, voltages: { 1: 100 }, grid: { potentials: new Float32Array(9), electrodes: new Uint8Array(9) },
  surface: { quads: new Float32Array(), count: 0, step: 1 }, showMirrors: true, slice: defaultSlice(info), electrodeSet: null, electrodeNames: {}, hiddenElectrodes: [], template: null,
  source: { ...defaultSource(info), energyEv: 5 }, liveFly: false, showTrajectories: true, outputDir: null, refine: null, flight: { status: "idle", result: null, error: null },
});
const flight = {
  header: {
    ions: 1, drawn: 0, points: 0, surfaces: [{ surface: { kind: "wall", face: "+x" }, count: 1, tofMean: 1 }], tof: { n: 1, min: 1, max: 1, mean: 1, std: 0 }, keMean: 1,
    device: { kind: "cpu", name: "CPU" }, precision: "live", executed: { device: "cpu", precision: "f64", surfaces: "exact" }, fallback: null, surface: null, flyMs: 1, thinned: false, token: 1,
  },
  offsets: new Uint32Array(2), points: new Float32Array(), ends: new Float64Array([1, 0, 0, 1]), surface: new Uint32Array(1), ke: new Float64Array([1]), velocities: new Float64Array([1, 0, 0]), roundTripMs: 1,
} as unknown as Flight;
const report = () => collectReport({ runIds: [], include3d: false, transcript: null });

it("describes the settings the shown flight was flown with, not those edited since", async () => {
  const flownArray = array();
  setRequestOf(flight, flyRequest(flownArray), flownArray);
  const shown: PaObject = { ...flownArray, flight: { status: "done", result: flight, error: null } };
  useApp.setState({ objects: [shown], selectedId: "lens", logs: [] });
  expect((await report()).warnings.map((w) => w.key)).not.toContain("report.warn.outdated");
  useApp.setState({ objects: [{ ...shown, voltages: { 1: 250 }, source: { ...shown.source, energyEv: 9, durationUs: 77 } }] });
  const m = await report();
  expect(m.array?.electrodes.map((e) => e.voltage)).toEqual([100]);
  expect(m.source?.energyEv).toBe(5);
  expect(m.settings?.durationUs).toBe(shown.source.durationUs);
  expect(m.warnings.map((w) => w.key)).toContain("report.warn.outdated");
});

it("says so when the results of a stored run stand next to the current settings", async () => {
  const run = { id: "r1", seq: 1, label: "", createdAt: "2026-01-01T00:00:00.000Z", stored: { dropped: null } } as unknown as StoredRun;
  useRuns.setState({ runs: [run] });
  useApp.setState({ objects: [array()], selectedId: "lens", logs: [] });
  expect((await report()).warnings.map((w) => w.key)).not.toContain("report.warn.storedSettings"); // loadRun finds nothing here
  loaded.run = { settings: {}, histogramData: null, detectorMap: null, run: null };
  expect((await report()).warnings).toContainEqual({ key: "report.warn.storedSettings", params: { label: "Run 1" } });
});
