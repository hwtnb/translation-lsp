class RetryExample
{
    /// <summary>
    /// Retry only if the remote service
    /// reports a temporary failure.
    /// </summary>
    void Retry()
    {
        // Retry only if the remote service
        // reports a temporary failure.
        var retryCount = 3;
    }
}

class CommentBoundaryExample
{
#if false
    // Review this message before enabling tracing.
#endif
    string Format(int count)
    {
        var message = $"""
            // This text is part of the string.
            Item count: {count /* Use decimal digits. */:D}
            """;
        return message;
    }
}
