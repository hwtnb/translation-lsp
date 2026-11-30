-- Retry only if the remote service
-- reports a temporary failure.
local retry_count = 3

--[[
  Wait before the next attempt, as in this example.

      wait(retry_count)
]]

--- Returns the delay before the next attempt.
---@param attempt integer
local function delay(attempt)
  local note = [[
    -- This text is part of a string.
  ]]
  return attempt * 2, note
end
