-- Installed-source test. Stub the external host and vehicle. Never modify the
-- car or the installed script. The module and controller run their real logic.
local listen, owner
local commands, receipts = {}, {}
local busy, pad, sounds = false, nil, {}
local held, panel, shown, fail = nil, false, 35, false
local function yes() return true end
local function noop() end
local function call(name)
    if name == "PLAYER::PLAYER_PED_ID" then return "driver" end
    if name == "ENTITY::_GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND" then return "handset" end
    if name == "MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED" or name == "ENTITY::GET_ENTITY_MODEL" then return 53 end
    if name == "ENTITY::DOES_ENTITY_EXIST" then return true end
    if name == "0x1C97BB4B57671734" then return 99 end
    if name == "0x05DB53CE80F94EE6" then return shown end
    if name == "0x92C93F43E72CA7D7" then return 1 end
end
local vise = {
    joaat = function() return 10 end,
    log = function(s)
        if string.find(s, "drawing the app failed", 1, true) and not fail then error(s) end
    end,
    native = {available=yes, handle_valid=yes, call=call},
    gameui = {available=yes, phone={is_open=yes}},
    input = {pad_connected=yes, pad_is_down=function(k) return k==pad end, is_key_down=function(k) return k == held end},
    events = {
        on = function(name, f) assert(name == "ifruit:handset_v1") listen = f end,
        emit = function(name, value)
            assert(name == "ifruit:page_v1")
            if value.navigation then
                assert(owner.open and owner.local_only and value.challenge==77 and value.target==99
                    and value.app=="vi_stance" and value.revision==owner.revision)
                table.insert(sounds,value.navigation)
            elseif value.action_seq then table.insert(receipts,value.action_seq)
            else owner = value end
        end,
    },
}
local draw = setmetatable({
    state={backend="game"}, width=function() return 618 end,
    text=function() assert(not fail) return 22, 16 end,
}, {__index=function() return noop end})
local function sdk()
-- INSERT SDK
end
local function require(name)
    if name == "ifruit_phone" then return sdk() end
    if name == "ui_kit_draw" then return draw end
    return nil
end
local function controller()
-- INSERT SCRIPT
end
local app = controller()
local data = buffer.create(512)
buffer.writeu32(data, 4, app.MAGIC)
buffer.writeu32(data, 8, app.PROTOCOL)
buffer.writeu32(data, 12, 7)
buffer.writestring(data, 52, "session")
local phone = app.new({
    session="session", read=function() return data end,
    queue=function(key)
        if busy then return false end
        table.insert(commands,key)
        return true
    end,
    panel_visible=function() return panel end,
})
phone.open_app()
local function tick() phone.tick(0.05) end
local seq = 0
local function probe()
    tick()
    listen({kind="probe",target=99,challenge=77})
    tick()
    assert(owner and owner.open)
end
local function send(x,y,duration,kind)
    seq += 1
    listen({app=owner.app,revision=owner.revision,challenge=77,target=99,
            seq=seq,kind=kind or "tap",x=x/618,y=y/1080,held_ms=duration})
    tick()
end
for i=1,24 do tick() end
probe()
send(309,490)
assert(#commands==1 and commands[1]=="air_apply_2")
assert(owner.action_receipts and #receipts==1 and receipts[1]==seq, "preset confirmation")
probe()
busy=true
send(309,640)
assert(#commands==1 and #receipts==1, "rejected queue still clicked")
busy=false
probe()
send(500,490,950)
assert(#commands==2 and commands[2]=="air_save_3")
assert(#receipts==2 and receipts[2]==seq)
probe()
send(309,640)
assert(#commands==3 and commands[3]=="front_height_up")
probe()
send(45,640)
assert(#commands==3 and #receipts==3) -- label, outside the key
send(309,640,1000)
assert(#commands==3 and #receipts==3, "holds are only for presets")
send(309,800)
assert(phone.app.part==2 and #receipts==4 and receipts[4]==seq)
probe()
send(309,640)
assert(commands[4]=="front_camber_up")
assert(#receipts==5 and receipts[5]==seq)
probe()
send(309,640)
assert(commands[5]=="front_camber_up" and #receipts==6 and receipts[6]==seq, "repeated hit without redraw")
probe()
send(309,640,nil,"up")
assert(#receipts==7 and receipts[7]==seq)
probe()
send(309,640,nil,"left")
assert(#receipts==7, "already at first preset")
probe()
buffer.writeu32(data,44,11) -- same plate and different vehicle
send(309,490,1050)
assert(#commands==5 and #receipts==7)
probe()
held=0x28
send(309,490,1050)
assert(#commands==5 and #receipts==7 and owner.local_only and #sounds==1 and sounds[1]=="move",
    "physical down must replace a competing remote hold")
held=nil
tick()
probe()
shown=78
send(309,490,1050)
assert(#commands==5 and #receipts==7 and not owner.open)
shown=35
probe()
shown=99
tick()
shown=35 -- the display reverted after a confirmed attachment
send(309,490,1050)
assert(#commands==5 and #receipts==7 and not owner.open)
shown=99
probe()
fail=true
tick()
assert(not owner.open)
fail=false
tick() -- first good paint restores the layout before the next probe
probe()
panel=true
held=0x26
send(309,490,1050)
held=nil
assert(#sounds==1,"F6 panel sound escaped")
assert(#commands==5 and #receipts==7 and not owner.open and not phone.app.open)
panel=false
buffer.writeu32(data,12,1) -- online, no vehicle selected
phone.open_app()
for i=1,24 do tick() end
probe()
send(309,640)
assert(#commands==5 and #receipts==7, "no vehicle")
probe()
held=0x0D
tick()
held=nil
tick()
assert(#sounds==1 and #commands==5,"physical button with no vehicle")
probe()
send(309,800)
assert(#receipts==8 and receipts[8]==seq, "local badge still usable")
probe()
send(309,800,nil,"right")
assert(#receipts==9 and receipts[9]==seq, "direction on badge")
probe()
send(309,800,nil,"back")
assert(#receipts==10 and receipts[10]==seq and not owner.open and not phone.app.open)
-- A press starts a preset hold. Only the accepted release or save can click.
table.clear(sounds)
buffer.writeu32(data,12,7)
phone.app.sel.home={1,1}
phone.open_app()
for i=1,24 do tick() end
probe()
local function press(key,button,n)
    held,pad=key,button
    for i=1,n or 1 do tick() end
    held,pad=nil,nil
    tick()
    probe()
end
press(0x25)
assert(#sounds==0,"already at first preset")
press(nil,"DPAD_RIGHT")
assert(table.concat(sounds,",")=="move")
busy=true
press(0x0D)
assert(#commands==5 and #sounds==1,"busy preset")
busy=false
press(0x0D)
assert(commands[6]=="air_apply_2" and #sounds==2)
press(nil,"A",20)
assert(#commands==7 and commands[7]=="air_save_2" and #sounds==3)
press(0x28)
press(0x0D)
assert(#commands==8 and table.concat(sounds,",")=="move,select,select,move,select")
local start=#commands
press(0x0D,nil,15)
assert(#commands>start+1 and #commands-start==#sounds-5,"repeat ticks must follow accepted commands")
local count=#sounds
pad="B"
tick()
assert(not phone.app.open and not owner.open and #sounds==count+1 and sounds[#sounds]=="back")
assert(#receipts==10,"physical feedback acknowledged a remote action")
print("VI-Stance tap, hold, controls, vehicle change, key, display, draw failure and panel passed")
