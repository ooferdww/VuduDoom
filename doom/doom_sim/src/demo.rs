pub const DEMOMARKER: u8 = 0x80;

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
}

#[derive(Debug, Clone)]
pub struct VanillaDemo {
    pub header: DemoHeader,
    pub tics: Vec<TicCmd>,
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

        Some(Self { header, tics })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}