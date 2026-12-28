use fc_wire::{Guest, Rect};
use wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self, ZwpTextInputV3},
};
use wayland_server::{DisplayHandle, Resource, WEnum};

use crate::{Server, size};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, ZwpTextInputManagerV3, _>(1, ());
}

#[derive(Clone, Copy, Default)]
struct Field {
    on: bool,
    rect: Rect,
    secret: bool,
}

pub(crate) struct Input {
    device: ZwpTextInputV3,
    current: Field,
    pending: Field,
    serial: u32,
}

impl Server {
    fn field(&mut self, id: u32, mut field: Field) {
        let geometry = self.geometry(id);
        field.rect.x = field.rect.x.saturating_sub(geometry.x).clamp(-32768, 32768);
        field.rect.y = field.rect.y.saturating_sub(geometry.y).clamp(-32768, 32768);
        let packet = Guest::Field {
            id,
            on: field.on,
            rect: field.rect,
            secret: field.secret,
        };
        if self.last_field.as_ref() != Some(&packet) {
            self.last_field = Some(packet.clone());
            self.packets.push_back(packet);
        }
    }

    pub(crate) fn text_focus(&mut self, old: Option<u32>, new: Option<u32>) {
        if let Some(id) = old
            && let Some(s) = self.surfaces.get(&id)
        {
            for input in self
                .texts
                .values_mut()
                .filter(|t| t.device.id().same_client_as(&s.object.id()))
            {
                input.device.leave(&s.object);
                input.current = Field::default();
                input.pending = Field::default();
            }
            if self.last_field.take().is_some() {
                self.field(id, Field::default());
            }
        }
        if let Some(id) = new
            && let Some(s) = self.surfaces.get(&id)
        {
            for input in self
                .texts
                .values()
                .filter(|t| self.same_client(id, &t.device))
            {
                input.device.enter(&s.object);
            }
        }
    }

    pub(crate) fn text(&mut self, mut text: String, cursor: Option<i32>) {
        let Some(id) = self.seat.focus else {
            return;
        };
        let input = self
            .texts
            .values()
            .find(|t| t.current.on && self.same_client(id, &t.device));
        let Some(input) = input else {
            if cursor.is_none() {
                self.type_text(&text);
            }
            return;
        };
        text.retain(|c| c != '\0');
        if let Some(cursor) = cursor {
            let end = text.floor_char_boundary(text.len().min(4000));
            text.truncate(end);
            let cursor = cursor.min(end as i32);
            input.device.preedit_string(Some(text), cursor, cursor);
            input.device.done(input.serial);
        } else {
            let mut rest = &text[..];
            loop {
                let n = rest.floor_char_boundary(rest.len().min(4000));
                input.device.commit_string(Some(rest[..n].into()));
                input.device.done(input.serial);
                rest = &rest[n..];
                if rest.is_empty() {
                    break;
                }
            }
        }
    }
}

global!(ZwpTextInputManagerV3);
requests!(ZwpTextInputManagerV3, (), |s, _o, req, _v, init| {
    if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = req {
        let n = s.serial();
        let device = init.init(id, n);
        if let Some(id) = s.seat.focus
            && s.same_client(id, &device)
            && let Some(sf) = s.surfaces.get(&id)
        {
            device.enter(&sf.object);
        }
        s.texts.insert(
            n,
            Input {
                device,
                current: Field::default(),
                pending: Field::default(),
                serial: 0,
            },
        );
    }
});
requests!(
    ZwpTextInputV3,
    u32,
    |s, device, req, n, _init| {
        use zwp_text_input_v3::{ContentHint, ContentPurpose, Request::*};
        let focus = s.seat.focus.filter(|id| s.same_client(*id, device));
        let Some(t) = s.texts.get_mut(n) else {
            return;
        };
        match req {
            Enable => {
                t.pending = Field {
                    on: true,
                    ..Field::default()
                }
            }
            Disable => t.pending = Field::default(),
            SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => {
                let size = size(width, height);
                t.pending.rect = Rect {
                    x,
                    y,
                    w: size.w,
                    h: size.h,
                };
            }
            SetContentType { hint, purpose } => {
                t.pending.secret = matches!(
                    purpose,
                    WEnum::Value(ContentPurpose::Password | ContentPurpose::Pin)
                ) || matches!(hint,WEnum::Value(flags) if flags.intersects(ContentHint::HiddenText|ContentHint::SensitiveData));
            }
            Commit => {
                t.serial = t.serial.wrapping_add(1);
                if let Some(id) = focus {
                    t.current = t.pending;
                    let field = t.current;
                    s.field(id, field);
                }
            }
            _ => {}
        }
    },
    |s, device, n| {
        if let Some(input) = s.texts.remove(n)
            && input.current.on
            && let Some(id) = s.seat.focus
            && s.same_client(id, device)
        {
            s.field(id, Field::default());
        }
    }
);
