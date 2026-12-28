use fc_wire::Guest;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use wayland_server::Resource;

use crate::Server;
use crate::picture::{Area, Layer, Picture, Placement};
use crate::presentation::{Feedback, discard, present};

#[derive(Default)]
pub(crate) struct Frame {
    picture: Picture,
    geometry: Area,
    scale: u32,
    seq: u32,
    outstanding: VecDeque<(u32, Vec<Feedback>)>,
    dirty: bool,
    last: Option<Instant>,
}

impl Server {
    pub(crate) fn refresh(&mut self) {
        for frame in self.frames.values_mut() {
            frame.scale = 0;
            frame.dirty = true;
        }
    }

    pub(crate) fn dirty(&mut self, id: u32) {
        if let Some(root) = self.root(id) {
            self.frames.entry(root).or_default().dirty = true;
        }
    }

    pub(crate) fn unmap(&mut self, id: u32) {
        self.close_children(id);
        if self.seat.focus == Some(id) {
            self.focus(None);
        }
        if self.seat.pointer == Some(id) || self.seat.position.is_some_and(|(n, _, _)| n == id) {
            let position = self.seat.position.and_then(|(n, x, y)| {
                if n != id {
                    return Some((n, x, y));
                }
                let p = self.surfaces.get(&id)?.popup.as_ref()?;
                Some((p.parent, x + f64::from(p.area.x), y + f64::from(p.area.y)))
            });
            self.motion(position);
        }
        if let Some(frame) = self.frames.remove(&id) {
            for (_, feedback) in frame.outstanding {
                discard(feedback);
            }
        }
        if let Some(s) = self.surfaces.get_mut(&id) {
            if s.shell.sent.take().is_some() {
                self.packets.push_back(Guest::Gone { id });
            }
            s.shell.acked = false;
            s.shell.configured = false;
        }
    }

    pub(crate) fn seen(&mut self, id: u32, seq: u32) {
        if let Some(frame) = self.frames.get_mut(&id)
            && let Some(i) = frame.outstanding.iter().position(|(n, _)| *n == seq)
        {
            for (n, feedback) in frame.outstanding.drain(..=i) {
                if n == seq {
                    present(n, feedback);
                } else {
                    discard(feedback);
                }
            }
        }
    }

    pub(crate) fn tree(&self, id: u32, origin: Option<(i32, i32)>, parts: &mut Vec<(u32, Area)>) {
        let Some(s) = self.surfaces.get(&id) else {
            return;
        };
        // An unmapped subtree still needs its committed frame callbacks.
        let origin = origin.filter(|_| !s.image.bytes.is_empty());
        for &child in &s.stack {
            if child == id {
                let area = origin.map(|(x, y)| s.bounds().shifted(x, y));
                parts.push((id, area.unwrap_or_default()));
            } else if let Some(c) = self.surfaces.get(&child) {
                let pos =
                    origin.map(|(x, y)| (x.saturating_add(c.pos.0), y.saturating_add(c.pos.1)));
                self.tree(child, pos, parts);
            }
        }
    }

    pub(crate) fn geometry(&self, id: u32) -> Area {
        self.frames
            .get(&id)
            .map_or_else(Area::default, |f| f.geometry)
    }

    pub(crate) fn draw(&mut self, now: Instant) -> Option<Duration> {
        let mut wait = None;
        let mut ready = vec![];
        for (&id, f) in &self.frames {
            if !f.dirty || f.outstanding.len() >= 2 {
                continue;
            }
            let asleep = self.surfaces.get(&id).is_some_and(|s| s.state.asleep);
            let interval = if asleep {
                Duration::from_secs(1)
            } else {
                Duration::from_nanos(16_666_667)
            };
            if let Some(last) = f.last
                && last + interval > now
            {
                let delay = (last + interval).duration_since(now);
                wait = Some(wait.map_or(delay, |d: Duration| d.min(delay)));
            } else {
                ready.push(id);
            }
        }
        for id in ready {
            self.paint(id, now);
        }
        wait
    }

