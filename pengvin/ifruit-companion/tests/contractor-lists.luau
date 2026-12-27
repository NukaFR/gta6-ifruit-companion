-- Replay the actual private list helpers with simulated pad and vehicle input.
local pad, held, receipts, scrolls = nil, nil, 0, 0
local vise = {
    joaat = function(name) return name end,
    native = {
        available = function() return true end,
        call = function(name, _, _, key)
            if name == "PAD::IS_CONTROL_PRESSED" then return pad == key end
            if name == "HUD::_CREATE_LOCALIZED_TEXT" then return "label" end
        end,
    },
}
local function stock()
-- INSERT LIST
end
local function driving()
    local function require(name)
        assert(name == "contractor_link")
        return {down=function(key) return held == key end, hold=function() end}
    end
-- INSERT CAR
end
local menu = driving().wrap(stock())
local moves = 0
local function moved() moves += 1 end
local function press(kind, row)
    local event, index = menu.update({
        kind=kind, row=row, rows=1,
        confirm=function() receipts += 1 end,
        scrolled=function() scrolls += 1 end,
    }, moved)
    return event, index
end
for _, car in {false, true} do
    menu.driving(car)
    receipts, scrolls, moves = 0, 0, 0
    local rows = {11, {text=12, enabled=false}, 13}
    assert(menu.open(rows))
    assert(press("accept", 2) == "blocked" and receipts == 0)
    assert(press("accept", 5) == nil and receipts == 0)
    assert(press("down") == nil and menu.highlighted() == 3)
    assert(receipts == 1, "missing confirmation for movement")
    assert(press("scroll") == nil and scrolls == 0)
    assert(press("up") == nil and menu.highlighted() == 2)
    assert(press("scroll") == nil and menu.highlighted() == 3 and scrolls == 1)
    assert(receipts == 2, "scroll must use only its own receipt")
    local event, index = press("accept", 1)
    assert(event == "picked" and index == 1 and receipts == 3)
    assert(not menu.is_open() and press("back") == nil and receipts == 3)
    assert(menu.open({11}))
    assert(press("up") == nil and receipts == 3, "single-row wrap clicked")
    pad, held = "INPUT_GAME_MENU_DOWN", 0x28
    menu.update(nil, moved)
    assert(moves == 0, "remote or single-row movement clicked")
    pad, held = nil, nil
    menu.update(nil, moved)
    assert(press("back") == "back" and receipts == 4)
    assert(menu.open(rows))
    pad, held = "INPUT_GAME_MENU_DOWN", 0x28
    assert(press("accept", 3) == nil and menu.highlighted() == 2)
    assert(receipts == 4 and moves == 1, "physical movement confirmed a tap or missed its click")
    pad, held = nil, nil
    menu.update(nil, moved)
    pad, held = "INPUT_GAME_MENU_UP", 0x26
    menu.update(nil, moved)
    assert(moves == 2 and menu.highlighted() == 1)
    pad, held = "INPUT_GAME_MENU_ACCEPT", 0x0D
    event, index = press("accept", 3)
    assert(event == "picked" and index == 1 and receipts == 4, "physical press acknowledged a remote tap")
    pad, held = nil, nil
end
print("Contractor on-foot and in-car navigation sounds, blocked items and physical priority passed")
