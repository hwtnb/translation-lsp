import * as vscode from "vscode";
import { CloseAction, type LanguageClientOptions } from "vscode-languageclient/node";
import { afterEach, expect, test, vi } from "vitest";
import { activate, deactivate } from "../src/extension";

const host = vi.hoisted(() => ({
  state: "running",
  executeCommand: vi.fn(),
  registerCommand: vi.fn<(_id: string, command: () => Promise<void>) => void>(),
  sendRequest: vi.fn(),
  asHover: vi.fn(),
  start: vi.fn<() => Promise<void>>(),
  stop: vi.fn(),
  options: vi.fn<(_options: LanguageClientOptions) => void>(),
}));

vi.mock("vscode", () => ({
  EventEmitter: class {},
  LogLevel: { Off: 0 },
  commands: { registerCommand: host.registerCommand, executeCommand: host.executeCommand },
  window: {
    visibleTextEditors: [
      {
        document: { uri: new URL("file:///example.ts"), version: 7, languageId: "typescript" },
        selection: { active: { line: 4, character: 2 } },
      },
    ],
  },
  workspace: {
    getConfiguration: () => ({
      get: (name: string) => (name === "server.path" ? process.execPath : undefined),
      inspect: () => undefined,
    }),
    onDidChangeConfiguration: vi.fn(),
  },
}));

vi.mock("../src/translation", () => ({
  TranslationThreads: class {
    close() {}
  },
  SHOW_TRANSLATION: "translation-lsp/showTranslation",
}));

vi.mock("vscode-languageclient/node", () => ({
  RevealOutputChannelOn: { Never: 4 },
  State: { Running: "running" },
  CloseAction: { DoNotRestart: "do not restart" },
  LanguageClient: class {
    constructor(_id: string, _name: string, _launch: unknown, options: LanguageClientOptions) {
      host.options(options);
    }
    state = host.state;
    initializeResult = {
      capabilities: { experimental: { translationLsp: { translateHover: true } } },
    };
    code2ProtocolConverter = {
      asTextDocumentIdentifier: (doc: vscode.TextDocument) => ({ uri: doc.uri.toString() }),
      asPosition: (position: vscode.Position) => position,
    };
    protocol2CodeConverter = { asHover: host.asHover };
    start = host.start;
    stop = host.stop;
    sendRequest = host.sendRequest;
    registerFeature() {}
    onNotification() {}
    onRequest() {}
    onDidChangeState() {}
  },
}));

function startExtension() {
  return activate({
    subscriptions: [] as vscode.Disposable[],
    extension: { packageJSON: { activationEvents: ["onLanguage:typescript"] } },
    extensionPath: import.meta.dirname,
  } as vscode.ExtensionContext);
}

afterEach(async () => {
  await deactivate();
  host.state = "running";
  vi.clearAllMocks();
});

test("the registered Hover translates the descriptions collected at the requested place", async () => {
  host.start.mockResolvedValue();
  await startExtension();
  const { document, selection } = vscode.window.visibleTextEditors[0];
  const position = selection.active;
  const token = {
    isCancellationRequested: false,
    onCancellationRequested: () => ({ dispose() {} }),
  };
  const params = { textDocument: { uri: document.uri.toString(), version: 7 }, position };
  const translated = { contents: { kind: "markdown", value: "訳文" } };
  const shown = { contents: [{ value: "訳文" }] };
  host.asHover.mockReturnValueOnce(shown);
  host.sendRequest.mockResolvedValueOnce({ proceed: true }).mockResolvedValueOnce(translated);
  host.executeCommand.mockResolvedValueOnce([{ contents: [{ value: "**Description**" }] }]);
  const next = vi.fn().mockResolvedValue(undefined);
  const hover = host.options.mock.calls[0][0].middleware?.provideHover;
  const result = await hover?.(document, position, token, next);

  expect(next).toHaveBeenCalledWith(document, position, token);
  expect(host.executeCommand).toHaveBeenCalledWith(
    "vscode.executeHoverProvider",
    document.uri,
    position,
  );
  expect(host.sendRequest.mock.calls).toStrictEqual([
    ["translation-lsp/prepareHover", params, token],
    ["translation-lsp/translateHover", { ...params, contents: ["**Description**"] }, token],
  ]);
  expect(host.asHover).toHaveBeenCalledWith(translated);
  expect(result).toBe(shown);
});

test("the restart command replaces a client before its start promise settles", async () => {
  host.state = "starting";
  let answer!: () => void;
  host.start.mockReturnValue(
    new Promise<void>((resolve) => {
      answer = resolve;
    }),
  );
  const activated = vi.fn();
  const activation = startExtension().then(activated);
  try {
    await vi.waitFor(() => expect(activated).toHaveBeenCalledOnce());
    const restart = host.registerCommand.mock.calls.find(
      ([id]) => id === "translationLsp.restartServer",
    );
    if (!restart) throw new Error("Restart command was not registered");
    const restarting = restart[1]();
    await vi.waitFor(() => expect(host.start).toHaveBeenCalledTimes(2));
    await restarting;
    const [first, second] = host.options.mock.calls;
    const retired = { action: CloseAction.DoNotRestart, handled: true };
    expect(await first[0].errorHandler?.closed()).toStrictEqual(retired);
    await deactivate();
    expect(await second[0].errorHandler?.closed()).toStrictEqual(retired);
    expect(host.stop).not.toHaveBeenCalled();
  } finally {
    answer();
    await activation;
  }
});
