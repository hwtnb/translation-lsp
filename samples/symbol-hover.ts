// Retry only if the remote service
// reports a temporary failure.
const limit = retryLimit(2);

/**
 * Returns how often a **request** is sent again.
 *
 * See {@link https://example.com/retry the guide}, or use {@link withoutDescription} instead.
 *
 * @param failures The failures so far.
 * @example
 * ```ts
 * retryLimit(2); // 3
 * ```
 */
export function retryLimit(failures: number): number {
  return failures + 1;
}

export function withoutDescription(left: number, right: number): number {
  return left + right;
}

/** A request that waits to be sent. */
export interface Waiting {
  /** The address that the request is sent to. */
  url: string;
}

const waiting: Waiting = { url: "https://example.com/data" };
console.log(limit, waiting.url, withoutDescription(1, 2));
