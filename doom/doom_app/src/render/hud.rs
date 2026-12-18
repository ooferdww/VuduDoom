//! Vanilla Doom HUD Messenger (`doom_og/hu_stuff.c`, `doom_og/hu_lib.c`).
//!
//! Renders the top-left status message line (`HU_MSGX = 0`, `HU_MSGY = 0`) using
//! the WAD's `STCFN033`..`STCFN095` font patches with a 4-second (`140`-tic) timeout,
//! `Enter` message repeat (`HU_MSGREFRESH`), and `showMessages` / `message_dontfuckwithme`
//! priority semantics.

use doom_wad::stack::WadStack;

use super::{Framebuffer, SCREEN_WIDTH};

const HU_FONTSTART: u8 = b'!'; // 33
const HU_FONTEND: u8 = b'_'; // 95
const HU_FONTSIZE: usize = (HU_FONTEND - HU_FONTSTART + 1) as usize; // 63
const HU_MSGX: i32 = 0;
const HU_MSGY: i32 = 0;
const HU_MSGWIDTH: usize = 64;
const HU_MSGTIMEOUT: i32 = 4 * 35; // 4 * TICRATE = 140 tics

pub struct HudMessenger {
    font: [Option<Vec<u8>>; HU_FONTSIZE],
    message: String,
    message_on: bool,
    message_counter: i32,
    message_dontfuckwithme: bool,
    message_nottobefuckedwith: bool,
    pending_system: Option<&'static str>,
}

impl HudMessenger {
    /// Load `STCFN033`..`STCFN095` font patches (`HU_Init` in `hu_stuff.c:392-412`).
    pub fn load(stack: &WadStack) -> Self {
        let mut font: [Option<Vec<u8>>; HU_FONTSIZE] = std::array::from_fn(|_| None);
        for i in 0..HU_FONTSIZE {
            let code = (HU_FONTSTART as usize) + i;
            let name = format!("STCFN{:03}", code);
            if let Some(bytes) = stack.lump_data_by_name(&name) {
                font[i] = Some(bytes.to_vec());
            }
        }
        Self {
            font,
            message: String::new(),
            message_on: false,
            message_counter: 0,
            message_dontfuckwithme: false,
            message_nottobefuckedwith: false,
            pending_system: None,
        }
    }

    /// Reset active message state on level start (`HU_Start` in `hu_stuff.c:419-433`).
    pub fn start(&mut self) {
        self.message_on = false;
        self.message_dontfuckwithme = false;
        self.message_nottobefuckedwith = false;
        self.message_counter = 0;
        self.pending_system = None;
    }

    /// Queue a menu/system message (e.g. `MSGOFF`, `MSGON`, `DETAILHI`, `DETAILLO`).
    /// Setting `force = true` matches Vanilla `message_dontfuckwithme = true`.
    pub fn push_message(&mut self, msg: &'static str, force: bool) {
        self.pending_system = Some(msg);
        if force {
            self.message_dontfuckwithme = true;
        }
    }

    /// Re-display the last message for 4 seconds (`HU_MSGREFRESH = KEY_ENTER`, `hu_stuff.c:659-664`).
    pub fn on_key_enter(&mut self) {
        if !self.message.is_empty() {
            self.message_on = true;
            self.message_counter = HU_MSGTIMEOUT;
        }
    }

    /// Advance message timer and consume pending player/system messages (`HU_Ticker`, `hu_stuff.c:505-533`).
    pub fn tick(&mut self, player_msg: &mut Option<&'static str>, show_messages: bool) {
        if self.message_counter > 0 {
            self.message_counter -= 1;
            if self.message_counter == 0 {
                self.message_on = false;
                self.message_nottobefuckedwith = false;
            }
        }

        let incoming = self.pending_system.take().or_else(|| player_msg.take());
        if show_messages || self.message_dontfuckwithme {
            if let Some(msg) = incoming {
                if !self.message_nottobefuckedwith || self.message_dontfuckwithme {
                    self.message.clear();
                    self.message.extend(msg.chars().take(HU_MSGWIDTH));
                    self.message_on = true;
                    self.message_counter = HU_MSGTIMEOUT;
                    self.message_nottobefuckedwith = self.message_dontfuckwithme;
                    self.message_dontfuckwithme = false;
                }
            }
        }
    }

    /// Draw the active message at `(HU_MSGX, HU_MSGY)` (`HU_Drawer` / `HUlib_drawTextLine`).
    pub fn draw(&self, fb: &mut Framebuffer) {
        if !self.message_on || self.message.is_empty() {
            return;
        }
        let mut x = HU_MSGX;
        let y = HU_MSGY;
        for ch in self.message.bytes() {
            let c = ch.to_ascii_uppercase();
            if c != b' ' && (HU_FONTSTART..=HU_FONTEND).contains(&c) {
                let idx = (c - HU_FONTSTART) as usize;
                if let Some(patch) = &self.font[idx] {
                    if patch.len() >= 2 {
                        let w = i16::from_le_bytes([patch[0], patch[1]]) as i32;
                        if x + w > SCREEN_WIDTH as i32 {
                            break;
                        }
                        fb.draw_patch(x, y, patch);
                        x += w;
                        continue;
                    }
                }
            }
            x += 4;
            if x >= SCREEN_WIDTH as i32 {
                break;
            }
        }
    }
}
