-- Disposable VISE profile with a copied save only. Open iFruit and leave the
-- native screen up. Cancel the first attempt while dialing. Let the second
-- connect, end the call on Android and put iFruit away.
-- Answer and end the incoming call on standby. No simulated game buttons.
local contact = assert(require("phone_comms").contact({
    id = "ifruit_outgoing_test", name = "Marina", callable = true,
}))
local stage, elapsed = 1, 0
local function mark(event)
    vise.log("iFruit call test " .. event)
end
local function request()
    local outgoing = stage < 6
    local label = if outgoing then "outgoing" else "incoming"
    local opts = {
        connect_ms = if stage == 2 then 30000 else 6500, timeout_ms = 45000, missed_text = false,
        on_answer = function() mark(label .. " answered") end,
        on_hangup = function(_, reason)
            mark(label .. " ended " .. tostring(reason))
            stage, elapsed = stage + 1, 0
        end,
    }
    local ok
    if outgoing then ok = contact:start_call(opts) else ok = contact:call_incoming(opts) end
    mark(label .. (if ok then " requested" else " refused"))
    if not ok then stage = 7 end
end
vise.on_tick(function(dt)
    if stage ~= 1 and stage ~= 3 and stage ~= 5 then return end
    if vise.gameui.phone.is_open() ~= (stage < 5) then elapsed = 0 return end
    elapsed += math.clamp(dt, 0, 0.25)
    if elapsed < 5 then return end
    stage += 1
    request()
end)
