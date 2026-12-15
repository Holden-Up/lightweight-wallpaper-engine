//! Engine side of Now Playing and the visualizer: reacting to media changes,
//! starting/stopping audio capture, and the animation timer.

use super::*;

impl App {

    pub(super) fn on_media_changed(&mut self) {
        let before = self.media_state.pick("", Instant::now()).map(|t| (t.app_id.clone(), t.title.clone(), t.playing));
        let Some(media) = &self.media else { return };
        self.media_state = media.snapshot();
        let after = self.media_state.pick("", Instant::now());
        if before != after.map(|t| (t.app_id.clone(), t.title.clone(), t.playing)) {
            match after {
                Some(t) => log!(
                    "now playing: {:?} by {:?} in {}{} ({})",
                    t.title,
                    t.artist,
                    t.app.name,
                    if t.app.browser { " (browser)" } else { "" },
                    if t.playing { "playing" } else { "paused" }
                ),
                None => log!("now playing: nothing"),
            }
        }
        self.update_art_colors();
        // Now Playing widgets show it, album-art visualizers colour by it.
        let now = Instant::now();
        for s in &mut self.surfaces {
            if s.content.as_ref().is_some_and(|c| c.has_now_playing()) {
                s.next_due = Some(now);
            }
        }
        self.update_audio();
        self.redraw(false);
    }

    pub(super) fn update_art_colors(&mut self) {
        let wanted = self.surfaces.iter().any(|s| s.content.as_ref().is_some_and(Content::wants_art_colors));
        let Some(track) = self.media_state.pick("", Instant::now()).filter(|_| wanted) else { return };
        if self.art_colors.is_some_and(|(k, _)| k == track.art_key) {
            return;
        }
        let fallback = (Color::rgb(0x2e, 0xe6, 0xc8), Color::rgb(0x7b, 0x5c, 0xff));
        let colors = track.art.as_ref().and_then(|bytes| self.gfx.as_ref()?.art_colors(bytes, fallback)).unwrap_or(fallback);
        self.art_colors = Some((track.art_key, colors));
    }

    pub(super) fn visible_visualizers(&self) -> bool {
        let pause_on_battery = self.config.performance.pause_on_battery;
        self.surfaces
            .iter()
            .any(|s| monitor_active(&self.global, pause_on_battery, s.occluded) && s.content.as_ref().is_some_and(Content::has_visualizers))
    }

    /// Capture audio only while a visible monitor has a visualizer and something
    /// plays. Called whenever any of those can change (media, visibility, lock,
    /// pause, battery, config).
    pub(super) fn update_audio(&mut self) {
        let visible_viz = self.visible_visualizers();
        let track = self.media_state.pick("", Instant::now()).filter(|t| t.playing).cloned();
        let target = match track {
            Some(t) if visible_viz => {
                // Finding the app's process scans all processes: do it only
                // when the app changes or capture failed.
                let failed = self.audio.as_ref().is_some_and(Audio::has_failed);
                let exe = t.app.exe.clone().unwrap_or_default();
                if failed || self.audio_pid.as_ref().is_none_or(|(e, _)| *e != exe) {
                    let pid = (!exe.is_empty()).then(|| lwe_common::sys::root_process(&exe)).flatten();
                    self.audio_pid = Some((exe, pid));
                }
                let pid = self.audio_pid.as_ref().and_then(|(_, p)| *p);
                Some(pid.map(|pid| Target::App { pid, name: t.app.name.clone() }).unwrap_or(Target::System))
            }
            _ => None,
        };
        let capturing = target.is_some();
        if capturing || self.audio.is_some() {
            self.audio.get_or_insert_with(Audio::start).set_target(target);
        }
        if !visible_viz {
            // Nothing on screen to animate (covered, locked, paused...).
            self.stop_animating();
        } else if capturing || self.anim != Anim::Off {
            // Capturing: animate. Just stopped: let the bars fall back to rest.
            self.set_anim(Anim::Running);
        }
    }

    pub(super) fn set_anim(&mut self, anim: Anim) {
        if self.anim == anim {
            return;
        }
        self.anim = anim;
        let ms = match anim {
            Anim::Off => return self.stop_animating(),
            Anim::Running => self.frame_floor().as_millis().max(1) as u32,
            Anim::Polling => ANIM_IDLE_POLL_MS,
        };
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_ANIM, ms, None);
        }
    }

    pub(super) fn stop_animating(&mut self) {
        self.anim = Anim::Off;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
        }
    }

    /// One animation frame on every visible monitor's animation layer.
    pub(super) fn anim_tick(&mut self) {
        if self.audio.as_ref().is_some_and(Audio::has_failed) {
            self.update_audio(); // retries after a short delay
        }
        let Some(gfx) = self.gfx.as_ref() else { return self.stop_animating() };
        let frame = self.audio.as_ref().map(Audio::frame).unwrap_or_default();
        let silent = frame.level < SILENCE_RMS || frame.updated.elapsed() > AUDIO_STALE;
        let art = self.art_colors.map(|(_, c)| c);
        let pause_on_battery = self.config.performance.pause_on_battery;
        let (mut moving, mut drew, mut lost) = (false, false, false);
        let now = Instant::now();
        for (si, s) in self.surfaces.iter().enumerate() {
            if !monitor_active(&self.global, pause_on_battery, s.occluded) {
                continue;
            }
            let Some(content) = s.content.as_ref().filter(|c| c.has_visualizers()) else { continue };
            drew = true;
            let live = Live { media: &self.media_state, stats: &self.stats, now, hover: self.hover.as_ref().filter(|h| h.0 == si).map(|h| &h.1) };
            match gfx.draw_layer(&s.surface, content, &live, &frame, silent, art) {
                Ok(m) => moving |= m,
                Err(FrameError::DeviceLost) => lost = true,
                Err(FrameError::Other(e)) => log!("{}: animation failed: {e}", s.desc.name),
            }
        }
        if lost {
            self.stop_animating();
            self.gfx = None;
            self.schedule_rebuild();
            return;
        }
        let capturing = self.audio.as_ref().is_some_and(|a| a.target().is_some());
        match (drew, moving || (capturing && !silent), capturing) {
            (false, ..) => self.stop_animating(),
            (true, true, _) => self.set_anim(Anim::Running),
            // At rest but music is playing (quiet part): poll slowly for sound.
            (true, false, true) => self.set_anim(Anim::Polling),
            // At rest and nothing playing: stop completely.
            (true, false, false) => self.stop_animating(),
        }
    }

    /// Clear the animation layers to their rest state (after a content rebuild
    /// while nothing animates, so an old frame doesn't linger).
    pub(super) fn draw_rest_layers(&self) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let rest = crate::audio::AudioFrame::default();
        let live = Live { media: &self.media_state, stats: &self.stats, now: Instant::now(), hover: None };
        for s in &self.surfaces {
            if let Some(c) = s.content.as_ref().filter(|c| c.has_visualizers()) {
                let _ = gfx.draw_layer(&s.surface, c, &live, &rest, true, None);
            }
        }
    }

    /// Media sessions are watched only while some widget shows or follows them.
    pub(super) fn ensure_media(&mut self) {
        let wanted = self.surfaces.iter().any(|s| s.content.as_ref().is_some_and(|c| c.has_now_playing() || c.has_visualizers()));
        if wanted && self.media.is_none() {
            self.media = Some(Media::start(|| post(WM_APP_MEDIA)));
        }
    }
}
