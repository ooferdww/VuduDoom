//! UMAPINFO map metadata used by the simulation (map progression, finales,
//! and `bossaction`).

use crate::info::MobjType;
use crate::level::Level;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BossAction {
    pub mobj_type: MobjType,
    pub special: i16,
    pub tag: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapTarget {
    pub episode: u8,
    pub map: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterText {
    Clear,
    Text(String),
}

/// Numeric values follow the standard UMAPINFO finale ordering: negative
/// values clear the ending, larger values select a specific ending type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FinaleMode {
    Clear = -1,
    None = 0,
    Standard = 1,
    Art = 2,
    Cast = 3,
    Scroll = 4,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapInfo {
    pub present: bool,
    pub next: Option<MapTarget>,
    pub next_secret: Option<MapTarget>,
    pub intertext: Option<InterText>,
    pub intertext_secret: Option<InterText>,
    pub finale: FinaleMode,
    pub no_intermission: bool,
    pub partime_sec: Option<i32>,
    pub boss_actions: Vec<BossAction>,
    pub boss_actions_clear: bool,
}

impl Default for MapInfo {
    fn default() -> Self {
        Self {
            present: false,
            next: None,
            next_secret: None,
            intertext: None,
            intertext_secret: None,
            finale: FinaleMode::None,
            no_intermission: false,
            partime_sec: None,
            boss_actions: Vec::new(),
            boss_actions_clear: false,
        }
    }
}

impl MapInfo {
    /// Return the intertext override that applies to `exit`, if any.
    pub fn intertext_for_exit(&self, secret: bool) -> Option<&InterText> {
        if secret {
            self.intertext_secret.as_ref()
        } else {
            self.intertext.as_ref()
        }
    }
}

fn actor_name_to_type(name: &str) -> Option<MobjType> {
    let name = name.trim();
    let entries: &[(&str, MobjType)] = &[
        ("DoomPlayer", MobjType::MT_PLAYER),
        ("ZombieMan", MobjType::MT_POSSESSED),
        ("ShotgunGuy", MobjType::MT_SHOTGUN),
        ("Archvile", MobjType::MT_VILE),
        ("ArchvileFire", MobjType::MT_FIRE),
        ("Revenant", MobjType::MT_UNDEAD),
        ("RevenantTracer", MobjType::MT_TRACER),
        ("RevenantTracerSmoke", MobjType::MT_SMOKE),
        ("Fatso", MobjType::MT_FATSO),
        ("FatShot", MobjType::MT_FATSHOT),
        ("ChaingunGuy", MobjType::MT_CHAINGUY),
        ("DoomImp", MobjType::MT_TROOP),
        ("Demon", MobjType::MT_SERGEANT),
        ("Spectre", MobjType::MT_SHADOWS),
        ("Cacodemon", MobjType::MT_HEAD),
        ("BaronOfHell", MobjType::MT_BRUISER),
        ("BaronBall", MobjType::MT_BRUISERSHOT),
        ("HellKnight", MobjType::MT_KNIGHT),
        ("LostSoul", MobjType::MT_SKULL),
        ("SpiderMastermind", MobjType::MT_SPIDER),
        ("Arachnotron", MobjType::MT_BABY),
        ("Cyberdemon", MobjType::MT_CYBORG),
        ("PainElemental", MobjType::MT_PAIN),
        ("WolfensteinSS", MobjType::MT_WOLFSS),
        ("CommanderKeen", MobjType::MT_KEEN),
        ("BossBrain", MobjType::MT_BOSSBRAIN),
        ("BossEye", MobjType::MT_BOSSSPIT),
        ("BossTarget", MobjType::MT_BOSSTARGET),
        ("SpawnShot", MobjType::MT_SPAWNSHOT),
        ("SpawnFire", MobjType::MT_SPAWNFIRE),
        ("ExplosiveBarrel", MobjType::MT_BARREL),
        ("DoomImpBall", MobjType::MT_TROOPSHOT),
        ("CacodemonBall", MobjType::MT_HEADSHOT),
        ("Rocket", MobjType::MT_ROCKET),
        ("PlasmaBall", MobjType::MT_PLASMA),
        ("BFGBall", MobjType::MT_BFG),
        ("ArachnotronPlasma", MobjType::MT_ARACHPLAZ),
        ("BulletPuff", MobjType::MT_PUFF),
        ("Blood", MobjType::MT_BLOOD),
        ("TeleportFog", MobjType::MT_TFOG),
        ("ItemFog", MobjType::MT_IFOG),
        ("TeleportDest", MobjType::MT_TELEPORTMAN),
        ("BFGExtra", MobjType::MT_EXTRABFG),
    ];
    entries
        .iter()
        .find(|(actor, _)| actor.eq_ignore_ascii_case(name))
        .map(|(_, mobj_type)| *mobj_type)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Str(String),
    Num(i32),
    Sym(char),
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self { src, pos: 0 }
    }

    fn skip_trivia(&mut self) {
        loop {
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.pos + 1 < self.src.len()
                && self.src[self.pos] == b'/'
                && self.src[self.pos + 1] == b'/'
            {
                self.pos += 2;
                while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            if self.pos < self.src.len() && self.src[self.pos] == b'#' {
                while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn next_token(&mut self) -> Option<Token> {
        self.skip_trivia();
        if self.pos >= self.src.len() {
            return None;
        }
        let cur = self.src[self.pos];
        if cur == b'"' {
            self.pos += 1;
            let start = self.pos;
            while self.pos < self.src.len() {
                let c = self.src[self.pos];
                if c == b'"' {
                    let raw = &self.src[start..self.pos];
                    self.pos += 1;
                    return Some(Token::Str(unescape_string(raw)));
                }
                if c == b'\\' && self.pos + 1 < self.src.len() {
                    self.pos += 2;
                } else {
                    self.pos += 1;
                }
            }
            let raw = &self.src[start..self.pos];
            return Some(Token::Str(unescape_string(raw)));
        }
        if cur.is_ascii_digit()
            || ((cur == b'-' || cur == b'+')
                && self.pos + 1 < self.src.len()
                && self.src[self.pos + 1].is_ascii_digit())
        {
            let start = self.pos;
            if cur == b'-' || cur == b'+' {
                self.pos += 1;
            }
            if self.pos + 1 < self.src.len()
                && self.src[self.pos] == b'0'
                && (self.src[self.pos + 1] == b'x' || self.src[self.pos + 1] == b'X')
            {
                self.pos += 2;
                while self.pos < self.src.len() && self.src[self.pos].is_ascii_hexdigit() {
                    self.pos += 1;
                }
            } else {
                while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
            }
            let text = String::from_utf8_lossy(&self.src[start..self.pos]);
            let value = if let Some(hex) = text
                .strip_prefix("0x")
                .or_else(|| text.strip_prefix("0X"))
            {
                i32::from_str_radix(hex, 16).unwrap_or(0)
            } else if let Some(hex) = text
                .strip_prefix("-0x")
                .or_else(|| text.strip_prefix("-0X"))
            {
                -i32::from_str_radix(hex, 16).unwrap_or(0)
            } else {
                text.parse::<i32>().unwrap_or(0)
            };
            return Some(Token::Num(value));
        }
        if cur.is_ascii_alphabetic() || cur == b'_' || cur == b'$' {
            let start = self.pos;
            self.pos += 1;
            while self.pos < self.src.len() {
                let c = self.src[self.pos];
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return Some(Token::Ident(
                String::from_utf8_lossy(&self.src[start..self.pos]).into_owned(),
            ));
        }
        self.pos += 1;
        Some(Token::Sym(cur as char))
    }
}

fn unescape_string(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let c = raw[i];
        i += 1;
        if c != b'\\' {
            out.push(c);
            continue;
        }
        if i >= raw.len() {
            break;
        }
        let esc = raw[i];
        i += 1;
        match esc {
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(11),
            b'\n' => {}
            b'?' => out.push(b'?'),
            b'x' | b'X' => {
                let mut value = 0u8;
                let mut digits = 0;
                while digits < 2 && i < raw.len() {
                    let d = raw[i];
                    let hex = match d {
                        b'0'..=b'9' => d - b'0',
                        b'a'..=b'f' => d - b'a' + 10,
                        b'A'..=b'F' => d - b'A' + 10,
                        _ => break,
                    };
                    value = (value << 4) + hex;
                    i += 1;
                    digits += 1;
                }
                out.push(value);
            }
            b'0'..=b'7' => {
                let mut value = esc - b'0';
                let mut digits = 0;
                while digits < 2 && i < raw.len() {
                    let d = raw[i];
                    if !(b'0'..=b'7').contains(&d) {
                        break;
                    }
                    value = (value << 3) + (d - b'0');
                    i += 1;
                    digits += 1;
                }
                out.push(value);
            }
            other => out.push(other),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn map_name_to_target(name: &str) -> Option<MapTarget> {
    let upper = name.trim().to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix("MAP") {
        let map = rest.parse::<u8>().ok()?;
        if format!("MAP{:02}", map) != upper {
            return None;
        }
        return Some(MapTarget { episode: 1, map });
    }
    if let Some(rest) = upper.strip_prefix('E') {
        let (ep_str, map_str) = rest.split_once('M')?;
        let episode = ep_str.parse::<u8>().ok()?;
        let map = map_str.parse::<u8>().ok()?;
        if format!("E{}M{}", episode, map) != upper {
            return None;
        }
        return Some(MapTarget { episode, map });
    }
    None
}

fn target_from_lump(name: &str) -> Option<MapTarget> {
    map_name_to_target(name)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn ident(&mut self) -> Option<String> {
        match self.next()? {
            Token::Ident(s) => Some(s),
            Token::Str(s) => Some(s),
            _ => None,
        }
    }

    fn expect_sym(&mut self, expected: char) -> bool {
        matches!(self.peek(), Some(Token::Sym(c)) if *c == expected)
    }

    fn take_comma_list_strings(&mut self) -> Option<String> {
        let mut build = match self.next()? {
            Token::Str(s) => s,
            _ => return None,
        };
        while self.expect_sym(',') {
            self.pos += 1;
            if !matches!(self.peek(), Some(Token::Str(_))) {
                break;
            }
            if let Some(Token::Str(s)) = self.next() {
                build.push('\n');
                build.push_str(&s);
            }
        }
        Some(build)
    }

    fn skip_value(&mut self) {
        let _ = self.next();
        while self.expect_sym(',') {
            self.pos += 1;
            if matches!(self.peek(), Some(Token::Str(_))) {
                let _ = self.next();
            } else {
                break;
            }
        }
    }

    fn parse_int(&mut self) -> Option<i32> {
        match self.next()? {
            Token::Num(v) => Some(v),
            Token::Ident(s) => s.parse::<i32>().ok(),
            _ => None,
        }
    }

    fn parse_bool(&mut self) -> Option<bool> {
        match self.next()? {
            Token::Ident(s) => match s.to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            },
            Token::Num(v) => Some(v != 0),
            _ => None,
        }
    }

    fn parse_intertext(&mut self) -> Option<InterText> {
        if let Some(Token::Ident(s)) = self.peek() {
            if s.eq_ignore_ascii_case("clear") {
                self.pos += 1;
                return Some(InterText::Clear);
            }
        }
        match self.take_comma_list_strings()? {
            s => Some(InterText::Text(s)),
        }
    }

    fn parse_boss_action(&mut self, info: &mut MapInfo) {
        if let Some(Token::Ident(s)) = self.peek() {
            if s.eq_ignore_ascii_case("clear") {
                self.pos += 1;
                info.boss_actions.clear();
                info.boss_actions_clear = true;
                return;
            }
        }
        let Some(actor) = self.ident() else {
            self.skip_value();
            return;
        };
        if !self.expect_sym(',') {
            return;
        }
        self.pos += 1;
        let Some(special) = self.parse_int() else {
            return;
        };
        if !self.expect_sym(',') {
            return;
        }
        self.pos += 1;
        let Some(tag) = self.parse_int() else {
            return;
        };
        let Some(mobj_type) = actor_name_to_type(&actor) else {
            return;
        };
        if tag == 0 && !matches!(special, 11 | 51 | 52 | 124) {
            return;
        }
        info.boss_actions_clear = false;
        info.boss_actions.push(BossAction {
            mobj_type,
            special: special as i16,
            tag: tag as i16,
        });
    }

    fn parse_map(&mut self, info: &mut MapInfo, map_name: &str) -> bool {
        let Some(keyword) = self.ident() else {
            return false;
        };
        if !keyword.eq_ignore_ascii_case("map") {
            // Skip an unexpected token to avoid stalling.
            return false;
        }
        let Some(name) = self.ident() else {
            return false;
        };
        let target_lump = name.to_ascii_uppercase();
        if !self.expect_sym('{') {
            // Accept an optional brace on the following token stream.
            while let Some(tok) = self.peek() {
                if matches!(tok, Token::Sym('{')) {
                    break;
                }
                if matches!(tok, Token::Ident(s) if s.eq_ignore_ascii_case("map")) {
                    return false;
                }
                self.pos += 1;
            }
        }
        if self.expect_sym('{') {
            self.pos += 1;
        } else {
            return false;
        }

        let mut parsed = MapInfo {
            present: true,
            ..MapInfo::default()
        };
        let mut had_explicit_next = false;
        while let Some(tok) = self.peek() {
            if matches!(tok, Token::Sym('}')) {
                self.pos += 1;
                break;
            }
            let Some(key) = self.ident() else {
                self.pos += 1;
                continue;
            };
            if !self.expect_sym('=') {
                // Skip malformed property to the next key-ish token.
                continue;
            }
            self.pos += 1;
            match key.to_ascii_lowercase().as_str() {
                "next" => {
                    if let Some(value) = self.ident() {
                        parsed.next = target_from_lump(&value);
                        had_explicit_next |= parsed.next.is_some();
                    } else {
                        self.skip_value();
                    }
                }
                "nextsecret" => {
                    if let Some(value) = self.ident() {
                        parsed.next_secret = target_from_lump(&value);
                    } else {
                        self.skip_value();
                    }
                }
                "intertext" => {
                    parsed.intertext = self.parse_intertext();
                }
                "intertextsecret" => {
                    parsed.intertext_secret = self.parse_intertext();
                }
                "partime" => {
                    parsed.partime_sec = self.parse_int();
                }
                "nointermission" => {
                    parsed.no_intermission = self.parse_bool().unwrap_or(false);
                }
                "endpic" => {
                    let _ = self.ident();
                    parsed.finale = FinaleMode::Art;
                }
                "endcast" => {
                    let value = self.parse_bool().unwrap_or(false);
                    parsed.finale = if value {
                        FinaleMode::Cast
                    } else {
                        FinaleMode::Clear
                    };
                }
                "endbunny" => {
                    let value = self.parse_bool().unwrap_or(false);
                    parsed.finale = if value {
                        FinaleMode::Scroll
                    } else {
                        FinaleMode::Clear
                    };
                }
                "endgame" => {
                    let value = self.parse_bool().unwrap_or(false);
                    parsed.finale = if value {
                        FinaleMode::Standard
                    } else {
                        FinaleMode::Clear
                    };
                }
                "bossaction" => {
                    self.parse_boss_action(&mut parsed);
                }
                _ => {
                    self.skip_value();
                }
            }
        }

        if !had_explicit_next && parsed.finale == FinaleMode::None {
            let upper = target_lump.as_str();
            if upper == "MAP30" {
                parsed.finale = FinaleMode::Cast;
            } else if upper == "E1M8"
                || upper == "E2M8"
                || upper == "E4M8"
            {
                parsed.finale = FinaleMode::Art;
            } else if upper == "E3M8" {
                parsed.finale = FinaleMode::Scroll;
            }
        }
        if !had_explicit_next && parsed.next.is_none() && parsed.finale == FinaleMode::None {
            if let Some(cur) = map_name_to_target(&target_lump) {
                parsed.next = Some(MapTarget {
                    episode: cur.episode,
                    map: cur.map.saturating_add(1),
                });
            }
        }

        if target_lump.eq_ignore_ascii_case(map_name) {
            *info = parsed;
        }
        true
    }
}

/// Parse all map entries in a `UMAPINFO` lump, returning the entry matching
/// `map_name` (or a default non-present entry when there is none).
pub fn parse_map_info(data: &[u8], map_name: &str) -> MapInfo {
    let mut lexer = Lexer::new(data);
    let mut tokens = Vec::new();
    while let Some(tok) = lexer.next_token() {
        tokens.push(tok);
    }
    let mut parser = Parser { tokens, pos: 0 };
    let mut result = MapInfo::default();
    while parser.peek().is_some() {
        let start = parser.pos;
        if !parser.parse_map(&mut result, map_name) {
            if parser.pos == start {
                parser.pos += 1;
            }
        }
    }
    result
}

/// Merge entries from every UMAPINFO lump in load order; later definitions of
/// the same map replace earlier ones.
pub fn parse_map_info_from_lumps<'a, I>(lumps: I, map_name: &str) -> MapInfo
where
    I: IntoIterator<Item = &'a [u8]>,
{
    let mut result = MapInfo::default();
    for data in lumps {
        let parsed = parse_map_info(data, map_name);
        if parsed.present {
            result = parsed;
        }
    }
    result
}

/// Execute one parsed `bossaction` line special.
pub fn execute_boss_action(level: &mut Level, action: BossAction) -> bool {
    let special = action.special as u16;
    if special >= crate::boom::GEN_DOOR_BASE && special < crate::boom::GEN_CEILING_BASE {
        return crate::boom::ev_do_gen_door_special(level, action.special, action.tag, None);
    }
    match special {
        30 => crate::specials::ev_do_floor_by_tag(
            level,
            action.tag,
            crate::specials::FloorType::RaiseToTexture,
        ),
        38 => crate::specials::ev_do_floor_by_tag(
            level,
            action.tag,
            crate::specials::FloorType::LowerFloorToLowest,
        ),
        _ => false,
    }
}
