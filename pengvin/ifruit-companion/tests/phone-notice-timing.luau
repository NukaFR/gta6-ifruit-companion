-- Disposable VISE profile only. Wait for both messages to expire before
-- stowing the live phone. The test repeats once on standby.
local contact = assert(require("phone_comms").contact({
    id = "ifruit_timing_test",
    name = "Marina",
    textable = true,
    callable = false,
}))
local live, elapsed, sent = true, 0, 0
vise.on_tick(function(dt)
    local open = vise.gameui.phone.is_open()
    if live and sent == 2 and not open then
        live, elapsed, sent = false, 0, 0
    end
    if open ~= live or sent == 2 then return end
    elapsed += math.clamp(dt, 0, 0.25)
    if elapsed < 6 then return end
    elapsed, sent = 0, sent + 1
    vise.log("Notice timing " .. (if live then "live" else "standby") .. " " .. sent)
    if sent == 1 then
        assert(contact:notify("Meet me at the pier.", {seconds=2, vibrate=false}))
    else
        assert(contact:send_text("The last boat leaves at sunset.", {seconds=8, vibrate=false}))
    end
end)
