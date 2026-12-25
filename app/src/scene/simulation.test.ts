import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FlyRequest, RefineMessage } from "./backend";
import { defaultSource, type Flight } from "./flight";
import { defaultSlice, type PaInfo } from "./pa";
import type { PaObject } from "../state/store";

/** The native core: every command waits until the test answers it. */
const native = vi.hoisted(() => {
  // state/history.ts watches the pointer; the app's unit tests run without a DOM.
  Object.assign(globalThis, { window: globalThis, addEventListener: () => undefined });
  interface Call<A> { args: A; resolve(v: unknown): void; reject(e: unknown): void }
  return {
    fly: [] as Call<FlyRequest>[],
    adjust: [] as Call<[number, number][]>[],
    refine: [] as { send(m: RefineMessage | ArrayBuffer): void; started(job: number): void }[],
    cancelled: [] as number[],
    velocities: [] as unknown[],
    traced: [] as FlyRequest[],
  };
});

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true, invoke: vi.fn(async () => undefined), Channel: class {} }));
vi.mock("./backend", async (original) => ({
  ...(await original<typeof import("./backend")>()),
  closeSession: () => undefined,
  fly: (args: FlyRequest) => new Promise((resolve, reject) => native.fly.push({ args, resolve, reject })),
  fastAdjust: (_id: string, args: [number, number][]) => new Promise((resolve, reject) => native.adjust.push({ args, resolve, reject })),
  refineStart: (_id: string, _dir: string | null, _device: string, send: (m: RefineMessage | ArrayBuffer) => void) =>
    new Promise<number>((started) => native.refine.push({ send, started })),
  refineCancel: async (job: number) => void native.cancelled.push(job),
  ionTrace: async (request: FlyRequest) => {
    native.traced.push(request);
    throw { code: "unexpected", detail: "no trace" };
  },
  flightVelocities: async (...args: unknown[]) => {
    native.velocities.push(args);
    return new Float64Array([9, 9, 9]);
  },
}));
vi.mock("./importPa", () => ({ buildPaSurface: async () => ({ quads: new Float32Array(0), count: 0, step: 1 }), formatOfName: () => "pa0", voltagesOf: () => ({}) }));
vi.mock("./electrodes", () => ({ computeLabels: async () => null }));
vi.mock("./pa", async (original) => ({
  ...(await original<typeof import("./pa")>()),
  // An adjusted field is told apart by its one potential.
  parsePotentialsPacket: (packet: { v: number }) => ({ info, grid: { potentials: new Float32Array([packet.v]), electrodes: new Uint8Array(1) } }),
}));
vi.mock("./flight", async (original) => ({ ...(await original<typeof import("./flight")>()), parseFlight: (f: Flight) => f }));

const info = { fileName: "lens.pa0", path: "/p/lens.pa0", fileSize: 1, nx: 3, ny: 3, nz: 1, dx: 1, dy: 1, dz: 1, points: 9, symmetry: "planar", mirror: [false, false, false], antiMirror: [false, false, false], field: "electrostatic", potentialMin: 0, potentialMax: 1, cuts: null } as unknown as PaInfo;
/** A new array per test: commands a test leaves unanswered are not the next one's. */
let id = "a0";
const array = (patch: Partial<PaObject> = {}): PaObject =>
  ({
    id, kind: "pa", fileName: "lens.pa0", fileSize: 1, formatId: "pa0", info,
    grid: { potentials: new Float32Array([0]), electrodes: new Uint8Array(1) }, surface: { quads: new Float32Array(0), count: 0, step: 1 },
    showMirrors: true, slice: defaultSlice(info), visible: true, path: "/p/lens.pa0",
    fast: { state: "ready", electrodes: [{ number: 1, voltage: 0 }] }, voltages: { 1: 0 }, electrodeSet: null, electrodeNames: {}, hiddenElectrodes: [], template: null,
    source: defaultSource(info), liveFly: true, showTrajectories: true, outputDir: null, refine: null, flight: { status: "idle", result: null, error: null },
    ...patch,
  }) as unknown as PaObject;
const flight = (token: number): Flight => ({ header: { token, ions: 1, device: { kind: "cpu", name: "CPU", threads: 1 }, flyMs: 1, points: 0 } }) as unknown as Flight;

const { useApp } = await import("../state/store");
const history = await import("../state/history");
const sim = await import("./simulation");
const { useResults } = await import("../results/store");
await import("../results/trace");
const { cancelRefine, flyNow, setElectrodeVoltage, startRefine } = sim;

const current = () => useApp.getState().objects.find((o): o is PaObject => o.id === id && o.kind === "pa")!;
const settle = () => new Promise((r) => setTimeout(r, 5));
const remove = () => useApp.getState().removeObject(id);