    fn paint(&mut self, id: u32, now: Instant) {
        let Some(root) = self.surfaces.get(&id) else {
            return;
        };
        let mut parts = vec![];
        self.tree(id, Some((0, 0)), &mut parts);
        let bounds = parts.iter().fold(Area::default(), |a, (_, b)| a.union(*b));
        let geometry = root.geometry.map_or(bounds, |g| g.clip(bounds));
        let scale = self.scale(id);
        let time = self.time();
        let others: usize = self
            .frames
            .iter()
            .filter(|(n, _)| **n != id)
            .map(|(_, f)| f.picture.size.w as usize * f.picture.size.h as usize)
            .sum();
        let Some(frame) = self.frames.get_mut(&id) else {
            return;
        };
        frame.dirty = false;
        let mut sent = false;
        let popup = root.popup.as_ref().filter(|p| !p.dismissed);
        let grabbed = popup.is_some_and(|p| p.grab) && root.shell.sent.is_none();
        if (root.top.is_some() || popup.is_some()) && !geometry.empty() {
            let offset = (geometry.x.saturating_neg(), geometry.y.saturating_neg());
            let size = Area::new(0, 0, geometry.w, geometry.h).scaled(scale);
            if !matches!(
                (u16::try_from(geometry.w), u16::try_from(geometry.h)),
                (Ok(_), Ok(_))
            ) || (size.w as usize).saturating_mul(size.h as usize)
                > fc_wire::MAX_TOTAL_PIXELS.saturating_sub(others)
            {
                root.object.post_error(0u32, "picture budget");
                return;
            }
            let layers: Vec<_> = parts
                .iter()
                .filter(|(_, area)| !area.empty())
                .filter_map(|(n, rect)| {
                    let s = self.surfaces.get(n)?;
                    let area = rect.shifted(offset.0, offset.1);
                    let damage = s
                        .damage
                        .0
                        .iter()
                        .map(|r| r.shifted(area.x, area.y).scaled(scale))
                        .collect();
                    Some(Layer {
                        at: Placement {
                            id: *n,
                            area: area.scaled(scale),
                            view: s.view,
                        },
                        image: &s.image,
                        damage,
                    })
                })
                .collect();
            let force = geometry != frame.geometry || scale != frame.scale;
            let Ok(changes) = frame.picture.update(id, size, &layers, force) else {
                root.object.post_error(0u32, "picture limit");
                return;
            };
            frame.geometry = geometry;
            frame.scale = scale;
            let packet = popup.map_or_else(|| root.shell.packet(id), |p| p.packet(id));
            if root.shell.sent.as_ref() != Some(&packet) {
                self.packets.push_back(packet.clone());
                if let Some(root) = self.surfaces.get_mut(&id) {
                    root.shell.sent = Some(packet);
                    self.packets.extend(root.shell.asks.drain(..));
                }
            }
            if !changes.is_empty() {
                frame.seq = frame.seq.wrapping_add(1);
                sent = true;
                self.packets.extend(changes);
                self.packets.push_back(Guest::Show {
                    id,
                    seq: frame.seq,
                    pw: size.w as u16,
                    ph: size.h as u16,
                    w: geometry.w as u16,
                    h: geometry.h as u16,
                });
            }
        }
        let mut feedback = vec![];
        for (n, area) in parts {
            if let Some(s) = self.surfaces.get_mut(&n) {
                s.damage.0.clear();
                if area.empty() {
                    discard(std::mem::take(&mut s.feedback));
                } else {
                    feedback.append(&mut s.feedback);
                }
                if !s.callbacks.is_empty() || sent {
                    frame.last = Some(now);
                }
                for cb in s.callbacks.drain(..) {
                    cb.done(time);
                }
            }
        }
        if sent {
            frame.outstanding.push_back((frame.seq, feedback));
        } else {
            discard(feedback);
        }
        if grabbed {
            self.focus(Some(id));
            self.motion(self.seat.position);
        }
    }
}

#[cfg(test)]
mod tests;
