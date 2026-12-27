-- Replay only the staged phone handler. No native, payment or world calls.
local listener, owner, confirmations, moves, requests = nil, nil, {}, {}, {}
local cues = {}
local vise = { events = {
    on = function(topic, callback)
        assert(topic == "ifruit:handset_v1")
        listener = callback
    end,
    emit = function(topic, data)
        assert(topic == "ifruit:page_v1")
        if data.navigation then
            assert(owner.open and owner.local_only and owner.revision == data.revision)
            assert(data.app == owner.app and data.target == owner.target and data.challenge == owner.challenge)
            assert(not data.action_seq and not data.scroll_seq)
            table.insert(cues, data.navigation)
        elseif data.action_seq then table.insert(confirmations, data.action_seq)
        elseif data.scroll_seq then table.insert(moves, data.scroll_seq)
        else owner = data end
    end,
} }
local function require(name)
    assert(name == "ifruit_phone")
-- INSERT SDK
end
local function core()
-- INSERT CORE
end
local Core = core()
local APP_NAME, clock, paying = "vise_trailer", 10, false
local app = {open=true, mode="phone", page=Core.main_page(1), sel=1, scroll=0, splash_until=1}
local phone = {on=23, rt=109, was=35}
local Draw = {state={backend="game"}, width=function() return 620 end}
local game_menu = {press={}, held={}}
local physical, entity, target = nil, 23, 109
local function phone_api() return true end
local function phone_entity() return entity end
local function call() return true, target end
local function stick_move() return if physical == "stick" then -1 else 0 end
local function key(code) return physical == code end
local function pad(button) return button == physical end
local function list_signals() return {false,false,false,false} end
local function act(row) table.insert(requests, row) end
local function close_app() phone.cancel() app.open = false end
-- INSERT HANDLER
local seq, challenge = 0, 0
local function paint()
    local frame = phone.beginLayout()
    if frame then
        frame.visible = #app.page.rows
        for i in ipairs(app.page.rows) do
            table.insert(frame.boxes, {x=30,y=i*100,w=560,h=90,kind="accept",index=i})
        end
    end
    phone.finishLayout(frame)
end
local function sync()
    paint()
    app_input()
    challenge += 1
    listener({kind="probe", target=109, challenge=challenge})
    app_input()
    assert(owner and owner.open and owner.challenge == challenge and owner.swipe_rows)
end
local function press(kind, y)
    seq += 1
    listener({app=APP_NAME, target=109, challenge=challenge, revision=owner.revision,
        kind=kind, x=0.5, y=(y or 0)/1080, seq=seq, rows=4})
    app_input()
end
sync()
press("tap", 195)
assert(owner.open and #requests == 0 and #confirmations == 0)
press("tap", 240)
assert(#requests == 1 and requests[1] == app.page.rows[2] and not owner.open)
assert(owner.action_receipts and #confirmations == 1 and confirmations[1] == seq,
    "a dispatched row confirms once even if the menu stays unchanged")
sync()
press("up")
assert(app.sel == 1 and #confirmations == 2 and confirmations[2] == seq)
sync()
press("scroll")
assert(app.sel == #app.page.rows and #moves == 1 and moves[1] == seq and #confirmations == 2)
assert(#cues == 0)
sync()
physical = "A"
press("back")
physical = nil
assert(#requests == 2 and app.open and not owner.open and #confirmations == 2)
assert(#cues == 1 and cues[1] == "back", "Close row")
sync()
entity = 24
press("accept")
entity = 23
assert(#requests == 2 and not owner.open)
sync()
target = 35
press("accept")
target = 109
assert(#requests == 2 and not owner.open)
for _, mode in {"world", "paying", "trader", "overlay", "held", "changed"} do
    sync()
    if mode == "world" then app.mode = "list"
    elseif mode == "paying" then paying = true
    elseif mode == "trader" then app.trader = true
    elseif mode == "overlay" then Draw.state.backend = "overlay"
    elseif mode == "held" then game_menu.held[2] = true
    else app.page = Core.main_page(0) end
    press("accept")
    if mode == "held" then assert(owner.local_only) else assert(not owner.open, mode) end
    assert(#requests == 2 and #confirmations == 2 and #cues == 1, mode)
    app.mode, paying, app.trader, Draw.state.backend, game_menu.held[2] = "phone", false, false, "game", false
end
-- Physical actions still work in world menus and after display theft,
-- but neither is an Android phone action.
for _, mode in {"world", "lost", "stale"} do
    sync()
    if mode == "world" then app.mode = "list"
    elseif mode == "lost" then target = 36
    else app.page = Core.main_page(0) end
    local prior = app.sel
    physical = "DPAD_UP"
    app_input()
    physical, app.mode, target = nil, "phone", 109
    assert(app.sel ~= prior and #cues == 1 and not owner.open, mode)
end
app.page, app.sel = {rows={}}, 1
sync()
press("down")
press("accept")
assert(#requests == 2 and #confirmations == 2 and app.open)
physical = "A"
app_input()
physical = nil
assert(#cues == 1 and #requests == 2)
app.page, app.sel = Core.main_page(1), 1
sync()
physical = 0x28
press("accept")
assert(app.sel == 2 and owner.local_only and #requests == 2 and #confirmations == 2)
paint()
physical = "stick"
app_input()
assert(app.sel == 1 and owner.local_only and table.concat(cues, ",") == "back,move,move")
paint()
physical = nil
game_menu.held[1] = true
app_input()
assert(owner.local_only and #cues == 3)
game_menu.held[1] = false
app_input()
assert(owner.open and not owner.local_only and #requests == 2)
game_menu.press[3] = true
app_input()
game_menu.press[3] = false
assert(#requests == 3 and cues[4] == "select" and not owner.open)
app.page = Core.shop_page(Core.CATALOG, true, 1)
sync()
physical = "B"
app_input()
physical = nil
assert(#requests == 4 and table.concat(cues, ",") == "back,move,move,select,back")
app.sel = #app.page.rows
sync()
physical = 0x0D
app_input()
physical = nil
assert(requests[5] == app.page.rows[app.sel] and cues[6] == "back", "painted return row")
app.page, app.sel = Core.main_page(1), 1
sync()
press("back")
assert(not app.open and not owner.open and #confirmations == 3 and confirmations[3] == seq)
print("Trailer Hoes local cues, real list input, silent misses, physical priority and world isolation passed")
