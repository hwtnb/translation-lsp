import * as vscode from "vscode";
import { expect, test, vi } from "vitest";
import { type Shown, TranslationThreads } from "../src/translation";

const { createCommentThread, env } = vi.hoisted(() => ({
  createCommentThread: vi.fn(
    (_uri: vscode.Uri, _range: vscode.Range, _comments: vscode.Comment[]) => ({
      dispose: vi.fn(),
      collapsibleState: undefined as vscode.CommentThreadCollapsibleState | undefined,
    }),
  ),
  env: { language: "en" },
}));

vi.mock("vscode", () => ({
  comments: { createCommentController: () => ({ createCommentThread, dispose: vi.fn() }) },
  workspace: {
    textDocuments: [
      { uri: "file:///source", version: 1 },
      { uri: "file:///other", version: 1 },
    ],
    onDidChangeTextDocument: () => ({ dispose: vi.fn() }),
    onDidCloseTextDocument: () => ({ dispose: vi.fn() }),
  },
  env,
  Uri: { parse: (uri: string) => uri },
  Range: vi.fn(class {}),
  MarkdownString: vi.fn(class {}),
  CommentMode: { Preview: 1 },
  CommentThreadCollapsibleState: { Collapsed: 0, Expanded: 1 },
}));

vi.mock("vscode-languageclient/node", () => ({}));

test.each([
  { failed: false, locale: "en", targetLanguage: "ja", name: "Translation LSP: Japanese" },
  { failed: true, locale: "en", targetLanguage: "ja", name: "Translation LSP: Japanese" },
  { failed: false, locale: "ja", targetLanguage: "ja", name: "Translation LSP: 日本語" },
  { failed: true, locale: "ja", targetLanguage: "ja", name: "Translation LSP: 日本語" },
  { failed: false, locale: "ja", targetLanguage: "qaa", name: "Translation LSP: qaa" },
])("uses $name as the author (failed=$failed)", ({ failed, locale, targetLanguage, name }) => {
  createCommentThread.mockClear();
  env.language = locale;
  const shown: Shown = {
    uri: "file:///source",
    version: 1,
    range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
    failed,
    markdown: "Result",
    text: "Result",
    actions: [],
    targetLanguage,
  };
  const threads = new TranslationThreads(vi.fn());

  try {
    threads.show(shown);
    expect(createCommentThread).toHaveBeenLastCalledWith(expect.anything(), expect.anything(), [
      expect.objectContaining({ author: { name } }),
    ]);
  } finally {
    threads.dispose();
  }
});

/** A translation of the first character of the open document. */
const shown: Shown = {
  uri: "file:///source",
  version: 1,
  range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
  failed: false,
  markdown: "Result",
  text: "Result",
  actions: [],
  targetLanguage: "ja",
};

/** The thread that the `index`th call of `createCommentThread` made. */
function made(index: number): ReturnType<typeof createCommentThread> {
  return createCommentThread.mock.results[index].value;
}

test.each([
  { kind: "translation", first: shown },
  { kind: "failure", first: { ...shown, failed: true, markdown: "Reason", text: "Reason" } },
])("showing the open $kind again closes it, and a third time opens it", ({ first }) => {
  createCommentThread.mockClear();
  const threads = new TranslationThreads(vi.fn());

  try {
    threads.show(first);
    threads.show({
      ...first,
      range: { start: { ...first.range.start }, end: { ...first.range.end } },
    });
    expect(made(0).dispose).toHaveBeenCalledOnce();
    expect(createCommentThread).toHaveBeenCalledOnce();

    threads.show(first);
    expect(createCommentThread).toHaveBeenCalledTimes(2);
  } finally {
    threads.dispose();
  }
});

test("showing a collapsed translation again opens it, and once more closes it", () => {
  createCommentThread.mockClear();
  const threads = new TranslationThreads(vi.fn());

  try {
    threads.show(shown);
    made(0).collapsibleState = vscode.CommentThreadCollapsibleState.Collapsed;
    threads.show(shown);
    expect(made(0).dispose).toHaveBeenCalledOnce();
    expect(createCommentThread).toHaveBeenCalledTimes(2);
    expect(made(1).collapsibleState).toBe(vscode.CommentThreadCollapsibleState.Expanded);

    threads.show(shown);
    expect(made(1).dispose).toHaveBeenCalledOnce();
    expect(createCommentThread).toHaveBeenCalledTimes(2);
  } finally {
    threads.dispose();
  }
});

test.each([
  { change: "document", other: { uri: "file:///other" } },
  {
    change: "end of the range",
    other: { range: { start: { line: 0, character: 0 }, end: { line: 0, character: 2 } } },
  },
  { change: "text", other: { markdown: "Retried", text: "Retried" } },
  { change: "success", first: { failed: true }, other: { failed: false } },
])("a translation that differs in its $change replaces the open one", ({ first, other }) => {
  createCommentThread.mockClear();
  const threads = new TranslationThreads(vi.fn());
  const next = { ...shown, ...other };

  try {
    threads.show({ ...shown, ...first });
    threads.show(next);
    expect(made(0).dispose).toHaveBeenCalledOnce();
    expect(createCommentThread).toHaveBeenCalledTimes(2);
    expect(createCommentThread.mock.lastCall?.[0]).toBe(next.uri);
    const { start, end } = next.range;
    expect(vi.mocked(vscode.Range).mock.lastCall).toEqual([
      start.line,
      start.character,
      end.line,
      end.character,
    ]);
    expect(vi.mocked(vscode.MarkdownString).mock.lastCall?.[0]).toBe(next.markdown);
  } finally {
    threads.dispose();
  }
});
