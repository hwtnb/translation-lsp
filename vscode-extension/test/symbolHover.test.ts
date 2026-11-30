import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  COLLECT_MS,
  type HoverRequest,
  MAX_BYTES,
  MAX_CONTENTS,
  SETTLE_MS,
  SymbolHovers,
  readContents,
  translatesHovers,
} from "../src/symbolHover";

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

/** A token that a test cancels. */
function makeToken() {
  const listeners = new Set<() => void>();
  return {
    isCancellationRequested: false,
    onCancellationRequested(listener: () => void) {
      listeners.add(listener);
      return { dispose: () => listeners.delete(listener) };
    },
    cancel() {
      this.isCancellationRequested = true;
      for (const listener of listeners) {
        listener();
      }
    },
    /** How many listeners nobody disposed of. */
    get listening() {
      return listeners.size;
    },
  };
}

/** A request whose Hover is text, with what it was asked in `asked`. */
function makeRequest(changes: Partial<HoverRequest<string>> = {}) {
  const canceled = makeToken();
  const asked: string[] = [];
  const state = { version: 1 as number | undefined, connection: {} as unknown };
  const request: HoverRequest<string> = {
    place: "file:///a.ts 1:2",
    canceled,
    async next() {
      asked.push("next");
      return undefined;
    },
    isEligible: () => true,
    getConnection: () => state.connection,
    getVersion: () => state.version,
    async prepare(version) {
      asked.push(`prepare ${version}`);
      return true;
    },
    async collect() {
      asked.push("collect");
      return [{ contents: [{ value: "A description." }] }];
    },
    async translate(version, contents) {
      asked.push(`translate ${version} ${contents.join("|")}`);
      return "訳文";
    },
    ...changes,
  };
  return { request, canceled, asked, state };
}

/** What `promise` gives once every timer ran. */
async function finish<T>(promise: Promise<T>): Promise<T> {
  // A rejection is handled by whoever awaits the result.
  promise.catch(() => {});
  await vi.runAllTimersAsync();
  return promise;
}

test("a Hover that shows nothing itself shows the translation of the others", async () => {
  const { request, canceled, asked } = makeRequest();
  expect(await finish(new SymbolHovers().provide(request))).toBe("訳文");
  expect(asked).toStrictEqual(["next", "prepare 1", "collect", "translate 1 A description."]);
  expect(canceled.listening).toBe(0);
});

test("a Hover of the server is shown as it is, and its failure is passed on", async () => {
  const own = makeRequest({ next: async () => "コメントの訳文" });
  expect(await finish(new SymbolHovers().provide(own.request))).toBe("コメントの訳文");
  expect(own.asked).toStrictEqual([]);

  const failed = makeRequest({ next: () => Promise.reject(new Error("Queue is full")) });
  await expect(finish(new SymbolHovers().provide(failed.request))).rejects.toThrow("Queue is full");
  expect(failed.asked).toStrictEqual([]);
});

test("a Hover asked for while the others are collected shows nothing", async () => {
  const hovers = new SymbolHovers();
  const inner: (string | undefined)[] = [];
  const reentering = makeRequest();
  const outer = makeRequest({
    async collect() {
      // VS Code asks this extension too.
      inner.push(await hovers.provide(reentering.request));
      return ["A description."].map((value) => ({ contents: [value] }));
    },
  });
  expect(await finish(hovers.provide(outer.request))).toBe("訳文");
  expect(inner).toStrictEqual([undefined]);
  expect(reentering.asked).toStrictEqual([]);

  // Another place is free, and so is this one afterwards.
  expect(await finish(hovers.provide(reentering.request))).toBe("訳文");
});

test("another place collects at the same time", async () => {
  const hovers = new SymbolHovers();
  const never = makeRequest({ collect: () => new Promise(() => {}) });
  const other = makeRequest({ place: "file:///a.ts 1:3" });
  const first = hovers.provide(never.request);
  await vi.advanceTimersByTimeAsync(SETTLE_MS);
  expect(await finish(hovers.provide(other.request))).toBe("訳文");
  expect(await finish(first)).toBe(undefined);
});

