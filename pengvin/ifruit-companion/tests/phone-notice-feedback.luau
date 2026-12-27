-- Disposable VISE profile only. Keep Android connected on the live
-- home screen for all three messages, then stow and wait for the repeat.
local contact = assert(require("phone_comms").contact({
    id = "ifruit_feedback_test",
    name = "Marina",
    textable = true,
    callable = false,
}))
local live, elapsed, sent = true, 0, 0
vise.on_tick(function(dt)
    local open = vise.gameui.phone.is_open()
    if live and sent == 3 and not open then
        live, elapsed, sent = false, 0, 0
    end
    if open ~= live or sent == 3 then return end
    elapsed += math.clamp(dt, 0, 0.25)
    if elapsed < 6 then return end
    elapsed, sent = 0, sent + 1
    vise.log("Notice feedback " .. (if live then "live" else "standby") .. " " .. sent)
    if sent == 1 then
        assert(contact:notify("Quiet at the marina.", {sound=false, vibrate=false}))
    elseif sent == 2 then
        assert(contact:send_text("Meet me at the pier.", {vibrate=false}))
    else
        assert(contact:notify("The boat is here."))
    end
end)
