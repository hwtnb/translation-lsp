# Retry only if the remote service
# reports a temporary failure.
$retry_count = 3

<#
  Wait this long before the next attempt.
#>
$delay = 2
$note = @"
# This text is part of a string.
"@
