// Retry only if the remote service
// reports a temporary failure.
const retry_count = 3;

/// Returns the delay before the next attempt.
fn delay(attempt: u32) u32 {
    const note =
        \\// This text is part of a string.
    ;
    _ = note;
    return attempt * 2;
}