describe("simulation results and the array they belong to", () => {
  let n = 0;
  beforeEach(async () => {
    id = `a${++n}`;
    await settle();
    for (const list of Object.values(native)) list.length = 0;
    useApp.setState({ objects: [array()], selectedId: id, logs: [] });
    history.resetHistory();
  });

  it("flies again when the voltages were edited during the first flight", async () => {
    void flyNow(id);
    setElectrodeVoltage(id, 1, 50);
    native.fly[0]!.resolve(flight(1));
    await settle();
    expect(native.fly.map((f) => f.args.voltages)).toEqual([[[1, 0]], [[1, 50]]]);
    native.fly[1]!.resolve(flight(2));
    await settle();
    expect(current().flight.result?.header.token).toBe(2);
    expect(native.fly).toHaveLength(2);
  });

  it("does not fly again when live re-flying is off", async () => {
    useApp.setState({ objects: [array({ liveFly: false })] });
    void flyNow(id);
    setElectrodeVoltage(id, 1, 50);
    native.fly[0]!.resolve(flight(1));
    await settle();
    expect(native.fly).toHaveLength(1);
  });

  it("knows when the shown flight is older than the settings, and what it was flown with", async () => {
    useApp.setState({ objects: [array({ liveFly: false })] });
    void flyNow(id);
    native.fly[0]!.resolve(flight(1));
    await settle();
    expect(sim.resultOutdated(current())).toBe(false);
    setElectrodeVoltage(id, 1, 50);
    expect(sim.resultOutdated(current())).toBe(true);
    expect(sim.flown(current()).voltages).toEqual({ 1: 0 });
    setElectrodeVoltage(id, 1, 0);
    expect(sim.resultOutdated(current())).toBe(false);
    const source = current().source;
    const edit = (patch: Partial<typeof source>) => useApp.getState().updatePa(id, () => ({ source: { ...source, ...patch } }));
    edit({ energyEv: source.energyEv + 1 });
    expect(sim.resultOutdated(current())).toBe(true);
    expect(sim.flown(current()).source.energyEv).toBe(source.energyEv);
    // How many paths are drawn does not change the flight.
    edit({ drawCount: (source.drawCount ?? 0) + 1 });
    expect(sim.resultOutdated(current())).toBe(false);
  });

  it("sends the newest voltages after a field update failed", async () => {
    setElectrodeVoltage(id, 1, 10);
    setElectrodeVoltage(id, 1, 20);
    native.adjust[0]!.reject({ code: "unexpected", detail: "busy" });
    await settle();
    expect(native.adjust.map((a) => a.args)).toEqual([[[1, 10]], [[1, 20]]]);
    native.adjust[1]!.resolve({ v: 20 });
    await settle();
    expect(current().grid.potentials[0]).toBe(20);
  });

  it("an array whose removal is undone after its refine was cancelled is not refining", async () => {
    const before = current().grid;
    void startRefine(id, "auto");
    native.refine[0]!.started(7);
    native.refine[0]!.send({ type: "start", device: { kind: "cpu", name: "CPU", threads: 1 }, stages: [], tolerance: 1e-7 } as unknown as RefineMessage);
    await settle();
    remove();
    native.refine[0]!.send({ type: "cancelled" } as RefineMessage);
    await settle();
    history.undo();
    await settle();
    expect(current().refine?.status).toBe("cancelled");
    expect(current().grid).toBe(before);
  });

  it("an array whose removal is undone while its refine starts can still cancel it", async () => {
    void startRefine(id, "auto");
    remove();
    native.refine[0]!.started(8);
    await settle();
    history.undo();
    await settle();
    cancelRefine(id);
    expect(native.cancelled).toEqual([8]);
  });

  it("an array whose removal is undone after its flight ended is not flying", async () => {
    void flyNow(id);
    remove();
    native.fly[0]!.resolve(flight(1));
    await settle();
    history.undo();
    await settle();
    expect(current().flight.status).toBe("idle");
  });

  it("an array whose removal is undone gets the field of its voltages", async () => {
    setElectrodeVoltage(id, 1, 10);
    remove();
    native.adjust[0]!.resolve({ v: 10 });
    await settle();
    history.undo();
    await settle();
    expect(native.adjust.at(-1)!.args).toEqual([[1, 10]]);
    native.adjust.at(-1)!.resolve({ v: 10 });
    await settle();
    expect(current().grid.potentials[0]).toBe(10);
  });

  it("traces the shown flight, not the settings edited since", async () => {
    useApp.setState({ objects: [array({ liveFly: false })] });
    void flyNow(id);
    native.fly[0]!.resolve(flight(1));
    await settle();
    setElectrodeVoltage(id, 1, 50);
    useResults.setState({ ion: { objectId: id, index: 0 } });
    await settle();
    useResults.setState({ ion: null });
    expect(native.traced.map((r) => r.voltages)).toEqual([[[1, 0]]]);
  });

  it("takes the end velocities of a stored run from the run, never from another session's flight", async () => {
    const stored = { ...flight(1), velocities: new Float64Array([1, 2, 3]) } as Flight;
    useApp.setState({ objects: [array({ flight: { status: "done", result: stored, error: null, stored: { runId: "r" } } })] });
    expect([...(await sim.finalVelocities(current()))]).toEqual([1, 2, 3]);
    useApp.setState({ objects: [array({ flight: { status: "done", result: flight(1), error: null, stored: { runId: "r" } } })] });
    await expect(sim.finalVelocities(current())).rejects.toMatchObject({ reason: { code: "flightExpired" } });
    expect(native.velocities).toEqual([]);
  });
});