test("the mark stays until the collection ends, not until the Hover gives up", async () => {
  const hovers = new SymbolHovers();
  let end!: (value: unknown) => void;
  const slow = makeRequest({ collect: () => new Promise((resolve) => (end = resolve)) });
  const given = hovers.provide(slow.request);
  await vi.advanceTimersByTimeAsync(SETTLE_MS + COLLECT_MS - 1);
  let settled = false;
  void given.then(() => (settled = true));
  await vi.advanceTimersByTimeAsync(0);
  expect(settled).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  expect(await given).toBe(undefined);
  expect(slow.canceled.listening).toBe(0);

  const blocked = makeRequest();
  expect(await finish(hovers.provide(blocked.request))).toBe(undefined);
  expect(blocked.asked).toStrictEqual([]);

  // What came too late is dropped, and the place is free again.
  end([{ contents: ["A late description."] }]);
  await vi.advanceTimersByTimeAsync(0);
  expect(slow.asked).not.toContain("translate 1 A late description.");
  expect(await finish(hovers.provide(blocked.request))).toBe("訳文");
});

test("a Hover that passed the first check finds the mark of another before it collects", async () => {
  const hovers = new SymbolHovers();
  const first = makeRequest({ collect: () => new Promise(() => {}) });
  const second = makeRequest();
  const given = [hovers.provide(first.request), hovers.provide(second.request)];
  await vi.runAllTimersAsync();
  expect(await Promise.all(given)).toStrictEqual([undefined, undefined]);
  expect(second.asked).toStrictEqual(["next", "prepare 1"]);
});

test("a collection that fails frees its place and shows nothing", async () => {
  const hovers = new SymbolHovers();
  for (const collect of [
    () => Promise.reject(new Error("No provider")),
    () => {
      throw new Error("No command");
    },
  ]) {
    const failed = makeRequest({ collect });
    expect(await finish(hovers.provide(failed.request))).toBe(undefined);
  }
  expect(await finish(hovers.provide(makeRequest().request))).toBe("訳文");
});

test("requests that fail show nothing", async () => {
  for (const changes of [
    { prepare: () => Promise.reject(new Error("Connection got disposed")) },
    { translate: () => Promise.reject(new Error("Connection got disposed")) },
  ]) {
    const { request } = makeRequest(changes);
    expect(await finish(new SymbolHovers().provide(request))).toBe(undefined);
  }
});

test("a canceled Hover asks nothing more, at each step", async () => {
  const steps = ["next", "prepare 1", "collect"];
  for (const [index, step] of steps.entries()) {
    const made = makeRequest();
    const cancelAt =
      <T>(name: string, value: T) =>
      async () => {
        made.asked.push(name);
        if (name === step) {
          made.canceled.cancel();
        }
        return value;
      };
    made.request.next = cancelAt("next", undefined);
    made.request.prepare = cancelAt("prepare 1", true);
    made.request.collect = cancelAt("collect", [{ contents: ["A description."] }]);
    expect(await finish(new SymbolHovers().provide(made.request))).toBe(undefined);
    expect(made.asked).toStrictEqual(steps.slice(0, index + 1));
    expect(made.canceled.listening).toBe(0);
  }

  // While it waits for the pointer to settle.
  const passed = makeRequest();
  const given = new SymbolHovers().provide(passed.request);
  await vi.advanceTimersByTimeAsync(SETTLE_MS - 1);
  passed.canceled.cancel();
  expect(await finish(given)).toBe(undefined);
  expect(passed.asked).toStrictEqual(["next"]);
  // While the others are collected.
  const collecting = makeRequest({ collect: () => new Promise(() => {}) });
  const waiting = new SymbolHovers().provide(collecting.request);
  await vi.advanceTimersByTimeAsync(SETTLE_MS);
  collecting.canceled.cancel();
  expect(await waiting).toBe(undefined);
  // A Hover of the server that was canceled is not shown either.
  const own = makeRequest();
  own.request.next = async () => {
    own.canceled.cancel();
    return "コメントの訳文";
  };
  expect(await finish(new SymbolHovers().provide(own.request))).toBe(undefined);
});

