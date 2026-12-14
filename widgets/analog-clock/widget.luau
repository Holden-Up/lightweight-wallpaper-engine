-- Analog clock: a round face with hands. Redraws once a second (or once a
-- minute without the second hand), so it costs nothing in between.

local w, h = widget.width, widget.height
local size = math.min(w, h)
local cx, cy = w / 2, h / 2
local r = size / 2 - 2

-- Point at `deg` degrees clockwise from 12 o'clock, `dist` from the centre.
local function at(deg, dist)
    local a = math.rad(deg)
    return cx + math.sin(a) * dist, cy - math.cos(a) * dist
end

local function hand(g, deg, length, width, color)
    local x1, y1 = at(deg + 180, length * 0.15) -- a short tail behind the centre
    local x2, y2 = at(deg, length)
    g.line(x1, y1, x2, y2, color, width)
end

function draw(g)
    g.circle(cx, cy, r, settings.face)
    for i = 0, 59 do
        local major = i % 5 == 0
        if major or settings.minute_marks then
            local x1, y1 = at(i * 6, r * (major and 0.84 or 0.9))
            local x2, y2 = at(i * 6, r * 0.95)
            g.line(x1, y1, x2, y2, settings.ticks, size * (major and 0.018 or 0.007))
        end
    end
    if settings.numbers then
        local box = size * 0.14
        for n = 1, 12 do
            local x, y = at(n * 30, r * 0.68)
            g.text(tostring(n), x - box / 2, y - box / 2, box, box, settings.ticks, { align = "center", size = size * 0.085 })
        end
    end

    local t = time
    local minutes = t.minute + t.second / 60
    local hours = t.hour % 12 + minutes / 60
    hand(g, hours * 30, r * 0.5, size * 0.035, settings.hands)
    hand(g, minutes * 6, r * 0.76, size * 0.024, settings.hands)
    if settings.seconds then
        hand(g, t.second * 6, r * 0.86, size * 0.01, settings.accent)
    end
    g.circle(cx, cy, size * 0.028, settings.seconds and settings.accent or settings.hands)

    -- Ask to be redrawn when the next hand position is due.
    if settings.seconds then
        return 1000 - t.millis
    end
    return (60 - t.second) * 1000 - t.millis
end
