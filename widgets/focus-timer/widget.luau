-- Focus timer: a countdown ring you control by clicking it on the desktop.
-- While running it redraws once a second; paused or finished, it doesn't
-- redraw at all until you hover or click.

local total = math.floor(settings.minutes) * 60
local remaining = total -- seconds left when last paused
local started = nil     -- time.unix when started, while running

local function left()
    if started then
        return math.max(0, remaining - (time.unix - started))
    end
    return remaining
end

function click(x, y)
    local now = left()
    if now <= 0 then
        remaining, started = total, nil -- finished: reset
    elseif started then
        remaining, started = now, nil -- pause
    else
        started = time.unix -- start
    end
end

function draw(g)
    local w, h = widget.width, widget.height
    local s = math.min(w, h)
    local cx, cy = w / 2, h / 2
    local r = s / 2 - s * 0.07
    local secs = left()
    if secs <= 0 and started then
        remaining, started = 0, nil
    end

    g.circle(cx, cy, s / 2, settings.card)
    g.circle(cx, cy, r, settings.track, { stroke = s * 0.05 })
    local frac = secs / total
    if frac > 0 then
        -- The ring shrinks clockwise from 12 o'clock.
        local pts, n = {}, math.max(2, math.ceil(96 * frac))
        for i = 0, n do
            local a = math.rad(-90 + 360 * frac * i / n)
            table.insert(pts, cx + math.cos(a) * r)
            table.insert(pts, cy + math.sin(a) * r)
        end
        g.path(pts, settings.ring, { stroke = s * 0.05 })
    end

    local whole = math.ceil(secs)
    g.text(string.format("%02d:%02d", whole // 60, whole % 60), 0, cy - s * 0.2, w, s * 0.3, settings.text,
        { align = "center", weight = 600 })
    local label = if secs <= 0 then "Done! Click to reset"
        elseif started then "Focus"
        elseif secs < total then "Paused"
        else "Click to start"
    g.text(label, 0, cy + s * 0.1, w, s * 0.12, fade(settings.text, if mouse.hover then 1 else 0.65), { align = "center" })

    if started then
        -- Redraw right when the shown second changes.
        return (secs - math.floor(secs)) * 1000 + 5
    end
    return nil
end
