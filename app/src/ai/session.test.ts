import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AiErrorCode, Method, Methods } from "./protocol";

// The provider session behind the chat: the approval mode it really runs in, the folder it was
// started for, and a bridge that restarted and no longer knows it.
const calls: { method: Method; params: Record<string, unknown> }[] = [];
let answer: (method: Method, params: Record<string, unknown>) => unknown = () => undefined;
let emit: (e: unknown) => void = () => {};
vi.mock("./client", () => ({
  onAiEvent: (fn: (e: unknown) => void) => (emit = fn),
  request: async <M extends Method>(method: M, params: Methods[M]["params"]) => {
    calls.push({ method, params: params as Record<string, unknown> });
    const given = await answer(method, params as Record<string, unknown>);
    if (given !== undefined) return given;
    if (method === "chat.start") return { sessionId: `s${calls.length}`, provider: "chatgpt", model: "m", workspace: (params as { workspace: string }).workspace };
    return { turnId: "t1" };
  },
}));
vi.mock("../state/projectDir", () => ({ projectDataDir: () => null, writeProjectFile: async () => true, readProjectText: async () => null, listProjectFiles: async () => [], deleteProjectFile: async () => true }));
vi.mock("../state/project", () => ({ dirname: (p: string) => p.replace(/[\\/][^\\/]*$/, "") }));

async function freshStore() {
  vi.resetModules();
  const store = await import("./store");
  const { useApp } = await import("../state/store");
  useApp.setState({ project: { name: "p", nameKey: null, path: "/w/p.simrep", dir: "/w" } });
  store.useAi.setState({ accounts: { chatgpt: { status: { provider: "chatgpt", authenticated: true, accounts: [{ id: "g1", provider: "chatgpt", label: "me", authenticated: true, planEnabled: true }] } } } as never });
  return store;
}
const methods = () => calls.map((c) => c.method);
/** The error class of the freshly loaded store (vi.resetModules). */
const fail = async (code: AiErrorCode, message: string) => {
  const { AiError } = await import("./protocol");
  throw new AiError(code, message);
};
const unknownSession = () => fail("INVALID_PARAMS", "Unknown chat session.");

describe("the provider session of a chat", () => {
  beforeEach(() => {
    calls.length = 0;
    answer = () => undefined;
  });

  it("asks when the panel went back to Ask while the bypass session was starting", async () => {
    const store = await freshStore();
    await store.setApproval("bypass");
    let started = () => {};
    const starting = new Promise<void>((r) => (started = r));
    answer = (method) => (method === "chat.start" ? starting.then(() => undefined) : undefined);
    const sent = store.send("refine it");
    await vi.waitFor(() => expect(methods()).toContain("chat.start"));
    expect(calls.at(-1)!.params.approvalMode).toBe("bypass");
    await store.setApproval("ask");
    started();
    await sent;
    expect(calls.slice(-2)).toMatchObject([{ method: "chat.setApprovalMode", params: { mode: "ask" } }, { method: "chat.send" }]);
  });

  it("does not send the turn when the stricter mode could not be set", async () => {
    const store = await freshStore();
    await store.setApproval("bypass");
    answer = (method) => {
      if (method === "chat.start") void store.setApproval("ask");
      if (method === "chat.setApprovalMode") return fail("PROVIDER_ERROR", "no");
      return undefined;
    };
    await store.send("refine it");
    expect(methods()).not.toContain("chat.send");
    expect(store.useAi.getState().chat.running).toBe(false);
  });

  it("keeps the session when the bridge resolves the folder to another spelling", async () => {
    const store = await freshStore();
    answer = (method) => (method === "chat.start" ? { sessionId: "s1", provider: "chatgpt", model: "m", workspace: "/real/w" } : undefined);
    await store.send("one");
    emit({ type: "done", provider: "chatgpt", sessionId: "s1", status: "completed" });
    await store.send("two");
    expect(methods()).toEqual(["chat.start", "chat.send", "chat.send"]);
  });

  it("ends the turn when Stop finds that the bridge no longer knows the session", async () => {
    const store = await freshStore();
    await store.send("one");
    emit({ type: "tool_call", provider: "chatgpt", sessionId: "s1", callId: "c", name: "fly", arguments: {} });
    answer = (method) => (method === "chat.cancel" ? unknownSession() : undefined);
    await store.cancel();
    const { chat } = store.useAi.getState();
    expect(chat.running).toBe(false);
    expect(chat.items.map((i) => (i.kind === "tool" || i.kind === "ended" ? i.status : i.kind))).toEqual(["user", "skipped", "interrupted"]);
    answer = () => undefined;
    await store.send("two");
    expect(methods().slice(-2)).toEqual(["chat.start", "chat.send"]);
  });

  it("starts a new session after a message to one the bridge no longer knows", async () => {
    const store = await freshStore();
    await store.send("one");
    emit({ type: "done", provider: "chatgpt", sessionId: "s1", status: "completed" });
    answer = (method) => (method === "chat.send" ? unknownSession() : undefined);
    await store.send("two");
    answer = () => undefined;
    await store.send("three");
    expect(methods().slice(-2)).toEqual(["chat.start", "chat.send"]);
  });
});
