-- Replay ViceNet's generated UI script against a synthetic game mailbox.
local seq, text, tick, saved = 0, "", nil, ""
local calls, cards, alerts = {}, {}, {}
local a, b, card = 1, 1, 9
local function yes() return true end
local function emit(topic, msg)
    table.insert(alerts, {topic, msg})
end
local vise = {
    events = {emit=emit},
    native = {
        available=yes,
        call=function(name, _, _, title, _, body, flag, image)
            assert(name == "VISE::_PHONE_NOTIFY")
            table.insert(calls, {title, body, flag, image})
            return if image ~= 0 then a else b
        end,
    },
    gameui = {
        available=yes, status=function() return "" end,
        picture_load=function() return 12 end,
        notice=function(kind)
            table.insert(cards, kind)
            return card
        end,
    },
    storage={set=function(_, value) saved = value end},
    memory={
        read=function()
            local buf = buffer.create(4)
            buffer.writeu32(buf, 0, seq)
            return buf
        end,
        read_string=function() return text end,
    },
    on_tick=function(f) tick = f end, log=function() end,
}
local function start()
    local MAIL, SESSION = 0, "test"
-- INSERT UI
end
local function push(kind, body, seconds)
    seq += 1
    text ..= table.concat({tostring(seq),kind,"Sender",body or "Preview",seconds or "5","","avatar",""}, "\31") .. "\n"
    table.clear(alerts)
    tick(0.01)
    tick(0.01)
    assert(string.find(saved, "test|1|"..seq.."|", 1, true))
end
start()
tick(0.01)
push("sms")
assert(#calls == 1 and #alerts == 2)
local function preview(body, ms)
    local msg = alerts[1][2]
    assert(alerts[1][1] == "ifruit:notice_v1" and msg.id == "vicenet" and msg.name == "Sender")
    assert(msg.body == body and msg.duration_ms == ms)
end
preview("Preview", 5000)
assert(alerts[2][1] == "ifruit:sound_v1" and alerts[2][2].cue == "message" and not alerts[2][2].body)
a = 0
local prefix = string.rep("v", 238)
push("sms", prefix.."é not visible", "2")
assert(#calls == 3 and #alerts == 2 and calls[3][4] == 0)
preview(prefix, 4000)
assert(buffer.readstring(calls[3][2], 0, #prefix+1) == prefix.."\0")
b = 0
push("sms", nil, "2")
assert(#alerts == 1 and cards[#cards] == "card")
preview("Preview", 2000)
card = nil
push("sms")
assert(#alerts == 0)
card = 1
push("call")
assert(#alerts == 0)
b = 1
push("call")
assert(#alerts == 0)
push("card")
assert(#alerts == 0)
vise.events = nil
push("sms")
assert(#alerts == 0)
vise.events = {emit=function() error("no listener") end}
push("sms")
assert(#alerts == 0)
vise.events.emit = emit
start()
tick(0.01)
assert(#alerts == 0, "historical mailbox replay")
print("ViceNet confirmed text, picture retry, UTF-8, fallback, failure and history passed")
