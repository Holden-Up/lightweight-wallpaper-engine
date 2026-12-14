-- Audio orb: bars around a circle, driven by the audio spectrum.
-- Audio widgets are drawn every frame while sound plays, and stop when it's quiet.

local n = math.floor(settings.bars)
local levels = table.create(n, 0) -- smoothed bar heights, kept between frames

function draw(g)
    local w, h = widget.width, widget.height
    local s = math.min(w, h)
    local cx, cy = w / 2, h / 2
    local inner = s * 0.27
    local bands = audio.bands
    local k = settings.smoothing

    for i = 1, n do
        -- Mirror the spectrum so the ring is symmetric (bass at the top).
        local half = n / 2
        local j = if i <= half then i else n - i + 1
        local v = 0
        if #bands > 0 then
            v = bands[math.min(#bands, math.floor((j - 1) / half * #bands * 0.7) + 1)]
        end
        v = math.clamp(v * settings.gain, 0, 1)
        levels[i] = levels[i] * k + v * (1 - k)

        local a = math.rad((i - 0.5) / n * 360)
        local sin, cos = math.sin(a), math.cos(a)
        local len = s * 0.02 + levels[i] * s * 0.2
        g.line(cx + sin * inner, cy - cos * inner, cx + sin * (inner + len), cy - cos * (inner + len),
            mix(settings.color, settings.color2, levels[i]), s * 0.014)
    end

    g.circle(cx, cy, inner * (0.88 + audio.level * 0.25), fade(settings.color, 0.18))
    if settings.show_title and media then
        g.text(media.title, cx - inner * 0.8, cy - inner * 0.3, inner * 1.6, inner * 0.36, "#ffffff",
            { align = "center", weight = 600 })
        g.text(media.artist, cx - inner * 0.8, cy + inner * 0.05, inner * 1.6, inner * 0.28, "#ffffffb0",
            { align = "center" })
    end
end
