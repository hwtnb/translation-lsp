# Retry only if the remote service
# reports a temporary failure.
FROM scratch
ENV retry_count=3
RUN <<NOTE
# This text is part of a here-document.
NOTE
# Wait this long before the next attempt.
ENV delay=2
