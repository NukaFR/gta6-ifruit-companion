-- Replay Help Me's installed play() with local stand-ins for VISE.
local DIR, OPT = "helpme/", {volume = 0.30}
local started, stopped, fallback, sent = {}, {}, {}, {}
local result = 1
local function play_at(file, x, y, z, options)
    table.insert(started, {file, x, y, z, options})
    if result == "error" then error("audio unavailable") end
    return result
end
local audio = {
    play_at = play_at,
    play = function(file) table.insert(fallback, file) return true end,
    stop = function(id) table.insert(stopped, id) end,
}
local events = {emit = function(topic, payload)
    table.insert(sent, {topic, payload})
end}
local vise = {audio = audio, events = events}
-- INSERT PLAY

for i, name in {"ring", "pickup", "hangup"} do
    result = i
    play(name)
    assert(last_sound == i and #started == i and #stopped == i - 1)
    if i > 1 then assert(stopped[i - 1] == i - 1) end
    local call = started[i]
    assert(call[1] == DIR .. name .. ".opus" and call[2] == 0 and call[3] == 0 and call[4] == 0)
    assert(call[5].volume == OPT.volume and call[5].near == 10 and call[5].far == 20)
    assert(#sent == i and sent[i][1] == "ifruit:sound_v1")
    assert(sent[i][2].cue == (if name == "ring" then "ringback" else name))
    for key in sent[i][2] do assert(key == "cue") end
end

-- A successful voice line carries a fixed identifier and the local gain.
for _, name in {"answer", "bye", "busy", "police", "ems", "fire", "tow"} do
    result += 1
    local count = #sent
    play(name)
    assert(last_sound == result and #started == result)
    local event = sent[#sent]
    assert(event[1] == "ifruit:help_v1" and event[2].line == name)
    assert(event[2].id == result and event[2].volume == 30)
    if count > 3 then
        local cancel = sent[#sent - 1][2]
        assert(#sent == count + 2 and cancel.line == "stop" and cancel.id == result - 1)
    end
end
result += 1
play("other")
assert(sent[#sent][2].line == "stop" and sent[#sent][2].id == result - 1)
local count = #sent
for _, name in {"ringback", "answer.opus", "../police", "stop"} do
    result += 1
    play(name)
    assert(last_sound == result and #started == result and #sent == count)
end
OPT.volume = 0
play("pickup")
assert(last_sound == nil and #started == result and #stopped == result and #sent == count)
OPT.volume = 0.5
result = nil
play("ring")
assert(last_sound == nil and #sent == count)
for _, invalid in {"error", false, "1", 0, -1, 1.5, 2^32} do
    result = invalid
    play("hangup")
    assert(#sent == count and #fallback == 0)
end

audio.play_at = nil
play("ring")
assert(#fallback == 1 and fallback[1] == "helpme/ring.opus" and #sent == count)
vise.audio = nil
play("pickup")
assert(#sent == count and #fallback == 1)

-- An unavailable or failing bus must leave the mod's own playback intact.
vise.audio, audio.play_at = audio, play_at
vise.events, result = nil, 41
play("pickup")
assert(last_sound == 41)
vise.events, result = {emit = function() error("bus offline") end}, 42
play("hangup")
assert(last_sound == 42 and stopped[#stopped] == 41 and #sent == count)
print("Help Me call cues, operator prompts, mute, failures and fallback passed")
