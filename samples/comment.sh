# Retry only if the remote service
# reports a temporary failure.
retry_count=3

cat <<NOTE
# This text is part of a here-document.
NOTE
delay=$((retry_count * 2)) # Wait this long before the next attempt.
