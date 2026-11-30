// The translation of what other extensions show in Hover. Nothing here uses
// the VS Code API, so the tests run it without VS Code.

import type { Cancellation } from "./choice";

/** The request whether the Hover at a place may be translated. */
export const PREPARE_HOVER = "translation-lsp/prepareHover";
/** The request for the translation of what other extensions show in Hover. */
export const TRANSLATE_HOVER = "translation-lsp/translateHover";

/** How long a Hover waits before it asks, so that a name passed over asks nothing. */
export const SETTLE_MS = 150;
/** How long a Hover waits for what the other extensions show. */
export const COLLECT_MS = 2000;
/** The most contents that a Hover translates, and the most bytes in them. */
export const MAX_CONTENTS = 16;
export const MAX_BYTES = 256 * 1024;

/** One Hover that VS Code asks this extension for. */
export interface HoverRequest<H> {
  /** The place, which tells a Hover asked for while others are collected. */
  place: string;
  canceled: Cancellation;
  /** What this extension shows at the place without the others. */
  next(): Promise<H | null | undefined>;
  /** Whether the document may show translations of what others show. */
  isEligible(): boolean;
  /** The connection to a server that translates Hovers, if there is one. */
  getConnection(): unknown;
  /** The version of the document, or `undefined` once it is closed. */
  getVersion(): number | undefined;
  /** Asks the server whether the Hover may be translated. */
  prepare(version: number): Promise<boolean>;
  /** Asks every extension, this one included, what it shows at the place. */
  collect(): PromiseLike<unknown>;
  /** Asks the server for the Hover that translates `contents`. */
  translate(version: number, contents: string[]): Promise<H | undefined>;
}

/**
 * The Hovers that collect what other extensions show. VS Code collects from
 * this extension too, and tells neither who asks nor for what, so a Hover at a
 * place where one collects shows nothing: one that the user asks for at that
 * moment shows none either, and a place stays so until every extension has
 * answered there.
 */
export class SymbolHovers {
  /** How many collections are in progress at each place. */
  private readonly collecting = new Map<string, number>();

  /** What this extension shows for `request`, or the translation of what the others show. */
  async provide<H>(request: HoverRequest<H>): Promise<H | undefined> {
    if (this.collecting.has(request.place)) {
      return undefined;
    }

    const own = await request.next();
    if (request.canceled.isCancellationRequested) {
      return undefined;
    }
    if (own) {
      return own;
    }

    try {
      return await this.translate(request);
    } catch {
      // Hover shows nothing, whatever failed.
      return undefined;
    }
  }

  private async translate<H>(request: HoverRequest<H>): Promise<H | undefined> {
    const { canceled } = request;
    const connection = request.getConnection();
    const version = request.getVersion();
    if (connection === undefined || version === undefined || !request.isEligible()) {
      return undefined;
    }
    await settleWithin(new Promise<never>(() => {}), SETTLE_MS, canceled);
    const isCurrent = () =>
      !canceled.isCancellationRequested &&
      request.getConnection() === connection &&
      request.getVersion() === version;
    if (!isCurrent() || !(await request.prepare(version))) {
      return undefined;
    }

    if (!isCurrent() || this.collecting.has(request.place)) {
      return undefined;
    }
    const hovers = await settleWithin(this.collect(request), COLLECT_MS, canceled);
    const contents = readContents(hovers);
    if (!isCurrent() || !fits(contents)) {
      return undefined;
    }
    const hover = await request.translate(version, contents);
    return isCurrent() ? hover : undefined;
  }

  /** Collects what the extensions show, with the place marked until they have all answered. */
  private async collect<H>(request: HoverRequest<H>): Promise<unknown> {
    const { place } = request;
    this.collecting.set(place, (this.collecting.get(place) ?? 0) + 1);
    try {
      return await request.collect();
    } finally {
      const left = (this.collecting.get(place) ?? 1) - 1;
      if (left > 0) {
        this.collecting.set(place, left);
      } else {
        this.collecting.delete(place);
      }
    }
  }
}

/**
 * What `promise` gives, or `undefined` once `milliseconds` passed or
 * `canceled` tells so. What it gives later is dropped.
 */
function settleWithin<T>(
  promise: Promise<T>,
  milliseconds: number,
  canceled: Cancellation,
): Promise<T | undefined> {
  return new Promise((resolve, reject) => {
    const end = () => {
      clearTimeout(timer);
      subscription.dispose();
    };
    const give = (value: T | undefined) => {
      end();
      resolve(value);
    };
    const timer = setTimeout(() => give(undefined), milliseconds);
    const subscription = canceled.onCancellationRequested(() => give(undefined));
    promise.then(give, (error: unknown) => {
      end();
      reject(error instanceof Error ? error : new Error(String(error)));
    });
  });
}

/** The Markdown of the contents of `hovers`, in order, without the empty ones. */
export function readContents(hovers: unknown): string[] {
  if (!Array.isArray(hovers)) {
    return [];
  }
  return hovers
    .flatMap((hover: { contents?: unknown } | null) => hover?.contents ?? [])
    .map(readContent)
    .filter((content) => content.trim() !== "");
}

/** The Markdown of a content, which can be text, Markdown, or code with its language. */
function readContent(content: unknown): string {
  if (typeof content === "string") {
    return content;
  }
  const { value, language } = (content ?? {}) as { value?: unknown; language?: unknown };
  if (typeof value !== "string") {
    return "";
  }
  return typeof language === "string" ? `\`\`\`${language}\n${value}\n\`\`\`` : value;
}

function fits(contents: string[]): boolean {
  const bytes = contents.reduce((sum, content) => sum + Buffer.byteLength(content), 0);
  return contents.length > 0 && contents.length <= MAX_CONTENTS && bytes <= MAX_BYTES;
}

/** Whether the server that gave `capabilities` translates Hovers. */
export function translatesHovers(capabilities: unknown): boolean {
  const { experimental } = (capabilities ?? {}) as {
    experimental?: { translationLsp?: { translateHover?: unknown } | null } | null;
  };
  return experimental?.translationLsp?.translateHover === true;
}
