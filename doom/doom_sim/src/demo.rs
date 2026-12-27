pub const DEMOMARKER: u8 = 0x80;

/// Vanilla Doom 1.9 demo version byte (the target format for Vudu recordings).
///
/// Note: `doom_og/doomdef.h` defines `VERSION = 110` for the Doom 1.10 source
/// tree, but the v1.9 `.lmp` corpus and DSDA-Doom's v1.9 demo writer use 109.
pub const VANILLA_V19_DEMO_VERSION: u8 = 109;
pub const DEMO_HEADER_SIZE: usize = 13;
pub const SHORT_TIC_SIZE: usize = 4;
pub const DEFAULT_MAX_DEMO_SIZE: usize = 0x20000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TicCmd {
    pub forward_move: i8,
    pub side_move: i8,
    pub angle_turn: i16,
    pub buttons: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DemoHeader {
    pub version: u8,
    pub skill: u8,
    pub episode: u8,
    pub map: u8,
    pub deathmatch: u8,
    pub respawn: bool,
    pub fast: bool,
    pub nomonsters: bool,
    pub console_player: u8,
    pub player_in_game: [bool; 4],
    pub longtics: bool,
}

impl DemoHeader {
    /// Vanilla `G_DoPlayDemo` (`g_game.c:1607-1611`): sets `netgame` true only when
    /// `playeringame[1]` (player 2) is active.
    pub fn is_netgame(&self) -> bool {
        self.player_in_game[1]
    }

    /// Number of active players in `player_in_game` (at least 1).
    pub fn active_player_count(&self) -> usize {
        self.player_in_game.iter().filter(|&&p| p).count().max(1)
    }

    /// Build a `NetGameConfig` from this demo header.
    pub fn net_config(&self) -> crate::player::NetGameConfig {
        crate::player::NetGameConfig {
            netgame: self.is_netgame(),
            deathmatch: self.deathmatch,
            playeringame: self.player_in_game,
            consoleplayer: (self.console_player as usize).min(crate::player::MAXPLAYERS - 1),
        }
    }

    /// Encode the 13-byte Vanilla v1.9 header (`G_BeginRecording`,
    /// `doom_og/g_game.c:1549-1567`).
    ///
    /// Always emits version 109 and the short-tics layout; `longtics` is not
    /// encoded in the Vanilla header. `respawn`, `fast` and `nomonsters` are the
    /// raw header flags, not the effective Nightmare-inferred simulation fields.
    pub fn encode_v19(&self) -> [u8; DEMO_HEADER_SIZE] {
        [
            VANILLA_V19_DEMO_VERSION,
            self.skill,
            self.episode,
            self.map,
            self.deathmatch,
            u8::from(self.respawn),
            u8::from(self.fast),
            u8::from(self.nomonsters),
            self.console_player,
            u8::from(self.player_in_game[0]),
            u8::from(self.player_in_game[1]),
            u8::from(self.player_in_game[2]),
            u8::from(self.player_in_game[3]),
        ]
    }
}

/// Encode one short-tics ticcmd and apply Vanilla's read-back quantization.
///
/// Mirrors `G_WriteDemoTiccmd` (`doom_og/g_game.c:1510-1513`) followed by
/// `G_ReadDemoTiccmd` (`doom_og/g_game.c:1499-1502`):
///
/// - forward/side/buttons are stored as raw bytes and read back unchanged;
/// - angle is written as `(angleturn + 128) >> 8` (signed 16-bit value widened
///   to i32 before the arithmetic shift, then truncated to a byte);
/// - the byte is read back as `((unsigned char)byte) << 8` assigned to the
///   signed 16-bit `angleturn`.
///
/// The caller must pass the mutated `cmd` to the simulation for that tic, as
/// Vanilla does; there is no carry of the dropped low byte between tics.
pub fn encode_short_tic(cmd: &mut TicCmd) -> [u8; SHORT_TIC_SIZE] {
    let forward_byte = cmd.forward_move as u8;
    let side_byte = cmd.side_move as u8;
    let angle_byte = ((i32::from(cmd.angle_turn) + 128) >> 8) as u8;
    let buttons_byte = cmd.buttons;

    // `G_ReadDemoTiccmd` read-back.
    cmd.forward_move = forward_byte as i8;
    cmd.side_move = side_byte as i8;
    cmd.angle_turn = ((angle_byte as u16) << 8) as i16;
    cmd.buttons = buttons_byte;

    [forward_byte, side_byte, angle_byte, buttons_byte]
}

/// Bounded in-memory Vanilla short-tics demo recorder.
///
/// Holds the 13-byte header, 4-byte tic records, and the trailing `0x80` end
/// marker. Pure data handling: no OS I/O, no RNG, and no simulation state
/// beyond the caller-provided `TicCmd` quantization in `write_tic`.
#[derive(Debug, Clone)]
pub struct DemoRecorder {
    buffer: Vec<u8>,
    max_size: usize,
    tics_written: usize,
    finished: bool,
}

impl DemoRecorder {
    /// Start a recording (`G_BeginRecording` equivalent). Returns `None` if
    /// the requested buffer cannot hold the header plus the end marker.
    pub fn new(header: DemoHeader, max_size: usize) -> Option<Self> {
        if max_size < DEMO_HEADER_SIZE + 1 {
            return None;
        }
        let mut buffer = Vec::new();
        buffer.extend_from_slice(&header.encode_v19());
        Some(Self {
            buffer,
            max_size,
            tics_written: 0,
            finished: false,
        })
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buffer
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn tics_written(&self) -> usize {
        self.tics_written
    }

    /// Record one short-tics command (`G_WriteDemoTiccmd` equivalent).
    ///
    /// On success, `cmd` is replaced with the serialized/read-back values that
    /// the simulation must execute for this tic, and returns `true`.
    ///
    /// Vanilla checks `demo_p > demoend - 16` after writing and rewinding the
    /// four bytes; when full, the just-written record is dropped, the marker
    /// is written at its start, and recording stops. We perform the same
    /// check before committing the record, so the command is left unmodified
    /// and `false` is returned after finalizing the buffer with `0x80`.
    pub fn write_tic(&mut self, cmd: &mut TicCmd) -> bool {
        if self.finished {
            return false;
        }
        if self.buffer.len() > self.max_size.saturating_sub(16) {
            self.finish();
            return false;
        }
        let bytes = encode_short_tic(cmd);
        self.buffer.extend_from_slice(&bytes);
        self.tics_written += 1;
        true
    }

    /// Append the `0x80` end marker if not already finalized and return the
    /// complete `.lmp` bytes.
    pub fn finish(&mut self) -> &[u8] {
        if !self.finished {
            if self.buffer.len() < self.max_size {
                self.buffer.push(DEMOMARKER);
            }
            self.finished = true;
        }
        &self.buffer
    }
}

/// Simulation-affecting overrun emulation switches from a DSDA/PrBoom+
/// extended-demo footer (`CMDLINE` `-set overrun_*_emulate=N`). Defaults match
/// DSDA-Doom's configuration defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DemoOverrunConfig {
    pub spechit_emulate: bool,
    pub reject_emulate: bool,
    pub intercept_emulate: bool,
    pub missedbackside_emulate: bool,
}

impl Default for DemoOverrunConfig {
    fn default() -> Self {
        Self {
            spechit_emulate: true,
            reject_emulate: true,
            intercept_emulate: true,
            missedbackside_emulate: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VanillaDemo {
    pub header: DemoHeader,
    pub tics: Vec<TicCmd>,
    pub overrun: DemoOverrunConfig,
}

impl VanillaDemo {
    /// Number of game tics in this demo (dividing raw `TicCmd` stream by active player count).
    pub fn num_game_tics(&self) -> usize {
        self.tics.len() / self.header.active_player_count()
    }

    /// Extract the per-player `TicCmd` array for game tic `tic_idx` (`G_ReadDemoTiccmd` order).
    pub fn cmds_for_tic(&self, tic_idx: usize) -> Option<[Option<TicCmd>; crate::player::MAXPLAYERS]> {
        let stride = self.header.active_player_count();
        let base = tic_idx.checked_mul(stride)?;
        if base + stride > self.tics.len() {
            return None;
        }
        let mut out = [None; crate::player::MAXPLAYERS];
        let mut off = 0;
        for i in 0..crate::player::MAXPLAYERS {
            if self.header.player_in_game[i] {
                out[i] = Some(self.tics[base + off]);
                off += 1;
            }
        }
        Some(out)
    }
    /// Parse a Vanilla v1.4–v1.9 (or v1.11 longtics) `.lmp` demo buffer.
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 13 {
            return None;
        }
        let version = data[0];
        if version < 104 || version > 111 {
            return None;
        }

        let longtics = version >= 111;
        let header = DemoHeader {
            version,
            skill: data[1],
            episode: data[2],
            map: data[3],
            deathmatch: data[4],
            respawn: data[5] != 0,
            fast: data[6] != 0,
            nomonsters: data[7] != 0,
            console_player: data[8],
            player_in_game: [data[9] != 0, data[10] != 0, data[11] != 0, data[12] != 0],
            longtics,
        };

        let bytes_per_tic = if longtics { 5 } else { 4 };
        let mut pos = 13;
        let mut tics = Vec::new();

        while pos < data.len() && data[pos] != DEMOMARKER {
            if pos + bytes_per_tic > data.len() {
                break;
            }
            let forward_move = data[pos] as i8;
            let side_move = data[pos + 1] as i8;
            let (angle_turn, buttons) = if longtics {
                let low = data[pos + 2] as u16;
                let high = (data[pos + 3] as u16) << 8;
                ((high | low) as i16, data[pos + 4])
            } else {
                (((data[pos + 2] as u16) << 8) as i16, data[pos + 3])
            };
            tics.push(TicCmd {
                forward_move,
                side_move,
                angle_turn,
                buttons,
            });
            pos += bytes_per_tic;
        }

        let overrun = if pos < data.len() && data[pos] == DEMOMARKER {
            parse_demo_footer_overrun(&data[pos + 1..])
        } else {
            DemoOverrunConfig::default()
        };

        Some(Self { header, tics, overrun })
    }
}

/// Parse the `CMDLINE` lump of a DSDA/PrBoom+ extended-demo footer (`PWAD`
/// table stored after the `0x80` end marker) for overrun emulation switches.
pub(crate) fn parse_demo_footer_overrun(after_marker: &[u8]) -> DemoOverrunConfig {
    let mut cfg = DemoOverrunConfig::default();
    let Some(pwad_rel) = after_marker
        .windows(4)
        .position(|window| window == b"PWAD")
    else {
        return cfg;
    };
    let footer = &after_marker[pwad_rel..];
    if footer.len() < 12 {
        return cfg;
    }
    let numlumps = i32::from_le_bytes([footer[4], footer[5], footer[6], footer[7]]);
    let infotableofs = i32::from_le_bytes([footer[8], footer[9], footer[10], footer[11]]);
    if numlumps <= 0 || infotableofs < 0 {
        return cfg;
    }
    let dir_start = infotableofs as usize;
    for i in 0..numlumps as usize {
        let Some(entry) = dir_start
            .checked_add(i.checked_mul(16).unwrap_or(usize::MAX))
            .and_then(|off| off.checked_add(16).and_then(|end| footer.get(off..end)))
        else {
            break;
        };
        let name_len = entry[8..16].iter().position(|&b| b == 0).unwrap_or(8);
        if !entry[8..8 + name_len].eq_ignore_ascii_case(b"CMDLINE") {
            continue;
        }
        let filepos = i32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
        let size = i32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
        if filepos < 0 || size < 0 {
            break;
        }
        let Some(cmdline) = (filepos as usize)
            .checked_add(size as usize)
            .and_then(|end| footer.get(filepos as usize..end))
        else {
            break;
        };
        if let Some(v) = parse_footer_set_int(cmdline, "overrun_spechit_emulate") {
            cfg.spechit_emulate = v != 0;
        }
        if let Some(v) = parse_footer_set_int(cmdline, "overrun_reject_emulate") {
            cfg.reject_emulate = v != 0;
        }
        if let Some(v) = parse_footer_set_int(cmdline, "overrun_intercept_emulate") {
            cfg.intercept_emulate = v != 0;
        }
        if let Some(v) = parse_footer_set_int(cmdline, "overrun_missedbackside_emulate") {
            cfg.missedbackside_emulate = v != 0;
        }
        break;
    }
    cfg
}

/// Match DSDA `DemoEx_GetParams`: look for `-set <name>` in the raw footer
/// command line, then parse an optional whitespace-separated `= <int>`.
fn parse_footer_set_int(cmdline: &[u8], name: &str) -> Option<i64> {
    let text = std::str::from_utf8(cmdline).ok()?;
    let needle = format!("-set {}", name);
    let start = text.find(&needle)?;
    let rest = text[start + needle.len()..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let bytes = rest.as_bytes();
    let mut end = 0usize;
    if end < bytes.len() && (bytes[end] == b'-' || bytes[end] == b'+') {
        end += 1;
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits_start {
        return None;
    }
    rest[..end].parse::<i64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_header() -> DemoHeader {
        DemoHeader {
            version: VANILLA_V19_DEMO_VERSION,
            skill: 2,
            episode: 1,
            map: 1,
            deathmatch: 0,
            respawn: false,
            fast: false,
            nomonsters: false,
            console_player: 0,
            player_in_game: [true, false, false, false],
            longtics: false,
        }
    }

    fn parse_cmd_bytes(bytes: [u8; SHORT_TIC_SIZE]) -> TicCmd {
        TicCmd {
            forward_move: bytes[0] as i8,
            side_move: bytes[1] as i8,
            angle_turn: ((bytes[2] as u16) << 8) as i16,
            buttons: bytes[3],
        }
    }

    #[test]
    fn parses_v19_demo_header_and_tics() {
        let raw = vec![
            109, 3, 1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, // 13-byte v1.9 header (UV, E1M1, 1 player)
            50, 40, 2, 1, // tic 0: forward=50, side=40, turn=2<<8, buttons=1
            DEMOMARKER,
        ];
        let demo = VanillaDemo::parse(&raw).unwrap();
        assert_eq!(demo.header.version, 109);
        assert_eq!(demo.header.map, 1);
        assert!(!demo.header.longtics);
        assert_eq!(demo.tics.len(), 1);
        assert_eq!(demo.tics[0].forward_move, 50);
        assert_eq!(demo.tics[0].side_move, 40);
        assert_eq!(demo.tics[0].angle_turn, 512);
        assert_eq!(demo.tics[0].buttons, 1);
    }

    #[test]
    fn encodes_v19_header_and_roundtrips_through_parse() {
        let header = DemoHeader {
            version: 110, // must still emit the pinned v1.9 version byte 109
            skill: 4,
            episode: 3,
            map: 7,
            deathmatch: 2,
            respawn: true,
            fast: true,
            nomonsters: true,
            console_player: 2,
            player_in_game: [true, false, true, false],
            longtics: false,
        };
        let bytes = header.encode_v19();
        assert_eq!(
            bytes,
            [109, 4, 3, 7, 2, 1, 1, 1, 2, 1, 0, 1, 0]
        );

        let mut recorder = DemoRecorder::new(header, DEFAULT_MAX_DEMO_SIZE).unwrap();
        let bytes = recorder.finish().to_vec();
        assert_eq!(bytes.len(), DEMO_HEADER_SIZE + 1);
        assert_eq!(bytes[bytes.len() - 1], DEMOMARKER);

        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.header.version, 109);
        assert_eq!(demo.header.skill, 4);
        assert_eq!(demo.header.episode, 3);
        assert_eq!(demo.header.map, 7);
        assert_eq!(demo.header.deathmatch, 2);
        assert!(demo.header.respawn);
        assert!(demo.header.fast);
        assert!(demo.header.nomonsters);
        assert_eq!(demo.header.console_player, 2);
        assert_eq!(demo.header.player_in_game, [true, false, true, false]);
        assert!(!demo.header.longtics);
        assert!(demo.tics.is_empty());
    }

    #[test]
    fn encodes_signed_movement_buttons_and_vanilla_angle_quantization() {
        // Forward/side signed bytes, +128 tie, negative rounding, and i16 edges.
        let cases: &[(i16, u8, i16)] = &[
            (0, 0, 0),
            (127, 0, 0),
            (128, 1, 256),
            (-1, 0, 0),
            (-128, 0, 0),
            (-129, 0xFF, -256),
            (640, 3, 768),
            (-640, 0xFE, -512),
            (32512, 127, 32512),
            (32513, 127, 32512),
            (32640, 0x80, -32768),
            (i16::MAX, 0x80, -32768),
            (i16::MIN, 0x80, -32768),
            (-32640, 0x81, -32512),
        ];
        for &(raw_angle, expected_byte, expected_angle) in cases {
            let mut cmd = TicCmd {
                forward_move: 50,
                side_move: -40,
                angle_turn: raw_angle,
                buttons: 0x05,
            };
            let bytes = encode_short_tic(&mut cmd);
            assert_eq!(bytes[0], 50, "angle raw {}", raw_angle);
            assert_eq!(bytes[1], (-40i8) as u8, "angle raw {}", raw_angle);
            assert_eq!(bytes[2], expected_byte, "angle raw {}", raw_angle);
            assert_eq!(bytes[3], 0x05, "angle raw {}", raw_angle);
            assert_eq!(cmd.angle_turn, expected_angle, "angle raw {}", raw_angle);
            assert_eq!(cmd.forward_move, 50);
            assert_eq!(cmd.side_move, -40);
            assert_eq!(cmd.buttons, 0x05);
            assert_eq!(cmd, parse_cmd_bytes(bytes));
        }

        // Exhaustively verify the widened signed arithmetic matches C's
        // `(cmd->angleturn + 128) >> 8` followed by byte truncation/read-back.
        for raw in i16::MIN..=i16::MAX {
            let mut cmd = TicCmd {
                angle_turn: raw,
                ..TicCmd::default()
            };
            let bytes = encode_short_tic(&mut cmd);
            let expected_byte = ((i32::from(raw) + 128) >> 8) as u8;
            assert_eq!(bytes[2], expected_byte, "angle raw {}", raw);
            assert_eq!(cmd.angle_turn, ((expected_byte as u16) << 8) as i16);
        }
    }

    #[test]
    fn short_tics_discard_remainder_without_carry() {
        // Three consecutive turns of 100 units each round to zero byte every tic;
        // a carry (shortticfix) would accumulate and emit 1 on the third tic.
        let mut recorder = DemoRecorder::new(test_header(), DEFAULT_MAX_DEMO_SIZE).unwrap();
        for _ in 0..3 {
            let mut cmd = TicCmd {
                angle_turn: 100,
                ..TicCmd::default()
            };
            assert!(recorder.write_tic(&mut cmd));
            assert_eq!(cmd.angle_turn, 0);
        }
        let bytes = recorder.finish().to_vec();
        assert_eq!(bytes.len(), DEMO_HEADER_SIZE + 3 * SHORT_TIC_SIZE + 1);
        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.tics.len(), 3);
        assert_eq!(demo.tics.iter().map(|t| t.angle_turn).collect::<Vec<_>>(), vec![0, 0, 0]);
        assert_eq!(bytes[13 + 2], 0);
        assert_eq!(bytes[13 + 6], 0);
        assert_eq!(bytes[13 + 10], 0);
        assert_eq!(bytes[bytes.len() - 1], DEMOMARKER);
    }

    #[test]
    fn recorder_writes_header_tics_marker_and_quantized_commands() {
        let mut recorder = DemoRecorder::new(test_header(), DEFAULT_MAX_DEMO_SIZE).unwrap();
        let mut first = TicCmd {
            forward_move: 50,
            side_move: -25,
            angle_turn: -640,
            buttons: 0x03,
        };
        let mut second = TicCmd {
            forward_move: -50,
            side_move: 24,
            angle_turn: 128,
            buttons: 0x84,
        };
        assert!(recorder.write_tic(&mut first));
        assert_eq!(first.angle_turn, -512);
        assert!(recorder.write_tic(&mut second));
        assert_eq!(second.angle_turn, 256);

        let bytes = recorder.finish().to_vec();
        assert_eq!(bytes.len(), DEMO_HEADER_SIZE + 2 * SHORT_TIC_SIZE + 1);
        assert_eq!(&bytes[..DEMO_HEADER_SIZE], &test_header().encode_v19());
        assert_eq!(&bytes[13..17], &[50, (-25i8) as u8, 0xFE, 0x03]);
        assert_eq!(&bytes[17..21], &[(-50i8) as u8, 24, 0x01, 0x84]);
        assert_eq!(bytes[21], DEMOMARKER);

        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.tics.len(), 2);
        assert_eq!(demo.tics[0], first);
        assert_eq!(demo.tics[1], second);
    }

    #[test]
    fn recorder_stops_at_vanilla_buffer_limit_and_appends_marker_once() {
        // max_size 32 => Vanilla `demo_p > demoend - 16` permits one tic:
        // len 13 <= 16, after tic len 17 > 16 => second tic finalizes.
        let mut recorder = DemoRecorder::new(test_header(), 32).unwrap();
        let mut cmd1 = TicCmd {
            angle_turn: 512,
            ..TicCmd::default()
        };
        assert!(recorder.write_tic(&mut cmd1));
        assert_eq!(recorder.len(), 13 + 4);
        assert_eq!(recorder.tics_written(), 1);

        let mut cmd2 = TicCmd {
            angle_turn: -640,
            buttons: 1,
            ..TicCmd::default()
        };
        let before = cmd2;
        assert!(!recorder.write_tic(&mut cmd2));
        assert_eq!(cmd2, before, "overflowing tic must not be quantized/recorded");
        assert!(recorder.is_finished());
        assert_eq!(recorder.len(), 13 + 4 + 1);
        assert_eq!(recorder.bytes()[recorder.len() - 1], DEMOMARKER);
        assert_eq!(recorder.tics_written(), 1);

        // Further ticks are rejected and do not append another marker.
        let mut cmd3 = TicCmd::default();
        assert!(!recorder.write_tic(&mut cmd3));
        let bytes = recorder.finish().to_vec();
        assert_eq!(bytes.len(), 18);
        assert_eq!(bytes[17], DEMOMARKER);

        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.tics.len(), 1);
        assert_eq!(demo.tics[0].angle_turn, 512);
    }

    #[test]
    fn minimal_buffer_holds_header_and_marker_only() {
        assert!(DemoRecorder::new(test_header(), DEMO_HEADER_SIZE).is_none());
        let mut recorder = DemoRecorder::new(test_header(), DEMO_HEADER_SIZE + 1).unwrap();
        let mut cmd = TicCmd::default();
        assert!(!recorder.write_tic(&mut cmd));
        assert!(recorder.is_finished());
        let bytes = recorder.finish().to_vec();
        assert_eq!(bytes.len(), DEMO_HEADER_SIZE + 1);
        assert_eq!(bytes[bytes.len() - 1], DEMOMARKER);
        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert!(demo.tics.is_empty());
    }

    #[test]
    fn recorded_turning_replays_bit_exactly_without_carry() {
        let mut recorder = DemoRecorder::new(test_header(), DEFAULT_MAX_DEMO_SIZE).unwrap();
        let raw_angles = [100i16, 100, 100, -640, 128, 127, -129];
        let mut live_angle: u32 = 0x1234_5678;
        let mut live_tics = Vec::new();
        for raw in raw_angles {
            let mut cmd = TicCmd {
                forward_move: 50,
                side_move: -24,
                angle_turn: raw,
                buttons: 0x05,
            };
            assert!(recorder.write_tic(&mut cmd));
            // `P_PlayerThink` turn application using the quantized read-back value.
            live_angle = live_angle.wrapping_add((cmd.angle_turn as u32).wrapping_shl(16));
            live_tics.push((cmd, live_angle));
        }
        let bytes = recorder.finish().to_vec();
        assert_eq!(
            bytes.len(),
            DEMO_HEADER_SIZE + raw_angles.len() * SHORT_TIC_SIZE + 1
        );
        assert_eq!(bytes[bytes.len() - 1], DEMOMARKER);

        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.tics.len(), raw_angles.len());
        let mut replay_angle: u32 = 0x1234_5678;
        for (i, tic) in demo.tics.iter().enumerate() {
            assert_eq!(*tic, live_tics[i].0, "tic {}", i);
            replay_angle =
                replay_angle.wrapping_add((tic.angle_turn as u32).wrapping_shl(16));
            assert_eq!(replay_angle, live_tics[i].1, "tic {}", i);
        }

        // First three raw turns of 100 each quantize to zero with no carry.
        assert_eq!(&bytes[13..25], &[50, (-24i8) as u8, 0, 0x05, 50, (-24i8) as u8, 0, 0x05, 50, (-24i8) as u8, 0, 0x05]);
        assert_eq!(demo.tics[0].angle_turn, 0);
        assert_eq!(demo.tics[1].angle_turn, 0);
        assert_eq!(demo.tics[2].angle_turn, 0);
        // Stored high-byte quantization matches the quantized command:
        // -640 -> 0xFE -> -512; +128 -> 0x01 -> 256.
        assert_eq!(bytes[13 + 3 * 4 + 2], 0xFE);
        assert_eq!(demo.tics[3].angle_turn, -512);
        assert_eq!(bytes[13 + 4 * 4 + 2], 0x01);
        assert_eq!(demo.tics[4].angle_turn, 256);
    }
}