test("a document that changed or closed, or a server that restarted, gets nothing", async () => {
  for (const change of [
    (state: { version?: number }) => (state.version = 2),
    (state: { version?: number }) => (state.version = undefined),
    (state: { connection?: unknown }) => (state.connection = {}),
    (state: { connection?: unknown }) => (state.connection = undefined),
  ]) {
    const beforePrepare = makeRequest();
    const given = new SymbolHovers().provide(beforePrepare.request);
    await vi.advanceTimersByTimeAsync(SETTLE_MS - 1);
    change(beforePrepare.state);
    expect(await finish(given)).toBe(undefined);
    expect(beforePrepare.asked).toStrictEqual(["next"]);

    const duringPrepare = makeRequest();
    duringPrepare.request.prepare = async () => {
      change(duringPrepare.state);
      return true;
    };
    expect(await finish(new SymbolHovers().provide(duringPrepare.request))).toBe(undefined);
    expect(duringPrepare.asked).toStrictEqual(["next"]);

    const duringCollect = makeRequest();
    duringCollect.request.collect = async () => {
      change(duringCollect.state);
      return [{ contents: ["A description."] }];
    };
    expect(await finish(new SymbolHovers().provide(duringCollect.request))).toBe(undefined);
    expect(duringCollect.asked).toStrictEqual(["next", "prepare 1"]);

    const duringTranslate = makeRequest();
    duringTranslate.request.translate = async () => {
      change(duringTranslate.state);
      return "訳文";
    };
    expect(await finish(new SymbolHovers().provide(duringTranslate.request))).toBe(undefined);
  }
});

test("nothing is asked of a server that does not translate Hovers, or in other documents", async () => {
  for (const changes of [{ getConnection: () => undefined }, { isEligible: () => false }]) {
    const { request, asked } = makeRequest(changes);
    expect(await finish(new SymbolHovers().provide(request))).toBe(undefined);
    expect(asked).toStrictEqual(["next"]);
  }
  expect(translatesHovers({ experimental: { translationLsp: { translateHover: true } } })).toBe(
    true,
  );
  for (const capabilities of [
    undefined,
    null,
    {},
    { experimental: null },
    { experimental: true },
    { experimental: { translationLsp: null } },
    { experimental: { translationLsp: {} } },
    { experimental: { translationLsp: { translateHover: "true" } } },
  ]) {
    expect(translatesHovers(capabilities), JSON.stringify(capabilities)).toBe(false);
  }
});

test("a Hover that the server refuses collects nothing", async () => {
  const { request, asked } = makeRequest({ prepare: async () => false });
  expect(await finish(new SymbolHovers().provide(request))).toBe(undefined);
  expect(asked).toStrictEqual(["next"]);
});

test("the contents are read in order, whatever their form, without the empty ones", () => {
  expect(
    readContents([
      { contents: [{ value: "One." }, { value: " \n" }, "Two."] },
      { contents: [] },
      { contents: [{ language: "ts", value: "let x;" }, null, {}, { value: 1 }] },
      null,
      { contents: { value: "Three." } },
    ]),
  ).toStrictEqual(["One.", "Two.", "```ts\nlet x;\n```", "Three."]);
  for (const hovers of [undefined, null, {}, "text", []]) {
    expect(readContents(hovers)).toStrictEqual([]);
  }
});

test("nothing is sent without contents, or with more than the limits", async () => {
  const translated = async (contents: string[]) => {
    const { request, asked } = makeRequest({ collect: async () => [{ contents }] });
    await finish(new SymbolHovers().provide(request));
    return asked.length > 2;
  };
  expect(await translated([])).toBe(false);
  expect(await translated(["", " "])).toBe(false);
  expect(await translated(Array(MAX_CONTENTS).fill("a"))).toBe(true);
  expect(await translated(Array(MAX_CONTENTS + 1).fill("a"))).toBe(false);
  expect(await translated([...Array(MAX_CONTENTS).fill("a"), ""])).toBe(true);
  // The limit counts bytes.
  const character = "あ";
  const length = Math.floor(MAX_BYTES / 3);
  expect(await translated([character.repeat(length)])).toBe(true);
  expect(await translated([character.repeat(length), "ab"])).toBe(false);
});
