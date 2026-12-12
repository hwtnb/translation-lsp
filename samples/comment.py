def retry():
    """Retry only if the remote service
    reports a temporary failure.
    """
    # Retry only if the remote service
    # reports a temporary failure.
    pass


def retry_immediately(): "Retry without waiting."; return retry()


class RetryPolicy:
    ("Wait before retrying "  # Already covered by the docstring.
     "a request.")  # Keep this separate comment.


def describe_retry(retry_options, width):
    text = f"Policy: {
        retry_options["name"]  # Use the display name.
    !r:{width}} {{# Literal text}}"
    template = t"Policy: {
        retry_options["name"]  # Use the display name in the template.
    }"
    return text, template


def pending_request():
    # A request that waits to be sent.
    request = "GET /"
    address = "localhost"  # The address that the request is sent to.
    return request, address
