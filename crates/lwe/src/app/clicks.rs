//! Clickable widgets: when to listen to the mouse, hover, clicks (launcher
//! icons, media buttons) and moving a launched app's window to its monitor.

use super::*;

impl App {

    /// Read the mouse only while the desktop is focused and something is clickable.
    pub(super) fn update_listening(&mut self) {
        let clickable = self.surfaces.iter().any(|s| s.content.as_ref().is_some_and(Content::has_clickables));
        let want = clickable && crate::input::desktop_is_foreground();
        self.input.set_listening(self.hwnd, want);
        if !want {
            self.set_hover(None);
        }
    }

    pub(super) fn hit_at(&self, p: POINT) -> Option<(usize, Hit)> {
        let live = Live { media: &self.media_state, stats: &self.stats, now: Instant::now(), hover: None };
        self.surfaces.iter().enumerate().find_map(|(i, s)| {
            let b = s.desc.bounds;
            if p.x < b.left || p.x >= b.right || p.y < b.top || p.y >= b.bottom {
                return None;
            }
            let hit = s.content.as_ref()?.hit((p.x - b.left) as f32, (p.y - b.top) as f32, &live)?;
            Some((i, hit))
        })
    }

    pub(super) fn set_hover(&mut self, hover: Option<(usize, Hit)>) {
        if self.hover == hover {
            return;
        }
        let now = Instant::now();
        for i in [self.hover.as_ref().map(|h| h.0), hover.as_ref().map(|h| h.0)].into_iter().flatten() {
            if let Some(s) = self.surfaces.get_mut(i) {
                s.next_due = Some(now);
            }
        }
        self.hover = hover;
        self.redraw(false);
    }

    pub(super) fn on_mouse(&mut self, ev: MouseEvent) {
        let p = Input::cursor();
        match ev {
            MouseEvent::Move => {
                // No hover highlight through a window that covers the widget.
                let hover = if Input::on_desktop(p) { self.hit_at(p) } else { None };
                self.set_hover(hover);
            }
            // Remember what was pressed: a click must press and release on the
            // same widget (so dragging an icon onto a widget doesn't launch it).
            MouseEvent::LeftDown => self.press = self.hit_at(p),
            MouseEvent::LeftUp => {
                let pressed = self.press.take();
                let Some((surface, hit)) = self.hit_at(p) else { return };
                if pressed.as_ref() != Some(&(surface, hit.clone())) {
                    return;
                }
                if !self.input.on_bare_desktop(p) {
                    return; // an icon or a window was clicked, not our widget
                }
                match hit {
                    Hit::Launch { target, .. } => match crate::launch::launch(&target, self.surfaces[surface].desc.work) {
                        Ok(pending) => self.pending_launch = Some(pending),
                        Err(e) => log!("{e}"),
                    },
                    Hit::Script { widget } => {
                        let s = &self.surfaces[surface];
                        let b = s.desc.bounds;
                        let live = Live { media: &self.media_state, stats: &self.stats, now: Instant::now(), hover: None };
                        let (base, layer) = s
                            .content
                            .as_ref()
                            .map_or((false, false), |c| c.click_script(widget, (p.x - b.left) as f32, (p.y - b.top) as f32, &live));
                        if layer && self.anim == Anim::Off {
                            self.draw_rest_layers();
                        }
                        if base {
                            self.surfaces[surface].next_due = Some(Instant::now());
                            self.redraw(false);
                        }
                    }
                    Hit::Media { widget, button } => {
                        let cfg = self.config.resolve(&self.surfaces[surface].desc.id);
                        let preferred = match cfg.widgets.get(widget) {
                            Some(Widget::NowPlaying(n)) => n.preferred_app.clone(),
                            _ => String::new(),
                        };
                        if let Some(t) = self.media_state.pick(&preferred, Instant::now())
                            && let Some(m) = &self.media {
                                m.press(&t.app_id, button);
                            }
                    }
                }
            }
        }
    }

    pub(super) fn on_window_shown(&mut self, hwnd: HWND) {
        if let Some(p) = &self.pending_launch
            && (p.expired() || p.window_shown(hwnd)) {
                self.pending_launch = None;
            }
    }
}
