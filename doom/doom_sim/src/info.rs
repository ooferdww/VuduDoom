//! 1:1 transcription of Vanilla Doom 1.10 `doom_og/info.h` and `doom_og/info.c`.
//!
//! Preserves exact sprite indices, state indices, mobj types, flags, and
//! frame/tic/action tables for bit-exact demo compatibility.

#![allow(non_camel_case_types, dead_code)]

use crate::fixed::FRACUNIT;
use crate::sound::SfxId;

// Vanilla `mobjflag_t` (`doom_og/p_mobj.h`)
pub const MF_SPECIAL: u32 = 1;
pub const MF_SOLID: u32 = 2;
pub const MF_SHOOTABLE: u32 = 4;
pub const MF_NOSECTOR: u32 = 8;
pub const MF_NOBLOCKMAP: u32 = 16;
pub const MF_AMBUSH: u32 = 32;
pub const MF_JUSTHIT: u32 = 64;
pub const MF_JUSTATTACKED: u32 = 128;
pub const MF_SPAWNCEILING: u32 = 256;
pub const MF_NOGRAVITY: u32 = 512;
pub const MF_DROPOFF: u32 = 0x400;
pub const MF_PICKUP: u32 = 0x800;
pub const MF_NOCLIP: u32 = 0x1000;
pub const MF_SLIDE: u32 = 0x2000;
pub const MF_FLOAT: u32 = 0x4000;
pub const MF_TELEPORT: u32 = 0x8000;
pub const MF_MISSILE: u32 = 0x10000;
pub const MF_DROPPED: u32 = 0x20000;
pub const MF_SHADOW: u32 = 0x40000;
pub const MF_NOBLOOD: u32 = 0x80000;
pub const MF_CORPSE: u32 = 0x100000;
pub const MF_INFLOAT: u32 = 0x200000;
pub const MF_COUNTKILL: u32 = 0x400000;
pub const MF_COUNTITEM: u32 = 0x800000;
pub const MF_SKULLFLY: u32 = 0x1000000;
pub const MF_NOTDMATCH: u32 = 0x2000000;
pub const MF_TRANSLATION: u32 = 0xc000000;
pub const MF_TRANSSHIFT: u32 = 26;
/// Boom v2.02 predefined translucency flag (bit 31); renderer-facing only.
pub const MF_TRANSLUCENT: u32 = 0x8000_0000;

pub const FF_FULLBRIGHT: u32 = 0x8000;
pub const FF_FRAMEMASK: u32 = 0x7fff;

pub const NUMSPRITES: usize = 139;
pub const NUMSTATES: usize = 968;
pub const NUMMOBJTYPES: usize = 139;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum SpriteNum {
    SPR_TROO = 0,
    SPR_SHTG = 1,
    SPR_PUNG = 2,
    SPR_PISG = 3,
    SPR_PISF = 4,
    SPR_SHTF = 5,
    SPR_SHT2 = 6,
    SPR_CHGG = 7,
    SPR_CHGF = 8,
    SPR_MISG = 9,
    SPR_MISF = 10,
    SPR_SAWG = 11,
    SPR_PLSG = 12,
    SPR_PLSF = 13,
    SPR_BFGG = 14,
    SPR_BFGF = 15,
    SPR_BLUD = 16,
    SPR_PUFF = 17,
    SPR_BAL1 = 18,
    SPR_BAL2 = 19,
    SPR_PLSS = 20,
    SPR_PLSE = 21,
    SPR_MISL = 22,
    SPR_BFS1 = 23,
    SPR_BFE1 = 24,
    SPR_BFE2 = 25,
    SPR_TFOG = 26,
    SPR_IFOG = 27,
    SPR_PLAY = 28,
    SPR_POSS = 29,
    SPR_SPOS = 30,
    SPR_VILE = 31,
    SPR_FIRE = 32,
    SPR_FATB = 33,
    SPR_FBXP = 34,
    SPR_SKEL = 35,
    SPR_MANF = 36,
    SPR_FATT = 37,
    SPR_CPOS = 38,
    SPR_SARG = 39,
    SPR_HEAD = 40,
    SPR_BAL7 = 41,
    SPR_BOSS = 42,
    SPR_BOS2 = 43,
    SPR_SKUL = 44,
    SPR_SPID = 45,
    SPR_BSPI = 46,
    SPR_APLS = 47,
    SPR_APBX = 48,
    SPR_CYBR = 49,
    SPR_PAIN = 50,
    SPR_SSWV = 51,
    SPR_KEEN = 52,
    SPR_BBRN = 53,
    SPR_BOSF = 54,
    SPR_ARM1 = 55,
    SPR_ARM2 = 56,
    SPR_BAR1 = 57,
    SPR_BEXP = 58,
    SPR_FCAN = 59,
    SPR_BON1 = 60,
    SPR_BON2 = 61,
    SPR_BKEY = 62,
    SPR_RKEY = 63,
    SPR_YKEY = 64,
    SPR_BSKU = 65,
    SPR_RSKU = 66,
    SPR_YSKU = 67,
    SPR_STIM = 68,
    SPR_MEDI = 69,
    SPR_SOUL = 70,
    SPR_PINV = 71,
    SPR_PSTR = 72,
    SPR_PINS = 73,
    SPR_MEGA = 74,
    SPR_SUIT = 75,
    SPR_PMAP = 76,
    SPR_PVIS = 77,
    SPR_CLIP = 78,
    SPR_AMMO = 79,
    SPR_ROCK = 80,
    SPR_BROK = 81,
    SPR_CELL = 82,
    SPR_CELP = 83,
    SPR_SHEL = 84,
    SPR_SBOX = 85,
    SPR_BPAK = 86,
    SPR_BFUG = 87,
    SPR_MGUN = 88,
    SPR_CSAW = 89,
    SPR_LAUN = 90,
    SPR_PLAS = 91,
    SPR_SHOT = 92,
    SPR_SGN2 = 93,
    SPR_COLU = 94,
    SPR_SMT2 = 95,
    SPR_GOR1 = 96,
    SPR_POL2 = 97,
    SPR_POL5 = 98,
    SPR_POL4 = 99,
    SPR_POL3 = 100,
    SPR_POL1 = 101,
    SPR_POL6 = 102,
    SPR_GOR2 = 103,
    SPR_GOR3 = 104,
    SPR_GOR4 = 105,
    SPR_GOR5 = 106,
    SPR_SMIT = 107,
    SPR_COL1 = 108,
    SPR_COL2 = 109,
    SPR_COL3 = 110,
    SPR_COL4 = 111,
    SPR_CAND = 112,
    SPR_CBRA = 113,
    SPR_COL6 = 114,
    SPR_TRE1 = 115,
    SPR_TRE2 = 116,
    SPR_ELEC = 117,
    SPR_CEYE = 118,
    SPR_FSKU = 119,
    SPR_COL5 = 120,
    SPR_TBLU = 121,
    SPR_TGRN = 122,
    SPR_TRED = 123,
    SPR_SMBT = 124,
    SPR_SMGT = 125,
    SPR_SMRT = 126,
    SPR_HDB1 = 127,
    SPR_HDB2 = 128,
    SPR_HDB3 = 129,
    SPR_HDB4 = 130,
    SPR_HDB5 = 131,
    SPR_HDB6 = 132,
    SPR_POB1 = 133,
    SPR_POB2 = 134,
    SPR_BRS1 = 135,
    SPR_TLMP = 136,
    SPR_TLP2 = 137,
    /// Boom v2.02 invisible sprite (`SPR_TNT1`, index 138).
    SPR_TNT1 = 138,
}

pub const SPRNAMES: [[u8; 4]; NUMSPRITES] = [
    *b"TROO",
    *b"SHTG",
    *b"PUNG",
    *b"PISG",
    *b"PISF",
    *b"SHTF",
    *b"SHT2",
    *b"CHGG",
    *b"CHGF",
    *b"MISG",
    *b"MISF",
    *b"SAWG",
    *b"PLSG",
    *b"PLSF",
    *b"BFGG",
    *b"BFGF",
    *b"BLUD",
    *b"PUFF",
    *b"BAL1",
    *b"BAL2",
    *b"PLSS",
    *b"PLSE",
    *b"MISL",
    *b"BFS1",
    *b"BFE1",
    *b"BFE2",
    *b"TFOG",
    *b"IFOG",
    *b"PLAY",
    *b"POSS",
    *b"SPOS",
    *b"VILE",
    *b"FIRE",
    *b"FATB",
    *b"FBXP",
    *b"SKEL",
    *b"MANF",
    *b"FATT",
    *b"CPOS",
    *b"SARG",
    *b"HEAD",
    *b"BAL7",
    *b"BOSS",
    *b"BOS2",
    *b"SKUL",
    *b"SPID",
    *b"BSPI",
    *b"APLS",
    *b"APBX",
    *b"CYBR",
    *b"PAIN",
    *b"SSWV",
    *b"KEEN",
    *b"BBRN",
    *b"BOSF",
    *b"ARM1",
    *b"ARM2",
    *b"BAR1",
    *b"BEXP",
    *b"FCAN",
    *b"BON1",
    *b"BON2",
    *b"BKEY",
    *b"RKEY",
    *b"YKEY",
    *b"BSKU",
    *b"RSKU",
    *b"YSKU",
    *b"STIM",
    *b"MEDI",
    *b"SOUL",
    *b"PINV",
    *b"PSTR",
    *b"PINS",
    *b"MEGA",
    *b"SUIT",
    *b"PMAP",
    *b"PVIS",
    *b"CLIP",
    *b"AMMO",
    *b"ROCK",
    *b"BROK",
    *b"CELL",
    *b"CELP",
    *b"SHEL",
    *b"SBOX",
    *b"BPAK",
    *b"BFUG",
    *b"MGUN",
    *b"CSAW",
    *b"LAUN",
    *b"PLAS",
    *b"SHOT",
    *b"SGN2",
    *b"COLU",
    *b"SMT2",
    *b"GOR1",
    *b"POL2",
    *b"POL5",
    *b"POL4",
    *b"POL3",
    *b"POL1",
    *b"POL6",
    *b"GOR2",
    *b"GOR3",
    *b"GOR4",
    *b"GOR5",
    *b"SMIT",
    *b"COL1",
    *b"COL2",
    *b"COL3",
    *b"COL4",
    *b"CAND",
    *b"CBRA",
    *b"COL6",
    *b"TRE1",
    *b"TRE2",
    *b"ELEC",
    *b"CEYE",
    *b"FSKU",
    *b"COL5",
    *b"TBLU",
    *b"TGRN",
    *b"TRED",
    *b"SMBT",
    *b"SMGT",
    *b"SMRT",
    *b"HDB1",
    *b"HDB2",
    *b"HDB3",
    *b"HDB4",
    *b"HDB5",
    *b"HDB6",
    *b"POB1",
    *b"POB2",
    *b"BRS1",
    *b"TLMP",
    *b"TLP2",
    *b"TNT1",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum StateNum {
    S_NULL = 0,
    S_LIGHTDONE = 1,
    S_PUNCH = 2,
    S_PUNCHDOWN = 3,
    S_PUNCHUP = 4,
    S_PUNCH1 = 5,
    S_PUNCH2 = 6,
    S_PUNCH3 = 7,
    S_PUNCH4 = 8,
    S_PUNCH5 = 9,
    S_PISTOL = 10,
    S_PISTOLDOWN = 11,
    S_PISTOLUP = 12,
    S_PISTOL1 = 13,
    S_PISTOL2 = 14,
    S_PISTOL3 = 15,
    S_PISTOL4 = 16,
    S_PISTOLFLASH = 17,
    S_SGUN = 18,
    S_SGUNDOWN = 19,
    S_SGUNUP = 20,
    S_SGUN1 = 21,
    S_SGUN2 = 22,
    S_SGUN3 = 23,
    S_SGUN4 = 24,
    S_SGUN5 = 25,
    S_SGUN6 = 26,
    S_SGUN7 = 27,
    S_SGUN8 = 28,
    S_SGUN9 = 29,
    S_SGUNFLASH1 = 30,
    S_SGUNFLASH2 = 31,
    S_DSGUN = 32,
    S_DSGUNDOWN = 33,
    S_DSGUNUP = 34,
    S_DSGUN1 = 35,
    S_DSGUN2 = 36,
    S_DSGUN3 = 37,
    S_DSGUN4 = 38,
    S_DSGUN5 = 39,
    S_DSGUN6 = 40,
    S_DSGUN7 = 41,
    S_DSGUN8 = 42,
    S_DSGUN9 = 43,
    S_DSGUN10 = 44,
    S_DSNR1 = 45,
    S_DSNR2 = 46,
    S_DSGUNFLASH1 = 47,
    S_DSGUNFLASH2 = 48,
    S_CHAIN = 49,
    S_CHAINDOWN = 50,
    S_CHAINUP = 51,
    S_CHAIN1 = 52,
    S_CHAIN2 = 53,
    S_CHAIN3 = 54,
    S_CHAINFLASH1 = 55,
    S_CHAINFLASH2 = 56,
    S_MISSILE = 57,
    S_MISSILEDOWN = 58,
    S_MISSILEUP = 59,
    S_MISSILE1 = 60,
    S_MISSILE2 = 61,
    S_MISSILE3 = 62,
    S_MISSILEFLASH1 = 63,
    S_MISSILEFLASH2 = 64,
    S_MISSILEFLASH3 = 65,
    S_MISSILEFLASH4 = 66,
    S_SAW = 67,
    S_SAWB = 68,
    S_SAWDOWN = 69,
    S_SAWUP = 70,
    S_SAW1 = 71,
    S_SAW2 = 72,
    S_SAW3 = 73,
    S_PLASMA = 74,
    S_PLASMADOWN = 75,
    S_PLASMAUP = 76,
    S_PLASMA1 = 77,
    S_PLASMA2 = 78,
    S_PLASMAFLASH1 = 79,
    S_PLASMAFLASH2 = 80,
    S_BFG = 81,
    S_BFGDOWN = 82,
    S_BFGUP = 83,
    S_BFG1 = 84,
    S_BFG2 = 85,
    S_BFG3 = 86,
    S_BFG4 = 87,
    S_BFGFLASH1 = 88,
    S_BFGFLASH2 = 89,
    S_BLOOD1 = 90,
    S_BLOOD2 = 91,
    S_BLOOD3 = 92,
    S_PUFF1 = 93,
    S_PUFF2 = 94,
    S_PUFF3 = 95,
    S_PUFF4 = 96,
    S_TBALL1 = 97,
    S_TBALL2 = 98,
    S_TBALLX1 = 99,
    S_TBALLX2 = 100,
    S_TBALLX3 = 101,
    S_RBALL1 = 102,
    S_RBALL2 = 103,
    S_RBALLX1 = 104,
    S_RBALLX2 = 105,
    S_RBALLX3 = 106,
    S_PLASBALL = 107,
    S_PLASBALL2 = 108,
    S_PLASEXP = 109,
    S_PLASEXP2 = 110,
    S_PLASEXP3 = 111,
    S_PLASEXP4 = 112,
    S_PLASEXP5 = 113,
    S_ROCKET = 114,
    S_BFGSHOT = 115,
    S_BFGSHOT2 = 116,
    S_BFGLAND = 117,
    S_BFGLAND2 = 118,
    S_BFGLAND3 = 119,
    S_BFGLAND4 = 120,
    S_BFGLAND5 = 121,
    S_BFGLAND6 = 122,
    S_BFGEXP = 123,
    S_BFGEXP2 = 124,
    S_BFGEXP3 = 125,
    S_BFGEXP4 = 126,
    S_EXPLODE1 = 127,
    S_EXPLODE2 = 128,
    S_EXPLODE3 = 129,
    S_TFOG = 130,
    S_TFOG01 = 131,
    S_TFOG02 = 132,
    S_TFOG2 = 133,
    S_TFOG3 = 134,
    S_TFOG4 = 135,
    S_TFOG5 = 136,
    S_TFOG6 = 137,
    S_TFOG7 = 138,
    S_TFOG8 = 139,
    S_TFOG9 = 140,
    S_TFOG10 = 141,
    S_IFOG = 142,
    S_IFOG01 = 143,
    S_IFOG02 = 144,
    S_IFOG2 = 145,
    S_IFOG3 = 146,
    S_IFOG4 = 147,
    S_IFOG5 = 148,
    S_PLAY = 149,
    S_PLAY_RUN1 = 150,
    S_PLAY_RUN2 = 151,
    S_PLAY_RUN3 = 152,
    S_PLAY_RUN4 = 153,
    S_PLAY_ATK1 = 154,
    S_PLAY_ATK2 = 155,
    S_PLAY_PAIN = 156,
    S_PLAY_PAIN2 = 157,
    S_PLAY_DIE1 = 158,
    S_PLAY_DIE2 = 159,
    S_PLAY_DIE3 = 160,
    S_PLAY_DIE4 = 161,
    S_PLAY_DIE5 = 162,
    S_PLAY_DIE6 = 163,
    S_PLAY_DIE7 = 164,
    S_PLAY_XDIE1 = 165,
    S_PLAY_XDIE2 = 166,
    S_PLAY_XDIE3 = 167,
    S_PLAY_XDIE4 = 168,
    S_PLAY_XDIE5 = 169,
    S_PLAY_XDIE6 = 170,
    S_PLAY_XDIE7 = 171,
    S_PLAY_XDIE8 = 172,
    S_PLAY_XDIE9 = 173,
    S_POSS_STND = 174,
    S_POSS_STND2 = 175,
    S_POSS_RUN1 = 176,
    S_POSS_RUN2 = 177,
    S_POSS_RUN3 = 178,
    S_POSS_RUN4 = 179,
    S_POSS_RUN5 = 180,
    S_POSS_RUN6 = 181,
    S_POSS_RUN7 = 182,
    S_POSS_RUN8 = 183,
    S_POSS_ATK1 = 184,
    S_POSS_ATK2 = 185,
    S_POSS_ATK3 = 186,
    S_POSS_PAIN = 187,
    S_POSS_PAIN2 = 188,
    S_POSS_DIE1 = 189,
    S_POSS_DIE2 = 190,
    S_POSS_DIE3 = 191,
    S_POSS_DIE4 = 192,
    S_POSS_DIE5 = 193,
    S_POSS_XDIE1 = 194,
    S_POSS_XDIE2 = 195,
    S_POSS_XDIE3 = 196,
    S_POSS_XDIE4 = 197,
    S_POSS_XDIE5 = 198,
    S_POSS_XDIE6 = 199,
    S_POSS_XDIE7 = 200,
    S_POSS_XDIE8 = 201,
    S_POSS_XDIE9 = 202,
    S_POSS_RAISE1 = 203,
    S_POSS_RAISE2 = 204,
    S_POSS_RAISE3 = 205,
    S_POSS_RAISE4 = 206,
    S_SPOS_STND = 207,
    S_SPOS_STND2 = 208,
    S_SPOS_RUN1 = 209,
    S_SPOS_RUN2 = 210,
    S_SPOS_RUN3 = 211,
    S_SPOS_RUN4 = 212,
    S_SPOS_RUN5 = 213,
    S_SPOS_RUN6 = 214,
    S_SPOS_RUN7 = 215,
    S_SPOS_RUN8 = 216,
    S_SPOS_ATK1 = 217,
    S_SPOS_ATK2 = 218,
    S_SPOS_ATK3 = 219,
    S_SPOS_PAIN = 220,
    S_SPOS_PAIN2 = 221,
    S_SPOS_DIE1 = 222,
    S_SPOS_DIE2 = 223,
    S_SPOS_DIE3 = 224,
    S_SPOS_DIE4 = 225,
    S_SPOS_DIE5 = 226,
    S_SPOS_XDIE1 = 227,
    S_SPOS_XDIE2 = 228,
    S_SPOS_XDIE3 = 229,
    S_SPOS_XDIE4 = 230,
    S_SPOS_XDIE5 = 231,
    S_SPOS_XDIE6 = 232,
    S_SPOS_XDIE7 = 233,
    S_SPOS_XDIE8 = 234,
    S_SPOS_XDIE9 = 235,
    S_SPOS_RAISE1 = 236,
    S_SPOS_RAISE2 = 237,
    S_SPOS_RAISE3 = 238,
    S_SPOS_RAISE4 = 239,
    S_SPOS_RAISE5 = 240,
    S_VILE_STND = 241,
    S_VILE_STND2 = 242,
    S_VILE_RUN1 = 243,
    S_VILE_RUN2 = 244,
    S_VILE_RUN3 = 245,
    S_VILE_RUN4 = 246,
    S_VILE_RUN5 = 247,
    S_VILE_RUN6 = 248,
    S_VILE_RUN7 = 249,
    S_VILE_RUN8 = 250,
    S_VILE_RUN9 = 251,
    S_VILE_RUN10 = 252,
    S_VILE_RUN11 = 253,
    S_VILE_RUN12 = 254,
    S_VILE_ATK1 = 255,
    S_VILE_ATK2 = 256,
    S_VILE_ATK3 = 257,
    S_VILE_ATK4 = 258,
    S_VILE_ATK5 = 259,
    S_VILE_ATK6 = 260,
    S_VILE_ATK7 = 261,
    S_VILE_ATK8 = 262,
    S_VILE_ATK9 = 263,
    S_VILE_ATK10 = 264,
    S_VILE_ATK11 = 265,
    S_VILE_HEAL1 = 266,
    S_VILE_HEAL2 = 267,
    S_VILE_HEAL3 = 268,
    S_VILE_PAIN = 269,
    S_VILE_PAIN2 = 270,
    S_VILE_DIE1 = 271,
    S_VILE_DIE2 = 272,
    S_VILE_DIE3 = 273,
    S_VILE_DIE4 = 274,
    S_VILE_DIE5 = 275,
    S_VILE_DIE6 = 276,
    S_VILE_DIE7 = 277,
    S_VILE_DIE8 = 278,
    S_VILE_DIE9 = 279,
    S_VILE_DIE10 = 280,
    S_FIRE1 = 281,
    S_FIRE2 = 282,
    S_FIRE3 = 283,
    S_FIRE4 = 284,
    S_FIRE5 = 285,
    S_FIRE6 = 286,
    S_FIRE7 = 287,
    S_FIRE8 = 288,
    S_FIRE9 = 289,
    S_FIRE10 = 290,
    S_FIRE11 = 291,
    S_FIRE12 = 292,
    S_FIRE13 = 293,
    S_FIRE14 = 294,
    S_FIRE15 = 295,
    S_FIRE16 = 296,
    S_FIRE17 = 297,
    S_FIRE18 = 298,
    S_FIRE19 = 299,
    S_FIRE20 = 300,
    S_FIRE21 = 301,
    S_FIRE22 = 302,
    S_FIRE23 = 303,
    S_FIRE24 = 304,
    S_FIRE25 = 305,
    S_FIRE26 = 306,
    S_FIRE27 = 307,
    S_FIRE28 = 308,
    S_FIRE29 = 309,
    S_FIRE30 = 310,
    S_SMOKE1 = 311,
    S_SMOKE2 = 312,
    S_SMOKE3 = 313,
    S_SMOKE4 = 314,
    S_SMOKE5 = 315,
    S_TRACER = 316,
    S_TRACER2 = 317,
    S_TRACEEXP1 = 318,
    S_TRACEEXP2 = 319,
    S_TRACEEXP3 = 320,
    S_SKEL_STND = 321,
    S_SKEL_STND2 = 322,
    S_SKEL_RUN1 = 323,
    S_SKEL_RUN2 = 324,
    S_SKEL_RUN3 = 325,
    S_SKEL_RUN4 = 326,
    S_SKEL_RUN5 = 327,
    S_SKEL_RUN6 = 328,
    S_SKEL_RUN7 = 329,
    S_SKEL_RUN8 = 330,
    S_SKEL_RUN9 = 331,
    S_SKEL_RUN10 = 332,
    S_SKEL_RUN11 = 333,
    S_SKEL_RUN12 = 334,
    S_SKEL_FIST1 = 335,
    S_SKEL_FIST2 = 336,
    S_SKEL_FIST3 = 337,
    S_SKEL_FIST4 = 338,
    S_SKEL_MISS1 = 339,
    S_SKEL_MISS2 = 340,
    S_SKEL_MISS3 = 341,
    S_SKEL_MISS4 = 342,
    S_SKEL_PAIN = 343,
    S_SKEL_PAIN2 = 344,
    S_SKEL_DIE1 = 345,
    S_SKEL_DIE2 = 346,
    S_SKEL_DIE3 = 347,
    S_SKEL_DIE4 = 348,
    S_SKEL_DIE5 = 349,
    S_SKEL_DIE6 = 350,
    S_SKEL_RAISE1 = 351,
    S_SKEL_RAISE2 = 352,
    S_SKEL_RAISE3 = 353,
    S_SKEL_RAISE4 = 354,
    S_SKEL_RAISE5 = 355,
    S_SKEL_RAISE6 = 356,
    S_FATSHOT1 = 357,
    S_FATSHOT2 = 358,
    S_FATSHOTX1 = 359,
    S_FATSHOTX2 = 360,
    S_FATSHOTX3 = 361,
    S_FATT_STND = 362,
    S_FATT_STND2 = 363,
    S_FATT_RUN1 = 364,
    S_FATT_RUN2 = 365,
    S_FATT_RUN3 = 366,
    S_FATT_RUN4 = 367,
    S_FATT_RUN5 = 368,
    S_FATT_RUN6 = 369,
    S_FATT_RUN7 = 370,
    S_FATT_RUN8 = 371,
    S_FATT_RUN9 = 372,
    S_FATT_RUN10 = 373,
    S_FATT_RUN11 = 374,
    S_FATT_RUN12 = 375,
    S_FATT_ATK1 = 376,
    S_FATT_ATK2 = 377,
    S_FATT_ATK3 = 378,
    S_FATT_ATK4 = 379,
    S_FATT_ATK5 = 380,
    S_FATT_ATK6 = 381,
    S_FATT_ATK7 = 382,
    S_FATT_ATK8 = 383,
    S_FATT_ATK9 = 384,
    S_FATT_ATK10 = 385,
    S_FATT_PAIN = 386,
    S_FATT_PAIN2 = 387,
    S_FATT_DIE1 = 388,
    S_FATT_DIE2 = 389,
    S_FATT_DIE3 = 390,
    S_FATT_DIE4 = 391,
    S_FATT_DIE5 = 392,
    S_FATT_DIE6 = 393,
    S_FATT_DIE7 = 394,
    S_FATT_DIE8 = 395,
    S_FATT_DIE9 = 396,
    S_FATT_DIE10 = 397,
    S_FATT_RAISE1 = 398,
    S_FATT_RAISE2 = 399,
    S_FATT_RAISE3 = 400,
    S_FATT_RAISE4 = 401,
    S_FATT_RAISE5 = 402,
    S_FATT_RAISE6 = 403,
    S_FATT_RAISE7 = 404,
    S_FATT_RAISE8 = 405,
    S_CPOS_STND = 406,
    S_CPOS_STND2 = 407,
    S_CPOS_RUN1 = 408,
    S_CPOS_RUN2 = 409,
    S_CPOS_RUN3 = 410,
    S_CPOS_RUN4 = 411,
    S_CPOS_RUN5 = 412,
    S_CPOS_RUN6 = 413,
    S_CPOS_RUN7 = 414,
    S_CPOS_RUN8 = 415,
    S_CPOS_ATK1 = 416,
    S_CPOS_ATK2 = 417,
    S_CPOS_ATK3 = 418,
    S_CPOS_ATK4 = 419,
    S_CPOS_PAIN = 420,
    S_CPOS_PAIN2 = 421,
    S_CPOS_DIE1 = 422,
    S_CPOS_DIE2 = 423,
    S_CPOS_DIE3 = 424,
    S_CPOS_DIE4 = 425,
    S_CPOS_DIE5 = 426,
    S_CPOS_DIE6 = 427,
    S_CPOS_DIE7 = 428,
    S_CPOS_XDIE1 = 429,
    S_CPOS_XDIE2 = 430,
    S_CPOS_XDIE3 = 431,
    S_CPOS_XDIE4 = 432,
    S_CPOS_XDIE5 = 433,
    S_CPOS_XDIE6 = 434,
    S_CPOS_RAISE1 = 435,
    S_CPOS_RAISE2 = 436,
    S_CPOS_RAISE3 = 437,
    S_CPOS_RAISE4 = 438,
    S_CPOS_RAISE5 = 439,
    S_CPOS_RAISE6 = 440,
    S_CPOS_RAISE7 = 441,
    S_TROO_STND = 442,
    S_TROO_STND2 = 443,
    S_TROO_RUN1 = 444,
    S_TROO_RUN2 = 445,
    S_TROO_RUN3 = 446,
    S_TROO_RUN4 = 447,
    S_TROO_RUN5 = 448,
    S_TROO_RUN6 = 449,
    S_TROO_RUN7 = 450,
    S_TROO_RUN8 = 451,
    S_TROO_ATK1 = 452,
    S_TROO_ATK2 = 453,
    S_TROO_ATK3 = 454,
    S_TROO_PAIN = 455,
    S_TROO_PAIN2 = 456,
    S_TROO_DIE1 = 457,
    S_TROO_DIE2 = 458,
    S_TROO_DIE3 = 459,
    S_TROO_DIE4 = 460,
    S_TROO_DIE5 = 461,
    S_TROO_XDIE1 = 462,
    S_TROO_XDIE2 = 463,
    S_TROO_XDIE3 = 464,
    S_TROO_XDIE4 = 465,
    S_TROO_XDIE5 = 466,
    S_TROO_XDIE6 = 467,
    S_TROO_XDIE7 = 468,
    S_TROO_XDIE8 = 469,
    S_TROO_RAISE1 = 470,
    S_TROO_RAISE2 = 471,
    S_TROO_RAISE3 = 472,
    S_TROO_RAISE4 = 473,
    S_TROO_RAISE5 = 474,
    S_SARG_STND = 475,
    S_SARG_STND2 = 476,
    S_SARG_RUN1 = 477,
    S_SARG_RUN2 = 478,
    S_SARG_RUN3 = 479,
    S_SARG_RUN4 = 480,
    S_SARG_RUN5 = 481,
    S_SARG_RUN6 = 482,
    S_SARG_RUN7 = 483,
    S_SARG_RUN8 = 484,
    S_SARG_ATK1 = 485,
    S_SARG_ATK2 = 486,
    S_SARG_ATK3 = 487,
    S_SARG_PAIN = 488,
    S_SARG_PAIN2 = 489,
    S_SARG_DIE1 = 490,
    S_SARG_DIE2 = 491,
    S_SARG_DIE3 = 492,
    S_SARG_DIE4 = 493,
    S_SARG_DIE5 = 494,
    S_SARG_DIE6 = 495,
    S_SARG_RAISE1 = 496,
    S_SARG_RAISE2 = 497,
    S_SARG_RAISE3 = 498,
    S_SARG_RAISE4 = 499,
    S_SARG_RAISE5 = 500,
    S_SARG_RAISE6 = 501,
    S_HEAD_STND = 502,
    S_HEAD_RUN1 = 503,
    S_HEAD_ATK1 = 504,
    S_HEAD_ATK2 = 505,
    S_HEAD_ATK3 = 506,
    S_HEAD_PAIN = 507,
    S_HEAD_PAIN2 = 508,
    S_HEAD_PAIN3 = 509,
    S_HEAD_DIE1 = 510,
    S_HEAD_DIE2 = 511,
    S_HEAD_DIE3 = 512,
    S_HEAD_DIE4 = 513,
    S_HEAD_DIE5 = 514,
    S_HEAD_DIE6 = 515,
    S_HEAD_RAISE1 = 516,
    S_HEAD_RAISE2 = 517,
    S_HEAD_RAISE3 = 518,
    S_HEAD_RAISE4 = 519,
    S_HEAD_RAISE5 = 520,
    S_HEAD_RAISE6 = 521,
    S_BRBALL1 = 522,
    S_BRBALL2 = 523,
    S_BRBALLX1 = 524,
    S_BRBALLX2 = 525,
    S_BRBALLX3 = 526,
    S_BOSS_STND = 527,
    S_BOSS_STND2 = 528,
    S_BOSS_RUN1 = 529,
    S_BOSS_RUN2 = 530,
    S_BOSS_RUN3 = 531,
    S_BOSS_RUN4 = 532,
    S_BOSS_RUN5 = 533,
    S_BOSS_RUN6 = 534,
    S_BOSS_RUN7 = 535,
    S_BOSS_RUN8 = 536,
    S_BOSS_ATK1 = 537,
    S_BOSS_ATK2 = 538,
    S_BOSS_ATK3 = 539,
    S_BOSS_PAIN = 540,
    S_BOSS_PAIN2 = 541,
    S_BOSS_DIE1 = 542,
    S_BOSS_DIE2 = 543,
    S_BOSS_DIE3 = 544,
    S_BOSS_DIE4 = 545,
    S_BOSS_DIE5 = 546,
    S_BOSS_DIE6 = 547,
    S_BOSS_DIE7 = 548,
    S_BOSS_RAISE1 = 549,
    S_BOSS_RAISE2 = 550,
    S_BOSS_RAISE3 = 551,
    S_BOSS_RAISE4 = 552,
    S_BOSS_RAISE5 = 553,
    S_BOSS_RAISE6 = 554,
    S_BOSS_RAISE7 = 555,
    S_BOS2_STND = 556,
    S_BOS2_STND2 = 557,
    S_BOS2_RUN1 = 558,
    S_BOS2_RUN2 = 559,
    S_BOS2_RUN3 = 560,
    S_BOS2_RUN4 = 561,
    S_BOS2_RUN5 = 562,
    S_BOS2_RUN6 = 563,
    S_BOS2_RUN7 = 564,
    S_BOS2_RUN8 = 565,
    S_BOS2_ATK1 = 566,
    S_BOS2_ATK2 = 567,
    S_BOS2_ATK3 = 568,
    S_BOS2_PAIN = 569,
    S_BOS2_PAIN2 = 570,
    S_BOS2_DIE1 = 571,
    S_BOS2_DIE2 = 572,
    S_BOS2_DIE3 = 573,
    S_BOS2_DIE4 = 574,
    S_BOS2_DIE5 = 575,
    S_BOS2_DIE6 = 576,
    S_BOS2_DIE7 = 577,
    S_BOS2_RAISE1 = 578,
    S_BOS2_RAISE2 = 579,
    S_BOS2_RAISE3 = 580,
    S_BOS2_RAISE4 = 581,
    S_BOS2_RAISE5 = 582,
    S_BOS2_RAISE6 = 583,
    S_BOS2_RAISE7 = 584,
    S_SKULL_STND = 585,
    S_SKULL_STND2 = 586,
    S_SKULL_RUN1 = 587,
    S_SKULL_RUN2 = 588,
    S_SKULL_ATK1 = 589,
    S_SKULL_ATK2 = 590,
    S_SKULL_ATK3 = 591,
    S_SKULL_ATK4 = 592,
    S_SKULL_PAIN = 593,
    S_SKULL_PAIN2 = 594,
    S_SKULL_DIE1 = 595,
    S_SKULL_DIE2 = 596,
    S_SKULL_DIE3 = 597,
    S_SKULL_DIE4 = 598,
    S_SKULL_DIE5 = 599,
    S_SKULL_DIE6 = 600,
    S_SPID_STND = 601,
    S_SPID_STND2 = 602,
    S_SPID_RUN1 = 603,
    S_SPID_RUN2 = 604,
    S_SPID_RUN3 = 605,
    S_SPID_RUN4 = 606,
    S_SPID_RUN5 = 607,
    S_SPID_RUN6 = 608,
    S_SPID_RUN7 = 609,
    S_SPID_RUN8 = 610,
    S_SPID_RUN9 = 611,
    S_SPID_RUN10 = 612,
    S_SPID_RUN11 = 613,
    S_SPID_RUN12 = 614,
    S_SPID_ATK1 = 615,
    S_SPID_ATK2 = 616,
    S_SPID_ATK3 = 617,
    S_SPID_ATK4 = 618,
    S_SPID_PAIN = 619,
    S_SPID_PAIN2 = 620,
    S_SPID_DIE1 = 621,
    S_SPID_DIE2 = 622,
    S_SPID_DIE3 = 623,
    S_SPID_DIE4 = 624,
    S_SPID_DIE5 = 625,
    S_SPID_DIE6 = 626,
    S_SPID_DIE7 = 627,
    S_SPID_DIE8 = 628,
    S_SPID_DIE9 = 629,
    S_SPID_DIE10 = 630,
    S_SPID_DIE11 = 631,
    S_BSPI_STND = 632,
    S_BSPI_STND2 = 633,
    S_BSPI_SIGHT = 634,
    S_BSPI_RUN1 = 635,
    S_BSPI_RUN2 = 636,
    S_BSPI_RUN3 = 637,
    S_BSPI_RUN4 = 638,
    S_BSPI_RUN5 = 639,
    S_BSPI_RUN6 = 640,
    S_BSPI_RUN7 = 641,
    S_BSPI_RUN8 = 642,
    S_BSPI_RUN9 = 643,
    S_BSPI_RUN10 = 644,
    S_BSPI_RUN11 = 645,
    S_BSPI_RUN12 = 646,
    S_BSPI_ATK1 = 647,
    S_BSPI_ATK2 = 648,
    S_BSPI_ATK3 = 649,
    S_BSPI_ATK4 = 650,
    S_BSPI_PAIN = 651,
    S_BSPI_PAIN2 = 652,
    S_BSPI_DIE1 = 653,
    S_BSPI_DIE2 = 654,
    S_BSPI_DIE3 = 655,
    S_BSPI_DIE4 = 656,
    S_BSPI_DIE5 = 657,
    S_BSPI_DIE6 = 658,
    S_BSPI_DIE7 = 659,
    S_BSPI_RAISE1 = 660,
    S_BSPI_RAISE2 = 661,
    S_BSPI_RAISE3 = 662,
    S_BSPI_RAISE4 = 663,
    S_BSPI_RAISE5 = 664,
    S_BSPI_RAISE6 = 665,
    S_BSPI_RAISE7 = 666,
    S_ARACH_PLAZ = 667,
    S_ARACH_PLAZ2 = 668,
    S_ARACH_PLEX = 669,
    S_ARACH_PLEX2 = 670,
    S_ARACH_PLEX3 = 671,
    S_ARACH_PLEX4 = 672,
    S_ARACH_PLEX5 = 673,
    S_CYBER_STND = 674,
    S_CYBER_STND2 = 675,
    S_CYBER_RUN1 = 676,
    S_CYBER_RUN2 = 677,
    S_CYBER_RUN3 = 678,
    S_CYBER_RUN4 = 679,
    S_CYBER_RUN5 = 680,
    S_CYBER_RUN6 = 681,
    S_CYBER_RUN7 = 682,
    S_CYBER_RUN8 = 683,
    S_CYBER_ATK1 = 684,
    S_CYBER_ATK2 = 685,
    S_CYBER_ATK3 = 686,
    S_CYBER_ATK4 = 687,
    S_CYBER_ATK5 = 688,
    S_CYBER_ATK6 = 689,
    S_CYBER_PAIN = 690,
    S_CYBER_DIE1 = 691,
    S_CYBER_DIE2 = 692,
    S_CYBER_DIE3 = 693,
    S_CYBER_DIE4 = 694,
    S_CYBER_DIE5 = 695,
    S_CYBER_DIE6 = 696,
    S_CYBER_DIE7 = 697,
    S_CYBER_DIE8 = 698,
    S_CYBER_DIE9 = 699,
    S_CYBER_DIE10 = 700,
    S_PAIN_STND = 701,
    S_PAIN_RUN1 = 702,
    S_PAIN_RUN2 = 703,
    S_PAIN_RUN3 = 704,
    S_PAIN_RUN4 = 705,
    S_PAIN_RUN5 = 706,
    S_PAIN_RUN6 = 707,
    S_PAIN_ATK1 = 708,
    S_PAIN_ATK2 = 709,
    S_PAIN_ATK3 = 710,
    S_PAIN_ATK4 = 711,
    S_PAIN_PAIN = 712,
    S_PAIN_PAIN2 = 713,
    S_PAIN_DIE1 = 714,
    S_PAIN_DIE2 = 715,
    S_PAIN_DIE3 = 716,
    S_PAIN_DIE4 = 717,
    S_PAIN_DIE5 = 718,
    S_PAIN_DIE6 = 719,
    S_PAIN_RAISE1 = 720,
    S_PAIN_RAISE2 = 721,
    S_PAIN_RAISE3 = 722,
    S_PAIN_RAISE4 = 723,
    S_PAIN_RAISE5 = 724,
    S_PAIN_RAISE6 = 725,
    S_SSWV_STND = 726,
    S_SSWV_STND2 = 727,
    S_SSWV_RUN1 = 728,
    S_SSWV_RUN2 = 729,
    S_SSWV_RUN3 = 730,
    S_SSWV_RUN4 = 731,
    S_SSWV_RUN5 = 732,
    S_SSWV_RUN6 = 733,
    S_SSWV_RUN7 = 734,
    S_SSWV_RUN8 = 735,
    S_SSWV_ATK1 = 736,
    S_SSWV_ATK2 = 737,
    S_SSWV_ATK3 = 738,
    S_SSWV_ATK4 = 739,
    S_SSWV_ATK5 = 740,
    S_SSWV_ATK6 = 741,
    S_SSWV_PAIN = 742,
    S_SSWV_PAIN2 = 743,
    S_SSWV_DIE1 = 744,
    S_SSWV_DIE2 = 745,
    S_SSWV_DIE3 = 746,
    S_SSWV_DIE4 = 747,
    S_SSWV_DIE5 = 748,
    S_SSWV_XDIE1 = 749,
    S_SSWV_XDIE2 = 750,
    S_SSWV_XDIE3 = 751,
    S_SSWV_XDIE4 = 752,
    S_SSWV_XDIE5 = 753,
    S_SSWV_XDIE6 = 754,
    S_SSWV_XDIE7 = 755,
    S_SSWV_XDIE8 = 756,
    S_SSWV_XDIE9 = 757,
    S_SSWV_RAISE1 = 758,
    S_SSWV_RAISE2 = 759,
    S_SSWV_RAISE3 = 760,
    S_SSWV_RAISE4 = 761,
    S_SSWV_RAISE5 = 762,
    S_KEENSTND = 763,
    S_COMMKEEN = 764,
    S_COMMKEEN2 = 765,
    S_COMMKEEN3 = 766,
    S_COMMKEEN4 = 767,
    S_COMMKEEN5 = 768,
    S_COMMKEEN6 = 769,
    S_COMMKEEN7 = 770,
    S_COMMKEEN8 = 771,
    S_COMMKEEN9 = 772,
    S_COMMKEEN10 = 773,
    S_COMMKEEN11 = 774,
    S_COMMKEEN12 = 775,
    S_KEENPAIN = 776,
    S_KEENPAIN2 = 777,
    S_BRAIN = 778,
    S_BRAIN_PAIN = 779,
    S_BRAIN_DIE1 = 780,
    S_BRAIN_DIE2 = 781,
    S_BRAIN_DIE3 = 782,
    S_BRAIN_DIE4 = 783,
    S_BRAINEYE = 784,
    S_BRAINEYESEE = 785,
    S_BRAINEYE1 = 786,
    S_SPAWN1 = 787,
    S_SPAWN2 = 788,
    S_SPAWN3 = 789,
    S_SPAWN4 = 790,
    S_SPAWNFIRE1 = 791,
    S_SPAWNFIRE2 = 792,
    S_SPAWNFIRE3 = 793,
    S_SPAWNFIRE4 = 794,
    S_SPAWNFIRE5 = 795,
    S_SPAWNFIRE6 = 796,
    S_SPAWNFIRE7 = 797,
    S_SPAWNFIRE8 = 798,
    S_BRAINEXPLODE1 = 799,
    S_BRAINEXPLODE2 = 800,
    S_BRAINEXPLODE3 = 801,
    S_ARM1 = 802,
    S_ARM1A = 803,
    S_ARM2 = 804,
    S_ARM2A = 805,
    S_BAR1 = 806,
    S_BAR2 = 807,
    S_BEXP = 808,
    S_BEXP2 = 809,
    S_BEXP3 = 810,
    S_BEXP4 = 811,
    S_BEXP5 = 812,
    S_BBAR1 = 813,
    S_BBAR2 = 814,
    S_BBAR3 = 815,
    S_BON1 = 816,
    S_BON1A = 817,
    S_BON1B = 818,
    S_BON1C = 819,
    S_BON1D = 820,
    S_BON1E = 821,
    S_BON2 = 822,
    S_BON2A = 823,
    S_BON2B = 824,
    S_BON2C = 825,
    S_BON2D = 826,
    S_BON2E = 827,
    S_BKEY = 828,
    S_BKEY2 = 829,
    S_RKEY = 830,
    S_RKEY2 = 831,
    S_YKEY = 832,
    S_YKEY2 = 833,
    S_BSKULL = 834,
    S_BSKULL2 = 835,
    S_RSKULL = 836,
    S_RSKULL2 = 837,
    S_YSKULL = 838,
    S_YSKULL2 = 839,
    S_STIM = 840,
    S_MEDI = 841,
    S_SOUL = 842,
    S_SOUL2 = 843,
    S_SOUL3 = 844,
    S_SOUL4 = 845,
    S_SOUL5 = 846,
    S_SOUL6 = 847,
    S_PINV = 848,
    S_PINV2 = 849,
    S_PINV3 = 850,
    S_PINV4 = 851,
    S_PSTR = 852,
    S_PINS = 853,
    S_PINS2 = 854,
    S_PINS3 = 855,
    S_PINS4 = 856,
    S_MEGA = 857,
    S_MEGA2 = 858,
    S_MEGA3 = 859,
    S_MEGA4 = 860,
    S_SUIT = 861,
    S_PMAP = 862,
    S_PMAP2 = 863,
    S_PMAP3 = 864,
    S_PMAP4 = 865,
    S_PMAP5 = 866,
    S_PMAP6 = 867,
    S_PVIS = 868,
    S_PVIS2 = 869,
    S_CLIP = 870,
    S_AMMO = 871,
    S_ROCK = 872,
    S_BROK = 873,
    S_CELL = 874,
    S_CELP = 875,
    S_SHEL = 876,
    S_SBOX = 877,
    S_BPAK = 878,
    S_BFUG = 879,
    S_MGUN = 880,
    S_CSAW = 881,
    S_LAUN = 882,
    S_PLAS = 883,
    S_SHOT = 884,
    S_SHOT2 = 885,
    S_COLU = 886,
    S_STALAG = 887,
    S_BLOODYTWITCH = 888,
    S_BLOODYTWITCH2 = 889,
    S_BLOODYTWITCH3 = 890,
    S_BLOODYTWITCH4 = 891,
    S_DEADTORSO = 892,
    S_DEADBOTTOM = 893,
    S_HEADSONSTICK = 894,
    S_GIBS = 895,
    S_HEADONASTICK = 896,
    S_HEADCANDLES = 897,
    S_HEADCANDLES2 = 898,
    S_DEADSTICK = 899,
    S_LIVESTICK = 900,
    S_LIVESTICK2 = 901,
    S_MEAT2 = 902,
    S_MEAT3 = 903,
    S_MEAT4 = 904,
    S_MEAT5 = 905,
    S_STALAGTITE = 906,
    S_TALLGRNCOL = 907,
    S_SHRTGRNCOL = 908,
    S_TALLREDCOL = 909,
    S_SHRTREDCOL = 910,
    S_CANDLESTIK = 911,
    S_CANDELABRA = 912,
    S_SKULLCOL = 913,
    S_TORCHTREE = 914,
    S_BIGTREE = 915,
    S_TECHPILLAR = 916,
    S_EVILEYE = 917,
    S_EVILEYE2 = 918,
    S_EVILEYE3 = 919,
    S_EVILEYE4 = 920,
    S_FLOATSKULL = 921,
    S_FLOATSKULL2 = 922,
    S_FLOATSKULL3 = 923,
    S_HEARTCOL = 924,
    S_HEARTCOL2 = 925,
    S_BLUETORCH = 926,
    S_BLUETORCH2 = 927,
    S_BLUETORCH3 = 928,
    S_BLUETORCH4 = 929,
    S_GREENTORCH = 930,
    S_GREENTORCH2 = 931,
    S_GREENTORCH3 = 932,
    S_GREENTORCH4 = 933,
    S_REDTORCH = 934,
    S_REDTORCH2 = 935,
    S_REDTORCH3 = 936,
    S_REDTORCH4 = 937,
    S_BTORCHSHRT = 938,
    S_BTORCHSHRT2 = 939,
    S_BTORCHSHRT3 = 940,
    S_BTORCHSHRT4 = 941,
    S_GTORCHSHRT = 942,
    S_GTORCHSHRT2 = 943,
    S_GTORCHSHRT3 = 944,
    S_GTORCHSHRT4 = 945,
    S_RTORCHSHRT = 946,
    S_RTORCHSHRT2 = 947,
    S_RTORCHSHRT3 = 948,
    S_RTORCHSHRT4 = 949,
    S_HANGNOGUTS = 950,
    S_HANGBNOBRAIN = 951,
    S_HANGTLOOKDN = 952,
    S_HANGTSKULL = 953,
    S_HANGTLOOKUP = 954,
    S_HANGTNOBRAIN = 955,
    S_COLONGIBS = 956,
    S_SMALLPOOL = 957,
    S_BRAINSTEM = 958,
    S_TECHLAMP = 959,
    S_TECHLAMP2 = 960,
    S_TECHLAMP3 = 961,
    S_TECHLAMP4 = 962,
    S_TECH2LAMP = 963,
    S_TECH2LAMP2 = 964,
    S_TECH2LAMP3 = 965,
    S_TECH2LAMP4 = 966,
    /// Boom v2.02 invisible state (`S_TNT1`, index 967).
    S_TNT1 = 967,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum MobjType {
    MT_PLAYER = 0,
    MT_POSSESSED = 1,
    MT_SHOTGUY = 2,
    MT_VILE = 3,
    MT_FIRE = 4,
    MT_UNDEAD = 5,
    MT_TRACER = 6,
    MT_SMOKE = 7,
    MT_FATSO = 8,
    MT_FATSHOT = 9,
    MT_CHAINGUY = 10,
    MT_TROOP = 11,
    MT_SERGEANT = 12,
    MT_SHADOWS = 13,
    MT_HEAD = 14,
    MT_BRUISER = 15,
    MT_BRUISERSHOT = 16,
    MT_KNIGHT = 17,
    MT_SKULL = 18,
    MT_SPIDER = 19,
    MT_BABY = 20,
    MT_CYBORG = 21,
    MT_PAIN = 22,
    MT_WOLFSS = 23,
    MT_KEEN = 24,
    MT_BOSSBRAIN = 25,
    MT_BOSSSPIT = 26,
    MT_BOSSTARGET = 27,
    MT_SPAWNSHOT = 28,
    MT_SPAWNFIRE = 29,
    MT_BARREL = 30,
    MT_TROOPSHOT = 31,
    MT_HEADSHOT = 32,
    MT_ROCKET = 33,
    MT_PLASMA = 34,
    MT_BFG = 35,
    MT_ARACHPLAZ = 36,
    MT_PUFF = 37,
    MT_BLOOD = 38,
    MT_TFOG = 39,
    MT_IFOG = 40,
    MT_TELEPORTMAN = 41,
    MT_EXTRABFG = 42,
    MT_MISC0 = 43,
    MT_MISC1 = 44,
    MT_MISC2 = 45,
    MT_MISC3 = 46,
    MT_MISC4 = 47,
    MT_MISC5 = 48,
    MT_MISC6 = 49,
    MT_MISC7 = 50,
    MT_MISC8 = 51,
    MT_MISC9 = 52,
    MT_MISC10 = 53,
    MT_MISC11 = 54,
    MT_MISC12 = 55,
    MT_INV = 56,
    MT_MISC13 = 57,
    MT_INS = 58,
    MT_MISC14 = 59,
    MT_MISC15 = 60,
    MT_MISC16 = 61,
    MT_MEGA = 62,
    MT_CLIP = 63,
    MT_MISC17 = 64,
    MT_MISC18 = 65,
    MT_MISC19 = 66,
    MT_MISC20 = 67,
    MT_MISC21 = 68,
    MT_MISC22 = 69,
    MT_MISC23 = 70,
    MT_MISC24 = 71,
    MT_MISC25 = 72,
    MT_CHAINGUN = 73,
    MT_MISC26 = 74,
    MT_MISC27 = 75,
    MT_MISC28 = 76,
    MT_SHOTGUN = 77,
    MT_SUPERSHOTGUN = 78,
    MT_MISC29 = 79,
    MT_MISC30 = 80,
    MT_MISC31 = 81,
    MT_MISC32 = 82,
    MT_MISC33 = 83,
    MT_MISC34 = 84,
    MT_MISC35 = 85,
    MT_MISC36 = 86,
    MT_MISC37 = 87,
    MT_MISC38 = 88,
    MT_MISC39 = 89,
    MT_MISC40 = 90,
    MT_MISC41 = 91,
    MT_MISC42 = 92,
    MT_MISC43 = 93,
    MT_MISC44 = 94,
    MT_MISC45 = 95,
    MT_MISC46 = 96,
    MT_MISC47 = 97,
    MT_MISC48 = 98,
    MT_MISC49 = 99,
    MT_MISC50 = 100,
    MT_MISC51 = 101,
    MT_MISC52 = 102,
    MT_MISC53 = 103,
    MT_MISC54 = 104,
    MT_MISC55 = 105,
    MT_MISC56 = 106,
    MT_MISC57 = 107,
    MT_MISC58 = 108,
    MT_MISC59 = 109,
    MT_MISC60 = 110,
    MT_MISC61 = 111,
    MT_MISC62 = 112,
    MT_MISC63 = 113,
    MT_MISC64 = 114,
    MT_MISC65 = 115,
    MT_MISC66 = 116,
    MT_MISC67 = 117,
    MT_MISC68 = 118,
    MT_MISC69 = 119,
    MT_MISC70 = 120,
    MT_MISC71 = 121,
    MT_MISC72 = 122,
    MT_MISC73 = 123,
    MT_MISC74 = 124,
    MT_MISC75 = 125,
    MT_MISC76 = 126,
    MT_MISC77 = 127,
    MT_MISC78 = 128,
    MT_MISC79 = 129,
    MT_MISC80 = 130,
    MT_MISC81 = 131,
    MT_MISC82 = 132,
    MT_MISC83 = 133,
    MT_MISC84 = 134,
    MT_MISC85 = 135,
    MT_MISC86 = 136,
    /// Boom v2.02 pusher/current map marker (doomednum 5001).
    MT_PUSH = 137,
    /// Boom v2.02 puller/current map marker (doomednum 5002).
    MT_PULL = 138,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    None,
    A_BFGSpray,
    A_BFGsound,
    A_BabyMetal,
    A_BossDeath,
    A_BrainAwake,
    A_BrainDie,
    A_BrainExplode,
    A_BrainPain,
    A_BrainScream,
    A_BrainSpit,
    A_BruisAttack,
    A_BspiAttack,
    A_CPosAttack,
    A_CPosRefire,
    A_Chase,
    A_CheckReload,
    A_CloseShotgun2,
    A_CyberAttack,
    A_Explode,
    A_FaceTarget,
    A_Fall,
    A_FatAttack1,
    A_FatAttack2,
    A_FatAttack3,
    A_FatRaise,
    A_Fire,
    A_FireBFG,
    A_FireCGun,
    A_FireCrackle,
    A_FireMissile,
    A_FirePistol,
    A_FirePlasma,
    A_FireShotgun,
    A_FireShotgun2,
    A_GunFlash,
    A_HeadAttack,
    A_Hoof,
    A_KeenDie,
    A_Light0,
    A_Light1,
    A_Light2,
    A_LoadShotgun2,
    A_Look,
    A_Lower,
    A_Metal,
    A_OpenShotgun2,
    A_Pain,
    A_PainAttack,
    A_PainDie,
    A_PlayerScream,
    A_PosAttack,
    A_Punch,
    A_Raise,
    A_ReFire,
    A_SPosAttack,
    A_SargAttack,
    A_Saw,
    A_Scream,
    A_SkelFist,
    A_SkelMissile,
    A_SkelWhoosh,
    A_SkullAttack,
    A_SpawnFly,
    A_SpawnSound,
    A_SpidRefire,
    A_StartFire,
    A_Tracer,
    A_TroopAttack,
    A_VileAttack,
    A_VileChase,
    A_VileStart,
    A_VileTarget,
    A_WeaponReady,
    A_XScream,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub sprite: SpriteNum,
    pub frame: u32,
    pub tics: i32,
    pub action: Action,
    pub nextstate: StateNum,
}

pub const STATES: [State; NUMSTATES] = [
    State { sprite: SpriteNum::SPR_TROO, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_NULL
    State { sprite: SpriteNum::SPR_SHTG, frame: 4, tics: 0, action: Action::A_Light0, nextstate: StateNum::S_NULL }, // S_LIGHTDONE
    State { sprite: SpriteNum::SPR_PUNG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_PUNCH }, // S_PUNCH
    State { sprite: SpriteNum::SPR_PUNG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_PUNCHDOWN }, // S_PUNCHDOWN
    State { sprite: SpriteNum::SPR_PUNG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_PUNCHUP }, // S_PUNCHUP
    State { sprite: SpriteNum::SPR_PUNG, frame: 1, tics: 4, action: Action::None, nextstate: StateNum::S_PUNCH2 }, // S_PUNCH1
    State { sprite: SpriteNum::SPR_PUNG, frame: 2, tics: 4, action: Action::A_Punch, nextstate: StateNum::S_PUNCH3 }, // S_PUNCH2
    State { sprite: SpriteNum::SPR_PUNG, frame: 3, tics: 5, action: Action::None, nextstate: StateNum::S_PUNCH4 }, // S_PUNCH3
    State { sprite: SpriteNum::SPR_PUNG, frame: 2, tics: 4, action: Action::None, nextstate: StateNum::S_PUNCH5 }, // S_PUNCH4
    State { sprite: SpriteNum::SPR_PUNG, frame: 1, tics: 5, action: Action::A_ReFire, nextstate: StateNum::S_PUNCH }, // S_PUNCH5
    State { sprite: SpriteNum::SPR_PISG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_PISTOL }, // S_PISTOL
    State { sprite: SpriteNum::SPR_PISG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_PISTOLDOWN }, // S_PISTOLDOWN
    State { sprite: SpriteNum::SPR_PISG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_PISTOLUP }, // S_PISTOLUP
    State { sprite: SpriteNum::SPR_PISG, frame: 0, tics: 4, action: Action::None, nextstate: StateNum::S_PISTOL2 }, // S_PISTOL1
    State { sprite: SpriteNum::SPR_PISG, frame: 1, tics: 6, action: Action::A_FirePistol, nextstate: StateNum::S_PISTOL3 }, // S_PISTOL2
    State { sprite: SpriteNum::SPR_PISG, frame: 2, tics: 4, action: Action::None, nextstate: StateNum::S_PISTOL4 }, // S_PISTOL3
    State { sprite: SpriteNum::SPR_PISG, frame: 1, tics: 5, action: Action::A_ReFire, nextstate: StateNum::S_PISTOL }, // S_PISTOL4
    State { sprite: SpriteNum::SPR_PISF, frame: 32768, tics: 7, action: Action::A_Light1, nextstate: StateNum::S_LIGHTDONE }, // S_PISTOLFLASH
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_SGUN }, // S_SGUN
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_SGUNDOWN }, // S_SGUNDOWN
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_SGUNUP }, // S_SGUNUP
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 3, action: Action::None, nextstate: StateNum::S_SGUN2 }, // S_SGUN1
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 7, action: Action::A_FireShotgun, nextstate: StateNum::S_SGUN3 }, // S_SGUN2
    State { sprite: SpriteNum::SPR_SHTG, frame: 1, tics: 5, action: Action::None, nextstate: StateNum::S_SGUN4 }, // S_SGUN3
    State { sprite: SpriteNum::SPR_SHTG, frame: 2, tics: 5, action: Action::None, nextstate: StateNum::S_SGUN5 }, // S_SGUN4
    State { sprite: SpriteNum::SPR_SHTG, frame: 3, tics: 4, action: Action::None, nextstate: StateNum::S_SGUN6 }, // S_SGUN5
    State { sprite: SpriteNum::SPR_SHTG, frame: 2, tics: 5, action: Action::None, nextstate: StateNum::S_SGUN7 }, // S_SGUN6
    State { sprite: SpriteNum::SPR_SHTG, frame: 1, tics: 5, action: Action::None, nextstate: StateNum::S_SGUN8 }, // S_SGUN7
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 3, action: Action::None, nextstate: StateNum::S_SGUN9 }, // S_SGUN8
    State { sprite: SpriteNum::SPR_SHTG, frame: 0, tics: 7, action: Action::A_ReFire, nextstate: StateNum::S_SGUN }, // S_SGUN9
    State { sprite: SpriteNum::SPR_SHTF, frame: 32768, tics: 4, action: Action::A_Light1, nextstate: StateNum::S_SGUNFLASH2 }, // S_SGUNFLASH1
    State { sprite: SpriteNum::SPR_SHTF, frame: 32769, tics: 3, action: Action::A_Light2, nextstate: StateNum::S_LIGHTDONE }, // S_SGUNFLASH2
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_DSGUN }, // S_DSGUN
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_DSGUNDOWN }, // S_DSGUNDOWN
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_DSGUNUP }, // S_DSGUNUP
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 3, action: Action::None, nextstate: StateNum::S_DSGUN2 }, // S_DSGUN1
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 7, action: Action::A_FireShotgun2, nextstate: StateNum::S_DSGUN3 }, // S_DSGUN2
    State { sprite: SpriteNum::SPR_SHT2, frame: 1, tics: 7, action: Action::None, nextstate: StateNum::S_DSGUN4 }, // S_DSGUN3
    State { sprite: SpriteNum::SPR_SHT2, frame: 2, tics: 7, action: Action::A_CheckReload, nextstate: StateNum::S_DSGUN5 }, // S_DSGUN4
    State { sprite: SpriteNum::SPR_SHT2, frame: 3, tics: 7, action: Action::A_OpenShotgun2, nextstate: StateNum::S_DSGUN6 }, // S_DSGUN5
    State { sprite: SpriteNum::SPR_SHT2, frame: 4, tics: 7, action: Action::None, nextstate: StateNum::S_DSGUN7 }, // S_DSGUN6
    State { sprite: SpriteNum::SPR_SHT2, frame: 5, tics: 7, action: Action::A_LoadShotgun2, nextstate: StateNum::S_DSGUN8 }, // S_DSGUN7
    State { sprite: SpriteNum::SPR_SHT2, frame: 6, tics: 6, action: Action::None, nextstate: StateNum::S_DSGUN9 }, // S_DSGUN8
    State { sprite: SpriteNum::SPR_SHT2, frame: 7, tics: 6, action: Action::A_CloseShotgun2, nextstate: StateNum::S_DSGUN10 }, // S_DSGUN9
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 5, action: Action::A_ReFire, nextstate: StateNum::S_DSGUN }, // S_DSGUN10
    State { sprite: SpriteNum::SPR_SHT2, frame: 1, tics: 7, action: Action::None, nextstate: StateNum::S_DSNR2 }, // S_DSNR1
    State { sprite: SpriteNum::SPR_SHT2, frame: 0, tics: 3, action: Action::None, nextstate: StateNum::S_DSGUNDOWN }, // S_DSNR2
    State { sprite: SpriteNum::SPR_SHT2, frame: 32776, tics: 5, action: Action::A_Light1, nextstate: StateNum::S_DSGUNFLASH2 }, // S_DSGUNFLASH1
    State { sprite: SpriteNum::SPR_SHT2, frame: 32777, tics: 4, action: Action::A_Light2, nextstate: StateNum::S_LIGHTDONE }, // S_DSGUNFLASH2
    State { sprite: SpriteNum::SPR_CHGG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_CHAIN }, // S_CHAIN
    State { sprite: SpriteNum::SPR_CHGG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_CHAINDOWN }, // S_CHAINDOWN
    State { sprite: SpriteNum::SPR_CHGG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_CHAINUP }, // S_CHAINUP
    State { sprite: SpriteNum::SPR_CHGG, frame: 0, tics: 4, action: Action::A_FireCGun, nextstate: StateNum::S_CHAIN2 }, // S_CHAIN1
    State { sprite: SpriteNum::SPR_CHGG, frame: 1, tics: 4, action: Action::A_FireCGun, nextstate: StateNum::S_CHAIN3 }, // S_CHAIN2
    State { sprite: SpriteNum::SPR_CHGG, frame: 1, tics: 0, action: Action::A_ReFire, nextstate: StateNum::S_CHAIN }, // S_CHAIN3
    State { sprite: SpriteNum::SPR_CHGF, frame: 32768, tics: 5, action: Action::A_Light1, nextstate: StateNum::S_LIGHTDONE }, // S_CHAINFLASH1
    State { sprite: SpriteNum::SPR_CHGF, frame: 32769, tics: 5, action: Action::A_Light2, nextstate: StateNum::S_LIGHTDONE }, // S_CHAINFLASH2
    State { sprite: SpriteNum::SPR_MISG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_MISSILE }, // S_MISSILE
    State { sprite: SpriteNum::SPR_MISG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_MISSILEDOWN }, // S_MISSILEDOWN
    State { sprite: SpriteNum::SPR_MISG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_MISSILEUP }, // S_MISSILEUP
    State { sprite: SpriteNum::SPR_MISG, frame: 1, tics: 8, action: Action::A_GunFlash, nextstate: StateNum::S_MISSILE2 }, // S_MISSILE1
    State { sprite: SpriteNum::SPR_MISG, frame: 1, tics: 12, action: Action::A_FireMissile, nextstate: StateNum::S_MISSILE3 }, // S_MISSILE2
    State { sprite: SpriteNum::SPR_MISG, frame: 1, tics: 0, action: Action::A_ReFire, nextstate: StateNum::S_MISSILE }, // S_MISSILE3
    State { sprite: SpriteNum::SPR_MISF, frame: 32768, tics: 3, action: Action::A_Light1, nextstate: StateNum::S_MISSILEFLASH2 }, // S_MISSILEFLASH1
    State { sprite: SpriteNum::SPR_MISF, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_MISSILEFLASH3 }, // S_MISSILEFLASH2
    State { sprite: SpriteNum::SPR_MISF, frame: 32770, tics: 4, action: Action::A_Light2, nextstate: StateNum::S_MISSILEFLASH4 }, // S_MISSILEFLASH3
    State { sprite: SpriteNum::SPR_MISF, frame: 32771, tics: 4, action: Action::A_Light2, nextstate: StateNum::S_LIGHTDONE }, // S_MISSILEFLASH4
    State { sprite: SpriteNum::SPR_SAWG, frame: 2, tics: 4, action: Action::A_WeaponReady, nextstate: StateNum::S_SAWB }, // S_SAW
    State { sprite: SpriteNum::SPR_SAWG, frame: 3, tics: 4, action: Action::A_WeaponReady, nextstate: StateNum::S_SAW }, // S_SAWB
    State { sprite: SpriteNum::SPR_SAWG, frame: 2, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_SAWDOWN }, // S_SAWDOWN
    State { sprite: SpriteNum::SPR_SAWG, frame: 2, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_SAWUP }, // S_SAWUP
    State { sprite: SpriteNum::SPR_SAWG, frame: 0, tics: 4, action: Action::A_Saw, nextstate: StateNum::S_SAW2 }, // S_SAW1
    State { sprite: SpriteNum::SPR_SAWG, frame: 1, tics: 4, action: Action::A_Saw, nextstate: StateNum::S_SAW3 }, // S_SAW2
    State { sprite: SpriteNum::SPR_SAWG, frame: 1, tics: 0, action: Action::A_ReFire, nextstate: StateNum::S_SAW }, // S_SAW3
    State { sprite: SpriteNum::SPR_PLSG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_PLASMA }, // S_PLASMA
    State { sprite: SpriteNum::SPR_PLSG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_PLASMADOWN }, // S_PLASMADOWN
    State { sprite: SpriteNum::SPR_PLSG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_PLASMAUP }, // S_PLASMAUP
    State { sprite: SpriteNum::SPR_PLSG, frame: 0, tics: 3, action: Action::A_FirePlasma, nextstate: StateNum::S_PLASMA2 }, // S_PLASMA1
    State { sprite: SpriteNum::SPR_PLSG, frame: 1, tics: 20, action: Action::A_ReFire, nextstate: StateNum::S_PLASMA }, // S_PLASMA2
    State { sprite: SpriteNum::SPR_PLSF, frame: 32768, tics: 4, action: Action::A_Light1, nextstate: StateNum::S_LIGHTDONE }, // S_PLASMAFLASH1
    State { sprite: SpriteNum::SPR_PLSF, frame: 32769, tics: 4, action: Action::A_Light1, nextstate: StateNum::S_LIGHTDONE }, // S_PLASMAFLASH2
    State { sprite: SpriteNum::SPR_BFGG, frame: 0, tics: 1, action: Action::A_WeaponReady, nextstate: StateNum::S_BFG }, // S_BFG
    State { sprite: SpriteNum::SPR_BFGG, frame: 0, tics: 1, action: Action::A_Lower, nextstate: StateNum::S_BFGDOWN }, // S_BFGDOWN
    State { sprite: SpriteNum::SPR_BFGG, frame: 0, tics: 1, action: Action::A_Raise, nextstate: StateNum::S_BFGUP }, // S_BFGUP
    State { sprite: SpriteNum::SPR_BFGG, frame: 0, tics: 20, action: Action::A_BFGsound, nextstate: StateNum::S_BFG2 }, // S_BFG1
    State { sprite: SpriteNum::SPR_BFGG, frame: 1, tics: 10, action: Action::A_GunFlash, nextstate: StateNum::S_BFG3 }, // S_BFG2
    State { sprite: SpriteNum::SPR_BFGG, frame: 1, tics: 10, action: Action::A_FireBFG, nextstate: StateNum::S_BFG4 }, // S_BFG3
    State { sprite: SpriteNum::SPR_BFGG, frame: 1, tics: 20, action: Action::A_ReFire, nextstate: StateNum::S_BFG }, // S_BFG4
    State { sprite: SpriteNum::SPR_BFGF, frame: 32768, tics: 11, action: Action::A_Light1, nextstate: StateNum::S_BFGFLASH2 }, // S_BFGFLASH1
    State { sprite: SpriteNum::SPR_BFGF, frame: 32769, tics: 6, action: Action::A_Light2, nextstate: StateNum::S_LIGHTDONE }, // S_BFGFLASH2
    State { sprite: SpriteNum::SPR_BLUD, frame: 2, tics: 8, action: Action::None, nextstate: StateNum::S_BLOOD2 }, // S_BLOOD1
    State { sprite: SpriteNum::SPR_BLUD, frame: 1, tics: 8, action: Action::None, nextstate: StateNum::S_BLOOD3 }, // S_BLOOD2
    State { sprite: SpriteNum::SPR_BLUD, frame: 0, tics: 8, action: Action::None, nextstate: StateNum::S_NULL }, // S_BLOOD3
    State { sprite: SpriteNum::SPR_PUFF, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_PUFF2 }, // S_PUFF1
    State { sprite: SpriteNum::SPR_PUFF, frame: 1, tics: 4, action: Action::None, nextstate: StateNum::S_PUFF3 }, // S_PUFF2
    State { sprite: SpriteNum::SPR_PUFF, frame: 2, tics: 4, action: Action::None, nextstate: StateNum::S_PUFF4 }, // S_PUFF3
    State { sprite: SpriteNum::SPR_PUFF, frame: 3, tics: 4, action: Action::None, nextstate: StateNum::S_NULL }, // S_PUFF4
    State { sprite: SpriteNum::SPR_BAL1, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_TBALL2 }, // S_TBALL1
    State { sprite: SpriteNum::SPR_BAL1, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_TBALL1 }, // S_TBALL2
    State { sprite: SpriteNum::SPR_BAL1, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_TBALLX2 }, // S_TBALLX1
    State { sprite: SpriteNum::SPR_BAL1, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_TBALLX3 }, // S_TBALLX2
    State { sprite: SpriteNum::SPR_BAL1, frame: 32772, tics: 6, action: Action::None, nextstate: StateNum::S_NULL }, // S_TBALLX3
    State { sprite: SpriteNum::SPR_BAL2, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_RBALL2 }, // S_RBALL1
    State { sprite: SpriteNum::SPR_BAL2, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_RBALL1 }, // S_RBALL2
    State { sprite: SpriteNum::SPR_BAL2, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_RBALLX2 }, // S_RBALLX1
    State { sprite: SpriteNum::SPR_BAL2, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_RBALLX3 }, // S_RBALLX2
    State { sprite: SpriteNum::SPR_BAL2, frame: 32772, tics: 6, action: Action::None, nextstate: StateNum::S_NULL }, // S_RBALLX3
    State { sprite: SpriteNum::SPR_PLSS, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_PLASBALL2 }, // S_PLASBALL
    State { sprite: SpriteNum::SPR_PLSS, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_PLASBALL }, // S_PLASBALL2
    State { sprite: SpriteNum::SPR_PLSE, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_PLASEXP2 }, // S_PLASEXP
    State { sprite: SpriteNum::SPR_PLSE, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_PLASEXP3 }, // S_PLASEXP2
    State { sprite: SpriteNum::SPR_PLSE, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_PLASEXP4 }, // S_PLASEXP3
    State { sprite: SpriteNum::SPR_PLSE, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_PLASEXP5 }, // S_PLASEXP4
    State { sprite: SpriteNum::SPR_PLSE, frame: 32772, tics: 4, action: Action::None, nextstate: StateNum::S_NULL }, // S_PLASEXP5
    State { sprite: SpriteNum::SPR_MISL, frame: 32768, tics: 1, action: Action::None, nextstate: StateNum::S_ROCKET }, // S_ROCKET
    State { sprite: SpriteNum::SPR_BFS1, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_BFGSHOT2 }, // S_BFGSHOT
    State { sprite: SpriteNum::SPR_BFS1, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_BFGSHOT }, // S_BFGSHOT2
    State { sprite: SpriteNum::SPR_BFE1, frame: 32768, tics: 8, action: Action::None, nextstate: StateNum::S_BFGLAND2 }, // S_BFGLAND
    State { sprite: SpriteNum::SPR_BFE1, frame: 32769, tics: 8, action: Action::None, nextstate: StateNum::S_BFGLAND3 }, // S_BFGLAND2
    State { sprite: SpriteNum::SPR_BFE1, frame: 32770, tics: 8, action: Action::A_BFGSpray, nextstate: StateNum::S_BFGLAND4 }, // S_BFGLAND3
    State { sprite: SpriteNum::SPR_BFE1, frame: 32771, tics: 8, action: Action::None, nextstate: StateNum::S_BFGLAND5 }, // S_BFGLAND4
    State { sprite: SpriteNum::SPR_BFE1, frame: 32772, tics: 8, action: Action::None, nextstate: StateNum::S_BFGLAND6 }, // S_BFGLAND5
    State { sprite: SpriteNum::SPR_BFE1, frame: 32773, tics: 8, action: Action::None, nextstate: StateNum::S_NULL }, // S_BFGLAND6
    State { sprite: SpriteNum::SPR_BFE2, frame: 32768, tics: 8, action: Action::None, nextstate: StateNum::S_BFGEXP2 }, // S_BFGEXP
    State { sprite: SpriteNum::SPR_BFE2, frame: 32769, tics: 8, action: Action::None, nextstate: StateNum::S_BFGEXP3 }, // S_BFGEXP2
    State { sprite: SpriteNum::SPR_BFE2, frame: 32770, tics: 8, action: Action::None, nextstate: StateNum::S_BFGEXP4 }, // S_BFGEXP3
    State { sprite: SpriteNum::SPR_BFE2, frame: 32771, tics: 8, action: Action::None, nextstate: StateNum::S_NULL }, // S_BFGEXP4
    State { sprite: SpriteNum::SPR_MISL, frame: 32769, tics: 8, action: Action::A_Explode, nextstate: StateNum::S_EXPLODE2 }, // S_EXPLODE1
    State { sprite: SpriteNum::SPR_MISL, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_EXPLODE3 }, // S_EXPLODE2
    State { sprite: SpriteNum::SPR_MISL, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_NULL }, // S_EXPLODE3
    State { sprite: SpriteNum::SPR_TFOG, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG01 }, // S_TFOG
    State { sprite: SpriteNum::SPR_TFOG, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG02 }, // S_TFOG01
    State { sprite: SpriteNum::SPR_TFOG, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG2 }, // S_TFOG02
    State { sprite: SpriteNum::SPR_TFOG, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG3 }, // S_TFOG2
    State { sprite: SpriteNum::SPR_TFOG, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG4 }, // S_TFOG3
    State { sprite: SpriteNum::SPR_TFOG, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG5 }, // S_TFOG4
    State { sprite: SpriteNum::SPR_TFOG, frame: 32772, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG6 }, // S_TFOG5
    State { sprite: SpriteNum::SPR_TFOG, frame: 32773, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG7 }, // S_TFOG6
    State { sprite: SpriteNum::SPR_TFOG, frame: 32774, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG8 }, // S_TFOG7
    State { sprite: SpriteNum::SPR_TFOG, frame: 32775, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG9 }, // S_TFOG8
    State { sprite: SpriteNum::SPR_TFOG, frame: 32776, tics: 6, action: Action::None, nextstate: StateNum::S_TFOG10 }, // S_TFOG9
    State { sprite: SpriteNum::SPR_TFOG, frame: 32777, tics: 6, action: Action::None, nextstate: StateNum::S_NULL }, // S_TFOG10
    State { sprite: SpriteNum::SPR_IFOG, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_IFOG01 }, // S_IFOG
    State { sprite: SpriteNum::SPR_IFOG, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_IFOG02 }, // S_IFOG01
    State { sprite: SpriteNum::SPR_IFOG, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_IFOG2 }, // S_IFOG02
    State { sprite: SpriteNum::SPR_IFOG, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_IFOG3 }, // S_IFOG2
    State { sprite: SpriteNum::SPR_IFOG, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_IFOG4 }, // S_IFOG3
    State { sprite: SpriteNum::SPR_IFOG, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_IFOG5 }, // S_IFOG4
    State { sprite: SpriteNum::SPR_IFOG, frame: 32772, tics: 6, action: Action::None, nextstate: StateNum::S_NULL }, // S_IFOG5
    State { sprite: SpriteNum::SPR_PLAY, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_PLAY
    State { sprite: SpriteNum::SPR_PLAY, frame: 0, tics: 4, action: Action::None, nextstate: StateNum::S_PLAY_RUN2 }, // S_PLAY_RUN1
    State { sprite: SpriteNum::SPR_PLAY, frame: 1, tics: 4, action: Action::None, nextstate: StateNum::S_PLAY_RUN3 }, // S_PLAY_RUN2
    State { sprite: SpriteNum::SPR_PLAY, frame: 2, tics: 4, action: Action::None, nextstate: StateNum::S_PLAY_RUN4 }, // S_PLAY_RUN3
    State { sprite: SpriteNum::SPR_PLAY, frame: 3, tics: 4, action: Action::None, nextstate: StateNum::S_PLAY_RUN1 }, // S_PLAY_RUN4
    State { sprite: SpriteNum::SPR_PLAY, frame: 4, tics: 12, action: Action::None, nextstate: StateNum::S_PLAY }, // S_PLAY_ATK1
    State { sprite: SpriteNum::SPR_PLAY, frame: 32773, tics: 6, action: Action::None, nextstate: StateNum::S_PLAY_ATK1 }, // S_PLAY_ATK2
    State { sprite: SpriteNum::SPR_PLAY, frame: 6, tics: 4, action: Action::None, nextstate: StateNum::S_PLAY_PAIN2 }, // S_PLAY_PAIN
    State { sprite: SpriteNum::SPR_PLAY, frame: 6, tics: 4, action: Action::A_Pain, nextstate: StateNum::S_PLAY }, // S_PLAY_PAIN2
    State { sprite: SpriteNum::SPR_PLAY, frame: 7, tics: 10, action: Action::None, nextstate: StateNum::S_PLAY_DIE2 }, // S_PLAY_DIE1
    State { sprite: SpriteNum::SPR_PLAY, frame: 8, tics: 10, action: Action::A_PlayerScream, nextstate: StateNum::S_PLAY_DIE3 }, // S_PLAY_DIE2
    State { sprite: SpriteNum::SPR_PLAY, frame: 9, tics: 10, action: Action::A_Fall, nextstate: StateNum::S_PLAY_DIE4 }, // S_PLAY_DIE3
    State { sprite: SpriteNum::SPR_PLAY, frame: 10, tics: 10, action: Action::None, nextstate: StateNum::S_PLAY_DIE5 }, // S_PLAY_DIE4
    State { sprite: SpriteNum::SPR_PLAY, frame: 11, tics: 10, action: Action::None, nextstate: StateNum::S_PLAY_DIE6 }, // S_PLAY_DIE5
    State { sprite: SpriteNum::SPR_PLAY, frame: 12, tics: 10, action: Action::None, nextstate: StateNum::S_PLAY_DIE7 }, // S_PLAY_DIE6
    State { sprite: SpriteNum::SPR_PLAY, frame: 13, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_PLAY_DIE7
    State { sprite: SpriteNum::SPR_PLAY, frame: 14, tics: 5, action: Action::None, nextstate: StateNum::S_PLAY_XDIE2 }, // S_PLAY_XDIE1
    State { sprite: SpriteNum::SPR_PLAY, frame: 15, tics: 5, action: Action::A_XScream, nextstate: StateNum::S_PLAY_XDIE3 }, // S_PLAY_XDIE2
    State { sprite: SpriteNum::SPR_PLAY, frame: 16, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_PLAY_XDIE4 }, // S_PLAY_XDIE3
    State { sprite: SpriteNum::SPR_PLAY, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_PLAY_XDIE5 }, // S_PLAY_XDIE4
    State { sprite: SpriteNum::SPR_PLAY, frame: 18, tics: 5, action: Action::None, nextstate: StateNum::S_PLAY_XDIE6 }, // S_PLAY_XDIE5
    State { sprite: SpriteNum::SPR_PLAY, frame: 19, tics: 5, action: Action::None, nextstate: StateNum::S_PLAY_XDIE7 }, // S_PLAY_XDIE6
    State { sprite: SpriteNum::SPR_PLAY, frame: 20, tics: 5, action: Action::None, nextstate: StateNum::S_PLAY_XDIE8 }, // S_PLAY_XDIE7
    State { sprite: SpriteNum::SPR_PLAY, frame: 21, tics: 5, action: Action::None, nextstate: StateNum::S_PLAY_XDIE9 }, // S_PLAY_XDIE8
    State { sprite: SpriteNum::SPR_PLAY, frame: 22, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_PLAY_XDIE9
    State { sprite: SpriteNum::SPR_POSS, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_POSS_STND2 }, // S_POSS_STND
    State { sprite: SpriteNum::SPR_POSS, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_POSS_STND }, // S_POSS_STND2
    State { sprite: SpriteNum::SPR_POSS, frame: 0, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN2 }, // S_POSS_RUN1
    State { sprite: SpriteNum::SPR_POSS, frame: 0, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN3 }, // S_POSS_RUN2
    State { sprite: SpriteNum::SPR_POSS, frame: 1, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN4 }, // S_POSS_RUN3
    State { sprite: SpriteNum::SPR_POSS, frame: 1, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN5 }, // S_POSS_RUN4
    State { sprite: SpriteNum::SPR_POSS, frame: 2, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN6 }, // S_POSS_RUN5
    State { sprite: SpriteNum::SPR_POSS, frame: 2, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN7 }, // S_POSS_RUN6
    State { sprite: SpriteNum::SPR_POSS, frame: 3, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN8 }, // S_POSS_RUN7
    State { sprite: SpriteNum::SPR_POSS, frame: 3, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_POSS_RUN1 }, // S_POSS_RUN8
    State { sprite: SpriteNum::SPR_POSS, frame: 4, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_POSS_ATK2 }, // S_POSS_ATK1
    State { sprite: SpriteNum::SPR_POSS, frame: 5, tics: 8, action: Action::A_PosAttack, nextstate: StateNum::S_POSS_ATK3 }, // S_POSS_ATK2
    State { sprite: SpriteNum::SPR_POSS, frame: 4, tics: 8, action: Action::None, nextstate: StateNum::S_POSS_RUN1 }, // S_POSS_ATK3
    State { sprite: SpriteNum::SPR_POSS, frame: 6, tics: 3, action: Action::None, nextstate: StateNum::S_POSS_PAIN2 }, // S_POSS_PAIN
    State { sprite: SpriteNum::SPR_POSS, frame: 6, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_POSS_RUN1 }, // S_POSS_PAIN2
    State { sprite: SpriteNum::SPR_POSS, frame: 7, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_DIE2 }, // S_POSS_DIE1
    State { sprite: SpriteNum::SPR_POSS, frame: 8, tics: 5, action: Action::A_Scream, nextstate: StateNum::S_POSS_DIE3 }, // S_POSS_DIE2
    State { sprite: SpriteNum::SPR_POSS, frame: 9, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_POSS_DIE4 }, // S_POSS_DIE3
    State { sprite: SpriteNum::SPR_POSS, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_DIE5 }, // S_POSS_DIE4
    State { sprite: SpriteNum::SPR_POSS, frame: 11, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_POSS_DIE5
    State { sprite: SpriteNum::SPR_POSS, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_XDIE2 }, // S_POSS_XDIE1
    State { sprite: SpriteNum::SPR_POSS, frame: 13, tics: 5, action: Action::A_XScream, nextstate: StateNum::S_POSS_XDIE3 }, // S_POSS_XDIE2
    State { sprite: SpriteNum::SPR_POSS, frame: 14, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_POSS_XDIE4 }, // S_POSS_XDIE3
    State { sprite: SpriteNum::SPR_POSS, frame: 15, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_XDIE5 }, // S_POSS_XDIE4
    State { sprite: SpriteNum::SPR_POSS, frame: 16, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_XDIE6 }, // S_POSS_XDIE5
    State { sprite: SpriteNum::SPR_POSS, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_XDIE7 }, // S_POSS_XDIE6
    State { sprite: SpriteNum::SPR_POSS, frame: 18, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_XDIE8 }, // S_POSS_XDIE7
    State { sprite: SpriteNum::SPR_POSS, frame: 19, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_XDIE9 }, // S_POSS_XDIE8
    State { sprite: SpriteNum::SPR_POSS, frame: 20, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_POSS_XDIE9
    State { sprite: SpriteNum::SPR_POSS, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_RAISE2 }, // S_POSS_RAISE1
    State { sprite: SpriteNum::SPR_POSS, frame: 9, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_RAISE3 }, // S_POSS_RAISE2
    State { sprite: SpriteNum::SPR_POSS, frame: 8, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_RAISE4 }, // S_POSS_RAISE3
    State { sprite: SpriteNum::SPR_POSS, frame: 7, tics: 5, action: Action::None, nextstate: StateNum::S_POSS_RUN1 }, // S_POSS_RAISE4
    State { sprite: SpriteNum::SPR_SPOS, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SPOS_STND2 }, // S_SPOS_STND
    State { sprite: SpriteNum::SPR_SPOS, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SPOS_STND }, // S_SPOS_STND2
    State { sprite: SpriteNum::SPR_SPOS, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN2 }, // S_SPOS_RUN1
    State { sprite: SpriteNum::SPR_SPOS, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN3 }, // S_SPOS_RUN2
    State { sprite: SpriteNum::SPR_SPOS, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN4 }, // S_SPOS_RUN3
    State { sprite: SpriteNum::SPR_SPOS, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN5 }, // S_SPOS_RUN4
    State { sprite: SpriteNum::SPR_SPOS, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN6 }, // S_SPOS_RUN5
    State { sprite: SpriteNum::SPR_SPOS, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN7 }, // S_SPOS_RUN6
    State { sprite: SpriteNum::SPR_SPOS, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN8 }, // S_SPOS_RUN7
    State { sprite: SpriteNum::SPR_SPOS, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPOS_RUN1 }, // S_SPOS_RUN8
    State { sprite: SpriteNum::SPR_SPOS, frame: 4, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_SPOS_ATK2 }, // S_SPOS_ATK1
    State { sprite: SpriteNum::SPR_SPOS, frame: 32773, tics: 10, action: Action::A_SPosAttack, nextstate: StateNum::S_SPOS_ATK3 }, // S_SPOS_ATK2
    State { sprite: SpriteNum::SPR_SPOS, frame: 4, tics: 10, action: Action::None, nextstate: StateNum::S_SPOS_RUN1 }, // S_SPOS_ATK3
    State { sprite: SpriteNum::SPR_SPOS, frame: 6, tics: 3, action: Action::None, nextstate: StateNum::S_SPOS_PAIN2 }, // S_SPOS_PAIN
    State { sprite: SpriteNum::SPR_SPOS, frame: 6, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_SPOS_RUN1 }, // S_SPOS_PAIN2
    State { sprite: SpriteNum::SPR_SPOS, frame: 7, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_DIE2 }, // S_SPOS_DIE1
    State { sprite: SpriteNum::SPR_SPOS, frame: 8, tics: 5, action: Action::A_Scream, nextstate: StateNum::S_SPOS_DIE3 }, // S_SPOS_DIE2
    State { sprite: SpriteNum::SPR_SPOS, frame: 9, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_SPOS_DIE4 }, // S_SPOS_DIE3
    State { sprite: SpriteNum::SPR_SPOS, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_DIE5 }, // S_SPOS_DIE4
    State { sprite: SpriteNum::SPR_SPOS, frame: 11, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SPOS_DIE5
    State { sprite: SpriteNum::SPR_SPOS, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_XDIE2 }, // S_SPOS_XDIE1
    State { sprite: SpriteNum::SPR_SPOS, frame: 13, tics: 5, action: Action::A_XScream, nextstate: StateNum::S_SPOS_XDIE3 }, // S_SPOS_XDIE2
    State { sprite: SpriteNum::SPR_SPOS, frame: 14, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_SPOS_XDIE4 }, // S_SPOS_XDIE3
    State { sprite: SpriteNum::SPR_SPOS, frame: 15, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_XDIE5 }, // S_SPOS_XDIE4
    State { sprite: SpriteNum::SPR_SPOS, frame: 16, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_XDIE6 }, // S_SPOS_XDIE5
    State { sprite: SpriteNum::SPR_SPOS, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_XDIE7 }, // S_SPOS_XDIE6
    State { sprite: SpriteNum::SPR_SPOS, frame: 18, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_XDIE8 }, // S_SPOS_XDIE7
    State { sprite: SpriteNum::SPR_SPOS, frame: 19, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_XDIE9 }, // S_SPOS_XDIE8
    State { sprite: SpriteNum::SPR_SPOS, frame: 20, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SPOS_XDIE9
    State { sprite: SpriteNum::SPR_SPOS, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_RAISE2 }, // S_SPOS_RAISE1
    State { sprite: SpriteNum::SPR_SPOS, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_RAISE3 }, // S_SPOS_RAISE2
    State { sprite: SpriteNum::SPR_SPOS, frame: 9, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_RAISE4 }, // S_SPOS_RAISE3
    State { sprite: SpriteNum::SPR_SPOS, frame: 8, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_RAISE5 }, // S_SPOS_RAISE4
    State { sprite: SpriteNum::SPR_SPOS, frame: 7, tics: 5, action: Action::None, nextstate: StateNum::S_SPOS_RUN1 }, // S_SPOS_RAISE5
    State { sprite: SpriteNum::SPR_VILE, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_VILE_STND2 }, // S_VILE_STND
    State { sprite: SpriteNum::SPR_VILE, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_VILE_STND }, // S_VILE_STND2
    State { sprite: SpriteNum::SPR_VILE, frame: 0, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN2 }, // S_VILE_RUN1
    State { sprite: SpriteNum::SPR_VILE, frame: 0, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN3 }, // S_VILE_RUN2
    State { sprite: SpriteNum::SPR_VILE, frame: 1, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN4 }, // S_VILE_RUN3
    State { sprite: SpriteNum::SPR_VILE, frame: 1, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN5 }, // S_VILE_RUN4
    State { sprite: SpriteNum::SPR_VILE, frame: 2, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN6 }, // S_VILE_RUN5
    State { sprite: SpriteNum::SPR_VILE, frame: 2, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN7 }, // S_VILE_RUN6
    State { sprite: SpriteNum::SPR_VILE, frame: 3, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN8 }, // S_VILE_RUN7
    State { sprite: SpriteNum::SPR_VILE, frame: 3, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN9 }, // S_VILE_RUN8
    State { sprite: SpriteNum::SPR_VILE, frame: 4, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN10 }, // S_VILE_RUN9
    State { sprite: SpriteNum::SPR_VILE, frame: 4, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN11 }, // S_VILE_RUN10
    State { sprite: SpriteNum::SPR_VILE, frame: 5, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN12 }, // S_VILE_RUN11
    State { sprite: SpriteNum::SPR_VILE, frame: 5, tics: 2, action: Action::A_VileChase, nextstate: StateNum::S_VILE_RUN1 }, // S_VILE_RUN12
    State { sprite: SpriteNum::SPR_VILE, frame: 32774, tics: 0, action: Action::A_VileStart, nextstate: StateNum::S_VILE_ATK2 }, // S_VILE_ATK1
    State { sprite: SpriteNum::SPR_VILE, frame: 32774, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK3 }, // S_VILE_ATK2
    State { sprite: SpriteNum::SPR_VILE, frame: 32775, tics: 8, action: Action::A_VileTarget, nextstate: StateNum::S_VILE_ATK4 }, // S_VILE_ATK3
    State { sprite: SpriteNum::SPR_VILE, frame: 32776, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK5 }, // S_VILE_ATK4
    State { sprite: SpriteNum::SPR_VILE, frame: 32777, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK6 }, // S_VILE_ATK5
    State { sprite: SpriteNum::SPR_VILE, frame: 32778, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK7 }, // S_VILE_ATK6
    State { sprite: SpriteNum::SPR_VILE, frame: 32779, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK8 }, // S_VILE_ATK7
    State { sprite: SpriteNum::SPR_VILE, frame: 32780, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK9 }, // S_VILE_ATK8
    State { sprite: SpriteNum::SPR_VILE, frame: 32781, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_VILE_ATK10 }, // S_VILE_ATK9
    State { sprite: SpriteNum::SPR_VILE, frame: 32782, tics: 8, action: Action::A_VileAttack, nextstate: StateNum::S_VILE_ATK11 }, // S_VILE_ATK10
    State { sprite: SpriteNum::SPR_VILE, frame: 32783, tics: 20, action: Action::None, nextstate: StateNum::S_VILE_RUN1 }, // S_VILE_ATK11
    State { sprite: SpriteNum::SPR_VILE, frame: 32794, tics: 10, action: Action::None, nextstate: StateNum::S_VILE_HEAL2 }, // S_VILE_HEAL1
    State { sprite: SpriteNum::SPR_VILE, frame: 32795, tics: 10, action: Action::None, nextstate: StateNum::S_VILE_HEAL3 }, // S_VILE_HEAL2
    State { sprite: SpriteNum::SPR_VILE, frame: 32796, tics: 10, action: Action::None, nextstate: StateNum::S_VILE_RUN1 }, // S_VILE_HEAL3
    State { sprite: SpriteNum::SPR_VILE, frame: 16, tics: 5, action: Action::None, nextstate: StateNum::S_VILE_PAIN2 }, // S_VILE_PAIN
    State { sprite: SpriteNum::SPR_VILE, frame: 16, tics: 5, action: Action::A_Pain, nextstate: StateNum::S_VILE_RUN1 }, // S_VILE_PAIN2
    State { sprite: SpriteNum::SPR_VILE, frame: 16, tics: 7, action: Action::None, nextstate: StateNum::S_VILE_DIE2 }, // S_VILE_DIE1
    State { sprite: SpriteNum::SPR_VILE, frame: 17, tics: 7, action: Action::A_Scream, nextstate: StateNum::S_VILE_DIE3 }, // S_VILE_DIE2
    State { sprite: SpriteNum::SPR_VILE, frame: 18, tics: 7, action: Action::A_Fall, nextstate: StateNum::S_VILE_DIE4 }, // S_VILE_DIE3
    State { sprite: SpriteNum::SPR_VILE, frame: 19, tics: 7, action: Action::None, nextstate: StateNum::S_VILE_DIE5 }, // S_VILE_DIE4
    State { sprite: SpriteNum::SPR_VILE, frame: 20, tics: 7, action: Action::None, nextstate: StateNum::S_VILE_DIE6 }, // S_VILE_DIE5
    State { sprite: SpriteNum::SPR_VILE, frame: 21, tics: 7, action: Action::None, nextstate: StateNum::S_VILE_DIE7 }, // S_VILE_DIE6
    State { sprite: SpriteNum::SPR_VILE, frame: 22, tics: 7, action: Action::None, nextstate: StateNum::S_VILE_DIE8 }, // S_VILE_DIE7
    State { sprite: SpriteNum::SPR_VILE, frame: 23, tics: 5, action: Action::None, nextstate: StateNum::S_VILE_DIE9 }, // S_VILE_DIE8
    State { sprite: SpriteNum::SPR_VILE, frame: 24, tics: 5, action: Action::None, nextstate: StateNum::S_VILE_DIE10 }, // S_VILE_DIE9
    State { sprite: SpriteNum::SPR_VILE, frame: 25, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_VILE_DIE10
    State { sprite: SpriteNum::SPR_FIRE, frame: 32768, tics: 2, action: Action::A_StartFire, nextstate: StateNum::S_FIRE2 }, // S_FIRE1
    State { sprite: SpriteNum::SPR_FIRE, frame: 32769, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE3 }, // S_FIRE2
    State { sprite: SpriteNum::SPR_FIRE, frame: 32768, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE4 }, // S_FIRE3
    State { sprite: SpriteNum::SPR_FIRE, frame: 32769, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE5 }, // S_FIRE4
    State { sprite: SpriteNum::SPR_FIRE, frame: 32770, tics: 2, action: Action::A_FireCrackle, nextstate: StateNum::S_FIRE6 }, // S_FIRE5
    State { sprite: SpriteNum::SPR_FIRE, frame: 32769, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE7 }, // S_FIRE6
    State { sprite: SpriteNum::SPR_FIRE, frame: 32770, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE8 }, // S_FIRE7
    State { sprite: SpriteNum::SPR_FIRE, frame: 32769, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE9 }, // S_FIRE8
    State { sprite: SpriteNum::SPR_FIRE, frame: 32770, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE10 }, // S_FIRE9
    State { sprite: SpriteNum::SPR_FIRE, frame: 32771, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE11 }, // S_FIRE10
    State { sprite: SpriteNum::SPR_FIRE, frame: 32770, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE12 }, // S_FIRE11
    State { sprite: SpriteNum::SPR_FIRE, frame: 32771, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE13 }, // S_FIRE12
    State { sprite: SpriteNum::SPR_FIRE, frame: 32770, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE14 }, // S_FIRE13
    State { sprite: SpriteNum::SPR_FIRE, frame: 32771, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE15 }, // S_FIRE14
    State { sprite: SpriteNum::SPR_FIRE, frame: 32772, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE16 }, // S_FIRE15
    State { sprite: SpriteNum::SPR_FIRE, frame: 32771, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE17 }, // S_FIRE16
    State { sprite: SpriteNum::SPR_FIRE, frame: 32772, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE18 }, // S_FIRE17
    State { sprite: SpriteNum::SPR_FIRE, frame: 32771, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE19 }, // S_FIRE18
    State { sprite: SpriteNum::SPR_FIRE, frame: 32772, tics: 2, action: Action::A_FireCrackle, nextstate: StateNum::S_FIRE20 }, // S_FIRE19
    State { sprite: SpriteNum::SPR_FIRE, frame: 32773, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE21 }, // S_FIRE20
    State { sprite: SpriteNum::SPR_FIRE, frame: 32772, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE22 }, // S_FIRE21
    State { sprite: SpriteNum::SPR_FIRE, frame: 32773, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE23 }, // S_FIRE22
    State { sprite: SpriteNum::SPR_FIRE, frame: 32772, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE24 }, // S_FIRE23
    State { sprite: SpriteNum::SPR_FIRE, frame: 32773, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE25 }, // S_FIRE24
    State { sprite: SpriteNum::SPR_FIRE, frame: 32774, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE26 }, // S_FIRE25
    State { sprite: SpriteNum::SPR_FIRE, frame: 32775, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE27 }, // S_FIRE26
    State { sprite: SpriteNum::SPR_FIRE, frame: 32774, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE28 }, // S_FIRE27
    State { sprite: SpriteNum::SPR_FIRE, frame: 32775, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE29 }, // S_FIRE28
    State { sprite: SpriteNum::SPR_FIRE, frame: 32774, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_FIRE30 }, // S_FIRE29
    State { sprite: SpriteNum::SPR_FIRE, frame: 32775, tics: 2, action: Action::A_Fire, nextstate: StateNum::S_NULL }, // S_FIRE30
    State { sprite: SpriteNum::SPR_PUFF, frame: 1, tics: 4, action: Action::None, nextstate: StateNum::S_SMOKE2 }, // S_SMOKE1
    State { sprite: SpriteNum::SPR_PUFF, frame: 2, tics: 4, action: Action::None, nextstate: StateNum::S_SMOKE3 }, // S_SMOKE2
    State { sprite: SpriteNum::SPR_PUFF, frame: 1, tics: 4, action: Action::None, nextstate: StateNum::S_SMOKE4 }, // S_SMOKE3
    State { sprite: SpriteNum::SPR_PUFF, frame: 2, tics: 4, action: Action::None, nextstate: StateNum::S_SMOKE5 }, // S_SMOKE4
    State { sprite: SpriteNum::SPR_PUFF, frame: 3, tics: 4, action: Action::None, nextstate: StateNum::S_NULL }, // S_SMOKE5
    State { sprite: SpriteNum::SPR_FATB, frame: 32768, tics: 2, action: Action::A_Tracer, nextstate: StateNum::S_TRACER2 }, // S_TRACER
    State { sprite: SpriteNum::SPR_FATB, frame: 32769, tics: 2, action: Action::A_Tracer, nextstate: StateNum::S_TRACER }, // S_TRACER2
    State { sprite: SpriteNum::SPR_FBXP, frame: 32768, tics: 8, action: Action::None, nextstate: StateNum::S_TRACEEXP2 }, // S_TRACEEXP1
    State { sprite: SpriteNum::SPR_FBXP, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_TRACEEXP3 }, // S_TRACEEXP2
    State { sprite: SpriteNum::SPR_FBXP, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_NULL }, // S_TRACEEXP3
    State { sprite: SpriteNum::SPR_SKEL, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SKEL_STND2 }, // S_SKEL_STND
    State { sprite: SpriteNum::SPR_SKEL, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SKEL_STND }, // S_SKEL_STND2
    State { sprite: SpriteNum::SPR_SKEL, frame: 0, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN2 }, // S_SKEL_RUN1
    State { sprite: SpriteNum::SPR_SKEL, frame: 0, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN3 }, // S_SKEL_RUN2
    State { sprite: SpriteNum::SPR_SKEL, frame: 1, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN4 }, // S_SKEL_RUN3
    State { sprite: SpriteNum::SPR_SKEL, frame: 1, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN5 }, // S_SKEL_RUN4
    State { sprite: SpriteNum::SPR_SKEL, frame: 2, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN6 }, // S_SKEL_RUN5
    State { sprite: SpriteNum::SPR_SKEL, frame: 2, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN7 }, // S_SKEL_RUN6
    State { sprite: SpriteNum::SPR_SKEL, frame: 3, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN8 }, // S_SKEL_RUN7
    State { sprite: SpriteNum::SPR_SKEL, frame: 3, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN9 }, // S_SKEL_RUN8
    State { sprite: SpriteNum::SPR_SKEL, frame: 4, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN10 }, // S_SKEL_RUN9
    State { sprite: SpriteNum::SPR_SKEL, frame: 4, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN11 }, // S_SKEL_RUN10
    State { sprite: SpriteNum::SPR_SKEL, frame: 5, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN12 }, // S_SKEL_RUN11
    State { sprite: SpriteNum::SPR_SKEL, frame: 5, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SKEL_RUN1 }, // S_SKEL_RUN12
    State { sprite: SpriteNum::SPR_SKEL, frame: 6, tics: 0, action: Action::A_FaceTarget, nextstate: StateNum::S_SKEL_FIST2 }, // S_SKEL_FIST1
    State { sprite: SpriteNum::SPR_SKEL, frame: 6, tics: 6, action: Action::A_SkelWhoosh, nextstate: StateNum::S_SKEL_FIST3 }, // S_SKEL_FIST2
    State { sprite: SpriteNum::SPR_SKEL, frame: 7, tics: 6, action: Action::A_FaceTarget, nextstate: StateNum::S_SKEL_FIST4 }, // S_SKEL_FIST3
    State { sprite: SpriteNum::SPR_SKEL, frame: 8, tics: 6, action: Action::A_SkelFist, nextstate: StateNum::S_SKEL_RUN1 }, // S_SKEL_FIST4
    State { sprite: SpriteNum::SPR_SKEL, frame: 32777, tics: 0, action: Action::A_FaceTarget, nextstate: StateNum::S_SKEL_MISS2 }, // S_SKEL_MISS1
    State { sprite: SpriteNum::SPR_SKEL, frame: 32777, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_SKEL_MISS3 }, // S_SKEL_MISS2
    State { sprite: SpriteNum::SPR_SKEL, frame: 10, tics: 10, action: Action::A_SkelMissile, nextstate: StateNum::S_SKEL_MISS4 }, // S_SKEL_MISS3
    State { sprite: SpriteNum::SPR_SKEL, frame: 10, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_SKEL_RUN1 }, // S_SKEL_MISS4
    State { sprite: SpriteNum::SPR_SKEL, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_PAIN2 }, // S_SKEL_PAIN
    State { sprite: SpriteNum::SPR_SKEL, frame: 11, tics: 5, action: Action::A_Pain, nextstate: StateNum::S_SKEL_RUN1 }, // S_SKEL_PAIN2
    State { sprite: SpriteNum::SPR_SKEL, frame: 11, tics: 7, action: Action::None, nextstate: StateNum::S_SKEL_DIE2 }, // S_SKEL_DIE1
    State { sprite: SpriteNum::SPR_SKEL, frame: 12, tics: 7, action: Action::None, nextstate: StateNum::S_SKEL_DIE3 }, // S_SKEL_DIE2
    State { sprite: SpriteNum::SPR_SKEL, frame: 13, tics: 7, action: Action::A_Scream, nextstate: StateNum::S_SKEL_DIE4 }, // S_SKEL_DIE3
    State { sprite: SpriteNum::SPR_SKEL, frame: 14, tics: 7, action: Action::A_Fall, nextstate: StateNum::S_SKEL_DIE5 }, // S_SKEL_DIE4
    State { sprite: SpriteNum::SPR_SKEL, frame: 15, tics: 7, action: Action::None, nextstate: StateNum::S_SKEL_DIE6 }, // S_SKEL_DIE5
    State { sprite: SpriteNum::SPR_SKEL, frame: 16, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SKEL_DIE6
    State { sprite: SpriteNum::SPR_SKEL, frame: 16, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_RAISE2 }, // S_SKEL_RAISE1
    State { sprite: SpriteNum::SPR_SKEL, frame: 15, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_RAISE3 }, // S_SKEL_RAISE2
    State { sprite: SpriteNum::SPR_SKEL, frame: 14, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_RAISE4 }, // S_SKEL_RAISE3
    State { sprite: SpriteNum::SPR_SKEL, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_RAISE5 }, // S_SKEL_RAISE4
    State { sprite: SpriteNum::SPR_SKEL, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_RAISE6 }, // S_SKEL_RAISE5
    State { sprite: SpriteNum::SPR_SKEL, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_SKEL_RUN1 }, // S_SKEL_RAISE6
    State { sprite: SpriteNum::SPR_MANF, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_FATSHOT2 }, // S_FATSHOT1
    State { sprite: SpriteNum::SPR_MANF, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_FATSHOT1 }, // S_FATSHOT2
    State { sprite: SpriteNum::SPR_MISL, frame: 32769, tics: 8, action: Action::None, nextstate: StateNum::S_FATSHOTX2 }, // S_FATSHOTX1
    State { sprite: SpriteNum::SPR_MISL, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_FATSHOTX3 }, // S_FATSHOTX2
    State { sprite: SpriteNum::SPR_MISL, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_NULL }, // S_FATSHOTX3
    State { sprite: SpriteNum::SPR_FATT, frame: 0, tics: 15, action: Action::A_Look, nextstate: StateNum::S_FATT_STND2 }, // S_FATT_STND
    State { sprite: SpriteNum::SPR_FATT, frame: 1, tics: 15, action: Action::A_Look, nextstate: StateNum::S_FATT_STND }, // S_FATT_STND2
    State { sprite: SpriteNum::SPR_FATT, frame: 0, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN2 }, // S_FATT_RUN1
    State { sprite: SpriteNum::SPR_FATT, frame: 0, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN3 }, // S_FATT_RUN2
    State { sprite: SpriteNum::SPR_FATT, frame: 1, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN4 }, // S_FATT_RUN3
    State { sprite: SpriteNum::SPR_FATT, frame: 1, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN5 }, // S_FATT_RUN4
    State { sprite: SpriteNum::SPR_FATT, frame: 2, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN6 }, // S_FATT_RUN5
    State { sprite: SpriteNum::SPR_FATT, frame: 2, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN7 }, // S_FATT_RUN6
    State { sprite: SpriteNum::SPR_FATT, frame: 3, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN8 }, // S_FATT_RUN7
    State { sprite: SpriteNum::SPR_FATT, frame: 3, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN9 }, // S_FATT_RUN8
    State { sprite: SpriteNum::SPR_FATT, frame: 4, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN10 }, // S_FATT_RUN9
    State { sprite: SpriteNum::SPR_FATT, frame: 4, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN11 }, // S_FATT_RUN10
    State { sprite: SpriteNum::SPR_FATT, frame: 5, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN12 }, // S_FATT_RUN11
    State { sprite: SpriteNum::SPR_FATT, frame: 5, tics: 4, action: Action::A_Chase, nextstate: StateNum::S_FATT_RUN1 }, // S_FATT_RUN12
    State { sprite: SpriteNum::SPR_FATT, frame: 6, tics: 20, action: Action::A_FatRaise, nextstate: StateNum::S_FATT_ATK2 }, // S_FATT_ATK1
    State { sprite: SpriteNum::SPR_FATT, frame: 32775, tics: 10, action: Action::A_FatAttack1, nextstate: StateNum::S_FATT_ATK3 }, // S_FATT_ATK2
    State { sprite: SpriteNum::SPR_FATT, frame: 8, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_FATT_ATK4 }, // S_FATT_ATK3
    State { sprite: SpriteNum::SPR_FATT, frame: 6, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_FATT_ATK5 }, // S_FATT_ATK4
    State { sprite: SpriteNum::SPR_FATT, frame: 32775, tics: 10, action: Action::A_FatAttack2, nextstate: StateNum::S_FATT_ATK6 }, // S_FATT_ATK5
    State { sprite: SpriteNum::SPR_FATT, frame: 8, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_FATT_ATK7 }, // S_FATT_ATK6
    State { sprite: SpriteNum::SPR_FATT, frame: 6, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_FATT_ATK8 }, // S_FATT_ATK7
    State { sprite: SpriteNum::SPR_FATT, frame: 32775, tics: 10, action: Action::A_FatAttack3, nextstate: StateNum::S_FATT_ATK9 }, // S_FATT_ATK8
    State { sprite: SpriteNum::SPR_FATT, frame: 8, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_FATT_ATK10 }, // S_FATT_ATK9
    State { sprite: SpriteNum::SPR_FATT, frame: 6, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_FATT_RUN1 }, // S_FATT_ATK10
    State { sprite: SpriteNum::SPR_FATT, frame: 9, tics: 3, action: Action::None, nextstate: StateNum::S_FATT_PAIN2 }, // S_FATT_PAIN
    State { sprite: SpriteNum::SPR_FATT, frame: 9, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_FATT_RUN1 }, // S_FATT_PAIN2
    State { sprite: SpriteNum::SPR_FATT, frame: 10, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE2 }, // S_FATT_DIE1
    State { sprite: SpriteNum::SPR_FATT, frame: 11, tics: 6, action: Action::A_Scream, nextstate: StateNum::S_FATT_DIE3 }, // S_FATT_DIE2
    State { sprite: SpriteNum::SPR_FATT, frame: 12, tics: 6, action: Action::A_Fall, nextstate: StateNum::S_FATT_DIE4 }, // S_FATT_DIE3
    State { sprite: SpriteNum::SPR_FATT, frame: 13, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE5 }, // S_FATT_DIE4
    State { sprite: SpriteNum::SPR_FATT, frame: 14, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE6 }, // S_FATT_DIE5
    State { sprite: SpriteNum::SPR_FATT, frame: 15, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE7 }, // S_FATT_DIE6
    State { sprite: SpriteNum::SPR_FATT, frame: 16, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE8 }, // S_FATT_DIE7
    State { sprite: SpriteNum::SPR_FATT, frame: 17, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE9 }, // S_FATT_DIE8
    State { sprite: SpriteNum::SPR_FATT, frame: 18, tics: 6, action: Action::None, nextstate: StateNum::S_FATT_DIE10 }, // S_FATT_DIE9
    State { sprite: SpriteNum::SPR_FATT, frame: 19, tics: -1, action: Action::A_BossDeath, nextstate: StateNum::S_NULL }, // S_FATT_DIE10
    State { sprite: SpriteNum::SPR_FATT, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE2 }, // S_FATT_RAISE1
    State { sprite: SpriteNum::SPR_FATT, frame: 16, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE3 }, // S_FATT_RAISE2
    State { sprite: SpriteNum::SPR_FATT, frame: 15, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE4 }, // S_FATT_RAISE3
    State { sprite: SpriteNum::SPR_FATT, frame: 14, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE5 }, // S_FATT_RAISE4
    State { sprite: SpriteNum::SPR_FATT, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE6 }, // S_FATT_RAISE5
    State { sprite: SpriteNum::SPR_FATT, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE7 }, // S_FATT_RAISE6
    State { sprite: SpriteNum::SPR_FATT, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RAISE8 }, // S_FATT_RAISE7
    State { sprite: SpriteNum::SPR_FATT, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_FATT_RUN1 }, // S_FATT_RAISE8
    State { sprite: SpriteNum::SPR_CPOS, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_CPOS_STND2 }, // S_CPOS_STND
    State { sprite: SpriteNum::SPR_CPOS, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_CPOS_STND }, // S_CPOS_STND2
    State { sprite: SpriteNum::SPR_CPOS, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN2 }, // S_CPOS_RUN1
    State { sprite: SpriteNum::SPR_CPOS, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN3 }, // S_CPOS_RUN2
    State { sprite: SpriteNum::SPR_CPOS, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN4 }, // S_CPOS_RUN3
    State { sprite: SpriteNum::SPR_CPOS, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN5 }, // S_CPOS_RUN4
    State { sprite: SpriteNum::SPR_CPOS, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN6 }, // S_CPOS_RUN5
    State { sprite: SpriteNum::SPR_CPOS, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN7 }, // S_CPOS_RUN6
    State { sprite: SpriteNum::SPR_CPOS, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN8 }, // S_CPOS_RUN7
    State { sprite: SpriteNum::SPR_CPOS, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CPOS_RUN1 }, // S_CPOS_RUN8
    State { sprite: SpriteNum::SPR_CPOS, frame: 4, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_CPOS_ATK2 }, // S_CPOS_ATK1
    State { sprite: SpriteNum::SPR_CPOS, frame: 32773, tics: 4, action: Action::A_CPosAttack, nextstate: StateNum::S_CPOS_ATK3 }, // S_CPOS_ATK2
    State { sprite: SpriteNum::SPR_CPOS, frame: 32772, tics: 4, action: Action::A_CPosAttack, nextstate: StateNum::S_CPOS_ATK4 }, // S_CPOS_ATK3
    State { sprite: SpriteNum::SPR_CPOS, frame: 5, tics: 1, action: Action::A_CPosRefire, nextstate: StateNum::S_CPOS_ATK2 }, // S_CPOS_ATK4
    State { sprite: SpriteNum::SPR_CPOS, frame: 6, tics: 3, action: Action::None, nextstate: StateNum::S_CPOS_PAIN2 }, // S_CPOS_PAIN
    State { sprite: SpriteNum::SPR_CPOS, frame: 6, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_CPOS_RUN1 }, // S_CPOS_PAIN2
    State { sprite: SpriteNum::SPR_CPOS, frame: 7, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_DIE2 }, // S_CPOS_DIE1
    State { sprite: SpriteNum::SPR_CPOS, frame: 8, tics: 5, action: Action::A_Scream, nextstate: StateNum::S_CPOS_DIE3 }, // S_CPOS_DIE2
    State { sprite: SpriteNum::SPR_CPOS, frame: 9, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_CPOS_DIE4 }, // S_CPOS_DIE3
    State { sprite: SpriteNum::SPR_CPOS, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_DIE5 }, // S_CPOS_DIE4
    State { sprite: SpriteNum::SPR_CPOS, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_DIE6 }, // S_CPOS_DIE5
    State { sprite: SpriteNum::SPR_CPOS, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_DIE7 }, // S_CPOS_DIE6
    State { sprite: SpriteNum::SPR_CPOS, frame: 13, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CPOS_DIE7
    State { sprite: SpriteNum::SPR_CPOS, frame: 14, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_XDIE2 }, // S_CPOS_XDIE1
    State { sprite: SpriteNum::SPR_CPOS, frame: 15, tics: 5, action: Action::A_XScream, nextstate: StateNum::S_CPOS_XDIE3 }, // S_CPOS_XDIE2
    State { sprite: SpriteNum::SPR_CPOS, frame: 16, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_CPOS_XDIE4 }, // S_CPOS_XDIE3
    State { sprite: SpriteNum::SPR_CPOS, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_XDIE5 }, // S_CPOS_XDIE4
    State { sprite: SpriteNum::SPR_CPOS, frame: 18, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_XDIE6 }, // S_CPOS_XDIE5
    State { sprite: SpriteNum::SPR_CPOS, frame: 19, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CPOS_XDIE6
    State { sprite: SpriteNum::SPR_CPOS, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RAISE2 }, // S_CPOS_RAISE1
    State { sprite: SpriteNum::SPR_CPOS, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RAISE3 }, // S_CPOS_RAISE2
    State { sprite: SpriteNum::SPR_CPOS, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RAISE4 }, // S_CPOS_RAISE3
    State { sprite: SpriteNum::SPR_CPOS, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RAISE5 }, // S_CPOS_RAISE4
    State { sprite: SpriteNum::SPR_CPOS, frame: 9, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RAISE6 }, // S_CPOS_RAISE5
    State { sprite: SpriteNum::SPR_CPOS, frame: 8, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RAISE7 }, // S_CPOS_RAISE6
    State { sprite: SpriteNum::SPR_CPOS, frame: 7, tics: 5, action: Action::None, nextstate: StateNum::S_CPOS_RUN1 }, // S_CPOS_RAISE7
    State { sprite: SpriteNum::SPR_TROO, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_TROO_STND2 }, // S_TROO_STND
    State { sprite: SpriteNum::SPR_TROO, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_TROO_STND }, // S_TROO_STND2
    State { sprite: SpriteNum::SPR_TROO, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN2 }, // S_TROO_RUN1
    State { sprite: SpriteNum::SPR_TROO, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN3 }, // S_TROO_RUN2
    State { sprite: SpriteNum::SPR_TROO, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN4 }, // S_TROO_RUN3
    State { sprite: SpriteNum::SPR_TROO, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN5 }, // S_TROO_RUN4
    State { sprite: SpriteNum::SPR_TROO, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN6 }, // S_TROO_RUN5
    State { sprite: SpriteNum::SPR_TROO, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN7 }, // S_TROO_RUN6
    State { sprite: SpriteNum::SPR_TROO, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN8 }, // S_TROO_RUN7
    State { sprite: SpriteNum::SPR_TROO, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_TROO_RUN1 }, // S_TROO_RUN8
    State { sprite: SpriteNum::SPR_TROO, frame: 4, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_TROO_ATK2 }, // S_TROO_ATK1
    State { sprite: SpriteNum::SPR_TROO, frame: 5, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_TROO_ATK3 }, // S_TROO_ATK2
    State { sprite: SpriteNum::SPR_TROO, frame: 6, tics: 6, action: Action::A_TroopAttack, nextstate: StateNum::S_TROO_RUN1 }, // S_TROO_ATK3
    State { sprite: SpriteNum::SPR_TROO, frame: 7, tics: 2, action: Action::None, nextstate: StateNum::S_TROO_PAIN2 }, // S_TROO_PAIN
    State { sprite: SpriteNum::SPR_TROO, frame: 7, tics: 2, action: Action::A_Pain, nextstate: StateNum::S_TROO_RUN1 }, // S_TROO_PAIN2
    State { sprite: SpriteNum::SPR_TROO, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_TROO_DIE2 }, // S_TROO_DIE1
    State { sprite: SpriteNum::SPR_TROO, frame: 9, tics: 8, action: Action::A_Scream, nextstate: StateNum::S_TROO_DIE3 }, // S_TROO_DIE2
    State { sprite: SpriteNum::SPR_TROO, frame: 10, tics: 6, action: Action::None, nextstate: StateNum::S_TROO_DIE4 }, // S_TROO_DIE3
    State { sprite: SpriteNum::SPR_TROO, frame: 11, tics: 6, action: Action::A_Fall, nextstate: StateNum::S_TROO_DIE5 }, // S_TROO_DIE4
    State { sprite: SpriteNum::SPR_TROO, frame: 12, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_TROO_DIE5
    State { sprite: SpriteNum::SPR_TROO, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_TROO_XDIE2 }, // S_TROO_XDIE1
    State { sprite: SpriteNum::SPR_TROO, frame: 14, tics: 5, action: Action::A_XScream, nextstate: StateNum::S_TROO_XDIE3 }, // S_TROO_XDIE2
    State { sprite: SpriteNum::SPR_TROO, frame: 15, tics: 5, action: Action::None, nextstate: StateNum::S_TROO_XDIE4 }, // S_TROO_XDIE3
    State { sprite: SpriteNum::SPR_TROO, frame: 16, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_TROO_XDIE5 }, // S_TROO_XDIE4
    State { sprite: SpriteNum::SPR_TROO, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_TROO_XDIE6 }, // S_TROO_XDIE5
    State { sprite: SpriteNum::SPR_TROO, frame: 18, tics: 5, action: Action::None, nextstate: StateNum::S_TROO_XDIE7 }, // S_TROO_XDIE6
    State { sprite: SpriteNum::SPR_TROO, frame: 19, tics: 5, action: Action::None, nextstate: StateNum::S_TROO_XDIE8 }, // S_TROO_XDIE7
    State { sprite: SpriteNum::SPR_TROO, frame: 20, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_TROO_XDIE8
    State { sprite: SpriteNum::SPR_TROO, frame: 12, tics: 8, action: Action::None, nextstate: StateNum::S_TROO_RAISE2 }, // S_TROO_RAISE1
    State { sprite: SpriteNum::SPR_TROO, frame: 11, tics: 8, action: Action::None, nextstate: StateNum::S_TROO_RAISE3 }, // S_TROO_RAISE2
    State { sprite: SpriteNum::SPR_TROO, frame: 10, tics: 6, action: Action::None, nextstate: StateNum::S_TROO_RAISE4 }, // S_TROO_RAISE3
    State { sprite: SpriteNum::SPR_TROO, frame: 9, tics: 6, action: Action::None, nextstate: StateNum::S_TROO_RAISE5 }, // S_TROO_RAISE4
    State { sprite: SpriteNum::SPR_TROO, frame: 8, tics: 6, action: Action::None, nextstate: StateNum::S_TROO_RUN1 }, // S_TROO_RAISE5
    State { sprite: SpriteNum::SPR_SARG, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SARG_STND2 }, // S_SARG_STND
    State { sprite: SpriteNum::SPR_SARG, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SARG_STND }, // S_SARG_STND2
    State { sprite: SpriteNum::SPR_SARG, frame: 0, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN2 }, // S_SARG_RUN1
    State { sprite: SpriteNum::SPR_SARG, frame: 0, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN3 }, // S_SARG_RUN2
    State { sprite: SpriteNum::SPR_SARG, frame: 1, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN4 }, // S_SARG_RUN3
    State { sprite: SpriteNum::SPR_SARG, frame: 1, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN5 }, // S_SARG_RUN4
    State { sprite: SpriteNum::SPR_SARG, frame: 2, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN6 }, // S_SARG_RUN5
    State { sprite: SpriteNum::SPR_SARG, frame: 2, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN7 }, // S_SARG_RUN6
    State { sprite: SpriteNum::SPR_SARG, frame: 3, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN8 }, // S_SARG_RUN7
    State { sprite: SpriteNum::SPR_SARG, frame: 3, tics: 2, action: Action::A_Chase, nextstate: StateNum::S_SARG_RUN1 }, // S_SARG_RUN8
    State { sprite: SpriteNum::SPR_SARG, frame: 4, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_SARG_ATK2 }, // S_SARG_ATK1
    State { sprite: SpriteNum::SPR_SARG, frame: 5, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_SARG_ATK3 }, // S_SARG_ATK2
    State { sprite: SpriteNum::SPR_SARG, frame: 6, tics: 8, action: Action::A_SargAttack, nextstate: StateNum::S_SARG_RUN1 }, // S_SARG_ATK3
    State { sprite: SpriteNum::SPR_SARG, frame: 7, tics: 2, action: Action::None, nextstate: StateNum::S_SARG_PAIN2 }, // S_SARG_PAIN
    State { sprite: SpriteNum::SPR_SARG, frame: 7, tics: 2, action: Action::A_Pain, nextstate: StateNum::S_SARG_RUN1 }, // S_SARG_PAIN2
    State { sprite: SpriteNum::SPR_SARG, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_SARG_DIE2 }, // S_SARG_DIE1
    State { sprite: SpriteNum::SPR_SARG, frame: 9, tics: 8, action: Action::A_Scream, nextstate: StateNum::S_SARG_DIE3 }, // S_SARG_DIE2
    State { sprite: SpriteNum::SPR_SARG, frame: 10, tics: 4, action: Action::None, nextstate: StateNum::S_SARG_DIE4 }, // S_SARG_DIE3
    State { sprite: SpriteNum::SPR_SARG, frame: 11, tics: 4, action: Action::A_Fall, nextstate: StateNum::S_SARG_DIE5 }, // S_SARG_DIE4
    State { sprite: SpriteNum::SPR_SARG, frame: 12, tics: 4, action: Action::None, nextstate: StateNum::S_SARG_DIE6 }, // S_SARG_DIE5
    State { sprite: SpriteNum::SPR_SARG, frame: 13, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SARG_DIE6
    State { sprite: SpriteNum::SPR_SARG, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_SARG_RAISE2 }, // S_SARG_RAISE1
    State { sprite: SpriteNum::SPR_SARG, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_SARG_RAISE3 }, // S_SARG_RAISE2
    State { sprite: SpriteNum::SPR_SARG, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_SARG_RAISE4 }, // S_SARG_RAISE3
    State { sprite: SpriteNum::SPR_SARG, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_SARG_RAISE5 }, // S_SARG_RAISE4
    State { sprite: SpriteNum::SPR_SARG, frame: 9, tics: 5, action: Action::None, nextstate: StateNum::S_SARG_RAISE6 }, // S_SARG_RAISE5
    State { sprite: SpriteNum::SPR_SARG, frame: 8, tics: 5, action: Action::None, nextstate: StateNum::S_SARG_RUN1 }, // S_SARG_RAISE6
    State { sprite: SpriteNum::SPR_HEAD, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_HEAD_STND }, // S_HEAD_STND
    State { sprite: SpriteNum::SPR_HEAD, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_HEAD_RUN1 }, // S_HEAD_RUN1
    State { sprite: SpriteNum::SPR_HEAD, frame: 1, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_HEAD_ATK2 }, // S_HEAD_ATK1
    State { sprite: SpriteNum::SPR_HEAD, frame: 2, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_HEAD_ATK3 }, // S_HEAD_ATK2
    State { sprite: SpriteNum::SPR_HEAD, frame: 32771, tics: 5, action: Action::A_HeadAttack, nextstate: StateNum::S_HEAD_RUN1 }, // S_HEAD_ATK3
    State { sprite: SpriteNum::SPR_HEAD, frame: 4, tics: 3, action: Action::None, nextstate: StateNum::S_HEAD_PAIN2 }, // S_HEAD_PAIN
    State { sprite: SpriteNum::SPR_HEAD, frame: 4, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_HEAD_PAIN3 }, // S_HEAD_PAIN2
    State { sprite: SpriteNum::SPR_HEAD, frame: 5, tics: 6, action: Action::None, nextstate: StateNum::S_HEAD_RUN1 }, // S_HEAD_PAIN3
    State { sprite: SpriteNum::SPR_HEAD, frame: 6, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_DIE2 }, // S_HEAD_DIE1
    State { sprite: SpriteNum::SPR_HEAD, frame: 7, tics: 8, action: Action::A_Scream, nextstate: StateNum::S_HEAD_DIE3 }, // S_HEAD_DIE2
    State { sprite: SpriteNum::SPR_HEAD, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_DIE4 }, // S_HEAD_DIE3
    State { sprite: SpriteNum::SPR_HEAD, frame: 9, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_DIE5 }, // S_HEAD_DIE4
    State { sprite: SpriteNum::SPR_HEAD, frame: 10, tics: 8, action: Action::A_Fall, nextstate: StateNum::S_HEAD_DIE6 }, // S_HEAD_DIE5
    State { sprite: SpriteNum::SPR_HEAD, frame: 11, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HEAD_DIE6
    State { sprite: SpriteNum::SPR_HEAD, frame: 11, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_RAISE2 }, // S_HEAD_RAISE1
    State { sprite: SpriteNum::SPR_HEAD, frame: 10, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_RAISE3 }, // S_HEAD_RAISE2
    State { sprite: SpriteNum::SPR_HEAD, frame: 9, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_RAISE4 }, // S_HEAD_RAISE3
    State { sprite: SpriteNum::SPR_HEAD, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_RAISE5 }, // S_HEAD_RAISE4
    State { sprite: SpriteNum::SPR_HEAD, frame: 7, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_RAISE6 }, // S_HEAD_RAISE5
    State { sprite: SpriteNum::SPR_HEAD, frame: 6, tics: 8, action: Action::None, nextstate: StateNum::S_HEAD_RUN1 }, // S_HEAD_RAISE6
    State { sprite: SpriteNum::SPR_BAL7, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_BRBALL2 }, // S_BRBALL1
    State { sprite: SpriteNum::SPR_BAL7, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_BRBALL1 }, // S_BRBALL2
    State { sprite: SpriteNum::SPR_BAL7, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_BRBALLX2 }, // S_BRBALLX1
    State { sprite: SpriteNum::SPR_BAL7, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_BRBALLX3 }, // S_BRBALLX2
    State { sprite: SpriteNum::SPR_BAL7, frame: 32772, tics: 6, action: Action::None, nextstate: StateNum::S_NULL }, // S_BRBALLX3
    State { sprite: SpriteNum::SPR_BOSS, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BOSS_STND2 }, // S_BOSS_STND
    State { sprite: SpriteNum::SPR_BOSS, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BOSS_STND }, // S_BOSS_STND2
    State { sprite: SpriteNum::SPR_BOSS, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN2 }, // S_BOSS_RUN1
    State { sprite: SpriteNum::SPR_BOSS, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN3 }, // S_BOSS_RUN2
    State { sprite: SpriteNum::SPR_BOSS, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN4 }, // S_BOSS_RUN3
    State { sprite: SpriteNum::SPR_BOSS, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN5 }, // S_BOSS_RUN4
    State { sprite: SpriteNum::SPR_BOSS, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN6 }, // S_BOSS_RUN5
    State { sprite: SpriteNum::SPR_BOSS, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN7 }, // S_BOSS_RUN6
    State { sprite: SpriteNum::SPR_BOSS, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN8 }, // S_BOSS_RUN7
    State { sprite: SpriteNum::SPR_BOSS, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOSS_RUN1 }, // S_BOSS_RUN8
    State { sprite: SpriteNum::SPR_BOSS, frame: 4, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_BOSS_ATK2 }, // S_BOSS_ATK1
    State { sprite: SpriteNum::SPR_BOSS, frame: 5, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_BOSS_ATK3 }, // S_BOSS_ATK2
    State { sprite: SpriteNum::SPR_BOSS, frame: 6, tics: 8, action: Action::A_BruisAttack, nextstate: StateNum::S_BOSS_RUN1 }, // S_BOSS_ATK3
    State { sprite: SpriteNum::SPR_BOSS, frame: 7, tics: 2, action: Action::None, nextstate: StateNum::S_BOSS_PAIN2 }, // S_BOSS_PAIN
    State { sprite: SpriteNum::SPR_BOSS, frame: 7, tics: 2, action: Action::A_Pain, nextstate: StateNum::S_BOSS_RUN1 }, // S_BOSS_PAIN2
    State { sprite: SpriteNum::SPR_BOSS, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_DIE2 }, // S_BOSS_DIE1
    State { sprite: SpriteNum::SPR_BOSS, frame: 9, tics: 8, action: Action::A_Scream, nextstate: StateNum::S_BOSS_DIE3 }, // S_BOSS_DIE2
    State { sprite: SpriteNum::SPR_BOSS, frame: 10, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_DIE4 }, // S_BOSS_DIE3
    State { sprite: SpriteNum::SPR_BOSS, frame: 11, tics: 8, action: Action::A_Fall, nextstate: StateNum::S_BOSS_DIE5 }, // S_BOSS_DIE4
    State { sprite: SpriteNum::SPR_BOSS, frame: 12, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_DIE6 }, // S_BOSS_DIE5
    State { sprite: SpriteNum::SPR_BOSS, frame: 13, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_DIE7 }, // S_BOSS_DIE6
    State { sprite: SpriteNum::SPR_BOSS, frame: 14, tics: -1, action: Action::A_BossDeath, nextstate: StateNum::S_NULL }, // S_BOSS_DIE7
    State { sprite: SpriteNum::SPR_BOSS, frame: 14, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RAISE2 }, // S_BOSS_RAISE1
    State { sprite: SpriteNum::SPR_BOSS, frame: 13, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RAISE3 }, // S_BOSS_RAISE2
    State { sprite: SpriteNum::SPR_BOSS, frame: 12, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RAISE4 }, // S_BOSS_RAISE3
    State { sprite: SpriteNum::SPR_BOSS, frame: 11, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RAISE5 }, // S_BOSS_RAISE4
    State { sprite: SpriteNum::SPR_BOSS, frame: 10, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RAISE6 }, // S_BOSS_RAISE5
    State { sprite: SpriteNum::SPR_BOSS, frame: 9, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RAISE7 }, // S_BOSS_RAISE6
    State { sprite: SpriteNum::SPR_BOSS, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_BOSS_RUN1 }, // S_BOSS_RAISE7
    State { sprite: SpriteNum::SPR_BOS2, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BOS2_STND2 }, // S_BOS2_STND
    State { sprite: SpriteNum::SPR_BOS2, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BOS2_STND }, // S_BOS2_STND2
    State { sprite: SpriteNum::SPR_BOS2, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN2 }, // S_BOS2_RUN1
    State { sprite: SpriteNum::SPR_BOS2, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN3 }, // S_BOS2_RUN2
    State { sprite: SpriteNum::SPR_BOS2, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN4 }, // S_BOS2_RUN3
    State { sprite: SpriteNum::SPR_BOS2, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN5 }, // S_BOS2_RUN4
    State { sprite: SpriteNum::SPR_BOS2, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN6 }, // S_BOS2_RUN5
    State { sprite: SpriteNum::SPR_BOS2, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN7 }, // S_BOS2_RUN6
    State { sprite: SpriteNum::SPR_BOS2, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN8 }, // S_BOS2_RUN7
    State { sprite: SpriteNum::SPR_BOS2, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BOS2_RUN1 }, // S_BOS2_RUN8
    State { sprite: SpriteNum::SPR_BOS2, frame: 4, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_BOS2_ATK2 }, // S_BOS2_ATK1
    State { sprite: SpriteNum::SPR_BOS2, frame: 5, tics: 8, action: Action::A_FaceTarget, nextstate: StateNum::S_BOS2_ATK3 }, // S_BOS2_ATK2
    State { sprite: SpriteNum::SPR_BOS2, frame: 6, tics: 8, action: Action::A_BruisAttack, nextstate: StateNum::S_BOS2_RUN1 }, // S_BOS2_ATK3
    State { sprite: SpriteNum::SPR_BOS2, frame: 7, tics: 2, action: Action::None, nextstate: StateNum::S_BOS2_PAIN2 }, // S_BOS2_PAIN
    State { sprite: SpriteNum::SPR_BOS2, frame: 7, tics: 2, action: Action::A_Pain, nextstate: StateNum::S_BOS2_RUN1 }, // S_BOS2_PAIN2
    State { sprite: SpriteNum::SPR_BOS2, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_DIE2 }, // S_BOS2_DIE1
    State { sprite: SpriteNum::SPR_BOS2, frame: 9, tics: 8, action: Action::A_Scream, nextstate: StateNum::S_BOS2_DIE3 }, // S_BOS2_DIE2
    State { sprite: SpriteNum::SPR_BOS2, frame: 10, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_DIE4 }, // S_BOS2_DIE3
    State { sprite: SpriteNum::SPR_BOS2, frame: 11, tics: 8, action: Action::A_Fall, nextstate: StateNum::S_BOS2_DIE5 }, // S_BOS2_DIE4
    State { sprite: SpriteNum::SPR_BOS2, frame: 12, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_DIE6 }, // S_BOS2_DIE5
    State { sprite: SpriteNum::SPR_BOS2, frame: 13, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_DIE7 }, // S_BOS2_DIE6
    State { sprite: SpriteNum::SPR_BOS2, frame: 14, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BOS2_DIE7
    State { sprite: SpriteNum::SPR_BOS2, frame: 14, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RAISE2 }, // S_BOS2_RAISE1
    State { sprite: SpriteNum::SPR_BOS2, frame: 13, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RAISE3 }, // S_BOS2_RAISE2
    State { sprite: SpriteNum::SPR_BOS2, frame: 12, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RAISE4 }, // S_BOS2_RAISE3
    State { sprite: SpriteNum::SPR_BOS2, frame: 11, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RAISE5 }, // S_BOS2_RAISE4
    State { sprite: SpriteNum::SPR_BOS2, frame: 10, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RAISE6 }, // S_BOS2_RAISE5
    State { sprite: SpriteNum::SPR_BOS2, frame: 9, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RAISE7 }, // S_BOS2_RAISE6
    State { sprite: SpriteNum::SPR_BOS2, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_BOS2_RUN1 }, // S_BOS2_RAISE7
    State { sprite: SpriteNum::SPR_SKUL, frame: 32768, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SKULL_STND2 }, // S_SKULL_STND
    State { sprite: SpriteNum::SPR_SKUL, frame: 32769, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SKULL_STND }, // S_SKULL_STND2
    State { sprite: SpriteNum::SPR_SKUL, frame: 32768, tics: 6, action: Action::A_Chase, nextstate: StateNum::S_SKULL_RUN2 }, // S_SKULL_RUN1
    State { sprite: SpriteNum::SPR_SKUL, frame: 32769, tics: 6, action: Action::A_Chase, nextstate: StateNum::S_SKULL_RUN1 }, // S_SKULL_RUN2
    State { sprite: SpriteNum::SPR_SKUL, frame: 32770, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_SKULL_ATK2 }, // S_SKULL_ATK1
    State { sprite: SpriteNum::SPR_SKUL, frame: 32771, tics: 4, action: Action::A_SkullAttack, nextstate: StateNum::S_SKULL_ATK3 }, // S_SKULL_ATK2
    State { sprite: SpriteNum::SPR_SKUL, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_SKULL_ATK4 }, // S_SKULL_ATK3
    State { sprite: SpriteNum::SPR_SKUL, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_SKULL_ATK3 }, // S_SKULL_ATK4
    State { sprite: SpriteNum::SPR_SKUL, frame: 32772, tics: 3, action: Action::None, nextstate: StateNum::S_SKULL_PAIN2 }, // S_SKULL_PAIN
    State { sprite: SpriteNum::SPR_SKUL, frame: 32772, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_SKULL_RUN1 }, // S_SKULL_PAIN2
    State { sprite: SpriteNum::SPR_SKUL, frame: 32773, tics: 6, action: Action::None, nextstate: StateNum::S_SKULL_DIE2 }, // S_SKULL_DIE1
    State { sprite: SpriteNum::SPR_SKUL, frame: 32774, tics: 6, action: Action::A_Scream, nextstate: StateNum::S_SKULL_DIE3 }, // S_SKULL_DIE2
    State { sprite: SpriteNum::SPR_SKUL, frame: 32775, tics: 6, action: Action::None, nextstate: StateNum::S_SKULL_DIE4 }, // S_SKULL_DIE3
    State { sprite: SpriteNum::SPR_SKUL, frame: 32776, tics: 6, action: Action::A_Fall, nextstate: StateNum::S_SKULL_DIE5 }, // S_SKULL_DIE4
    State { sprite: SpriteNum::SPR_SKUL, frame: 9, tics: 6, action: Action::None, nextstate: StateNum::S_SKULL_DIE6 }, // S_SKULL_DIE5
    State { sprite: SpriteNum::SPR_SKUL, frame: 10, tics: 6, action: Action::None, nextstate: StateNum::S_NULL }, // S_SKULL_DIE6
    State { sprite: SpriteNum::SPR_SPID, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SPID_STND2 }, // S_SPID_STND
    State { sprite: SpriteNum::SPR_SPID, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SPID_STND }, // S_SPID_STND2
    State { sprite: SpriteNum::SPR_SPID, frame: 0, tics: 3, action: Action::A_Metal, nextstate: StateNum::S_SPID_RUN2 }, // S_SPID_RUN1
    State { sprite: SpriteNum::SPR_SPID, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN3 }, // S_SPID_RUN2
    State { sprite: SpriteNum::SPR_SPID, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN4 }, // S_SPID_RUN3
    State { sprite: SpriteNum::SPR_SPID, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN5 }, // S_SPID_RUN4
    State { sprite: SpriteNum::SPR_SPID, frame: 2, tics: 3, action: Action::A_Metal, nextstate: StateNum::S_SPID_RUN6 }, // S_SPID_RUN5
    State { sprite: SpriteNum::SPR_SPID, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN7 }, // S_SPID_RUN6
    State { sprite: SpriteNum::SPR_SPID, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN8 }, // S_SPID_RUN7
    State { sprite: SpriteNum::SPR_SPID, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN9 }, // S_SPID_RUN8
    State { sprite: SpriteNum::SPR_SPID, frame: 4, tics: 3, action: Action::A_Metal, nextstate: StateNum::S_SPID_RUN10 }, // S_SPID_RUN9
    State { sprite: SpriteNum::SPR_SPID, frame: 4, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN11 }, // S_SPID_RUN10
    State { sprite: SpriteNum::SPR_SPID, frame: 5, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN12 }, // S_SPID_RUN11
    State { sprite: SpriteNum::SPR_SPID, frame: 5, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SPID_RUN1 }, // S_SPID_RUN12
    State { sprite: SpriteNum::SPR_SPID, frame: 32768, tics: 20, action: Action::A_FaceTarget, nextstate: StateNum::S_SPID_ATK2 }, // S_SPID_ATK1
    State { sprite: SpriteNum::SPR_SPID, frame: 32774, tics: 4, action: Action::A_SPosAttack, nextstate: StateNum::S_SPID_ATK3 }, // S_SPID_ATK2
    State { sprite: SpriteNum::SPR_SPID, frame: 32775, tics: 4, action: Action::A_SPosAttack, nextstate: StateNum::S_SPID_ATK4 }, // S_SPID_ATK3
    State { sprite: SpriteNum::SPR_SPID, frame: 32775, tics: 1, action: Action::A_SpidRefire, nextstate: StateNum::S_SPID_ATK2 }, // S_SPID_ATK4
    State { sprite: SpriteNum::SPR_SPID, frame: 8, tics: 3, action: Action::None, nextstate: StateNum::S_SPID_PAIN2 }, // S_SPID_PAIN
    State { sprite: SpriteNum::SPR_SPID, frame: 8, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_SPID_RUN1 }, // S_SPID_PAIN2
    State { sprite: SpriteNum::SPR_SPID, frame: 9, tics: 20, action: Action::A_Scream, nextstate: StateNum::S_SPID_DIE2 }, // S_SPID_DIE1
    State { sprite: SpriteNum::SPR_SPID, frame: 10, tics: 10, action: Action::A_Fall, nextstate: StateNum::S_SPID_DIE3 }, // S_SPID_DIE2
    State { sprite: SpriteNum::SPR_SPID, frame: 11, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE4 }, // S_SPID_DIE3
    State { sprite: SpriteNum::SPR_SPID, frame: 12, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE5 }, // S_SPID_DIE4
    State { sprite: SpriteNum::SPR_SPID, frame: 13, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE6 }, // S_SPID_DIE5
    State { sprite: SpriteNum::SPR_SPID, frame: 14, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE7 }, // S_SPID_DIE6
    State { sprite: SpriteNum::SPR_SPID, frame: 15, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE8 }, // S_SPID_DIE7
    State { sprite: SpriteNum::SPR_SPID, frame: 16, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE9 }, // S_SPID_DIE8
    State { sprite: SpriteNum::SPR_SPID, frame: 17, tics: 10, action: Action::None, nextstate: StateNum::S_SPID_DIE10 }, // S_SPID_DIE9
    State { sprite: SpriteNum::SPR_SPID, frame: 18, tics: 30, action: Action::None, nextstate: StateNum::S_SPID_DIE11 }, // S_SPID_DIE10
    State { sprite: SpriteNum::SPR_SPID, frame: 18, tics: -1, action: Action::A_BossDeath, nextstate: StateNum::S_NULL }, // S_SPID_DIE11
    State { sprite: SpriteNum::SPR_BSPI, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BSPI_STND2 }, // S_BSPI_STND
    State { sprite: SpriteNum::SPR_BSPI, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BSPI_STND }, // S_BSPI_STND2
    State { sprite: SpriteNum::SPR_BSPI, frame: 0, tics: 20, action: Action::None, nextstate: StateNum::S_BSPI_RUN1 }, // S_BSPI_SIGHT
    State { sprite: SpriteNum::SPR_BSPI, frame: 0, tics: 3, action: Action::A_BabyMetal, nextstate: StateNum::S_BSPI_RUN2 }, // S_BSPI_RUN1
    State { sprite: SpriteNum::SPR_BSPI, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN3 }, // S_BSPI_RUN2
    State { sprite: SpriteNum::SPR_BSPI, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN4 }, // S_BSPI_RUN3
    State { sprite: SpriteNum::SPR_BSPI, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN5 }, // S_BSPI_RUN4
    State { sprite: SpriteNum::SPR_BSPI, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN6 }, // S_BSPI_RUN5
    State { sprite: SpriteNum::SPR_BSPI, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN7 }, // S_BSPI_RUN6
    State { sprite: SpriteNum::SPR_BSPI, frame: 3, tics: 3, action: Action::A_BabyMetal, nextstate: StateNum::S_BSPI_RUN8 }, // S_BSPI_RUN7
    State { sprite: SpriteNum::SPR_BSPI, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN9 }, // S_BSPI_RUN8
    State { sprite: SpriteNum::SPR_BSPI, frame: 4, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN10 }, // S_BSPI_RUN9
    State { sprite: SpriteNum::SPR_BSPI, frame: 4, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN11 }, // S_BSPI_RUN10
    State { sprite: SpriteNum::SPR_BSPI, frame: 5, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN12 }, // S_BSPI_RUN11
    State { sprite: SpriteNum::SPR_BSPI, frame: 5, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_BSPI_RUN1 }, // S_BSPI_RUN12
    State { sprite: SpriteNum::SPR_BSPI, frame: 32768, tics: 20, action: Action::A_FaceTarget, nextstate: StateNum::S_BSPI_ATK2 }, // S_BSPI_ATK1
    State { sprite: SpriteNum::SPR_BSPI, frame: 32774, tics: 4, action: Action::A_BspiAttack, nextstate: StateNum::S_BSPI_ATK3 }, // S_BSPI_ATK2
    State { sprite: SpriteNum::SPR_BSPI, frame: 32775, tics: 4, action: Action::None, nextstate: StateNum::S_BSPI_ATK4 }, // S_BSPI_ATK3
    State { sprite: SpriteNum::SPR_BSPI, frame: 32775, tics: 1, action: Action::A_SpidRefire, nextstate: StateNum::S_BSPI_ATK2 }, // S_BSPI_ATK4
    State { sprite: SpriteNum::SPR_BSPI, frame: 8, tics: 3, action: Action::None, nextstate: StateNum::S_BSPI_PAIN2 }, // S_BSPI_PAIN
    State { sprite: SpriteNum::SPR_BSPI, frame: 8, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_BSPI_RUN1 }, // S_BSPI_PAIN2
    State { sprite: SpriteNum::SPR_BSPI, frame: 9, tics: 20, action: Action::A_Scream, nextstate: StateNum::S_BSPI_DIE2 }, // S_BSPI_DIE1
    State { sprite: SpriteNum::SPR_BSPI, frame: 10, tics: 7, action: Action::A_Fall, nextstate: StateNum::S_BSPI_DIE3 }, // S_BSPI_DIE2
    State { sprite: SpriteNum::SPR_BSPI, frame: 11, tics: 7, action: Action::None, nextstate: StateNum::S_BSPI_DIE4 }, // S_BSPI_DIE3
    State { sprite: SpriteNum::SPR_BSPI, frame: 12, tics: 7, action: Action::None, nextstate: StateNum::S_BSPI_DIE5 }, // S_BSPI_DIE4
    State { sprite: SpriteNum::SPR_BSPI, frame: 13, tics: 7, action: Action::None, nextstate: StateNum::S_BSPI_DIE6 }, // S_BSPI_DIE5
    State { sprite: SpriteNum::SPR_BSPI, frame: 14, tics: 7, action: Action::None, nextstate: StateNum::S_BSPI_DIE7 }, // S_BSPI_DIE6
    State { sprite: SpriteNum::SPR_BSPI, frame: 15, tics: -1, action: Action::A_BossDeath, nextstate: StateNum::S_NULL }, // S_BSPI_DIE7
    State { sprite: SpriteNum::SPR_BSPI, frame: 15, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RAISE2 }, // S_BSPI_RAISE1
    State { sprite: SpriteNum::SPR_BSPI, frame: 14, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RAISE3 }, // S_BSPI_RAISE2
    State { sprite: SpriteNum::SPR_BSPI, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RAISE4 }, // S_BSPI_RAISE3
    State { sprite: SpriteNum::SPR_BSPI, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RAISE5 }, // S_BSPI_RAISE4
    State { sprite: SpriteNum::SPR_BSPI, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RAISE6 }, // S_BSPI_RAISE5
    State { sprite: SpriteNum::SPR_BSPI, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RAISE7 }, // S_BSPI_RAISE6
    State { sprite: SpriteNum::SPR_BSPI, frame: 9, tics: 5, action: Action::None, nextstate: StateNum::S_BSPI_RUN1 }, // S_BSPI_RAISE7
    State { sprite: SpriteNum::SPR_APLS, frame: 32768, tics: 5, action: Action::None, nextstate: StateNum::S_ARACH_PLAZ2 }, // S_ARACH_PLAZ
    State { sprite: SpriteNum::SPR_APLS, frame: 32769, tics: 5, action: Action::None, nextstate: StateNum::S_ARACH_PLAZ }, // S_ARACH_PLAZ2
    State { sprite: SpriteNum::SPR_APBX, frame: 32768, tics: 5, action: Action::None, nextstate: StateNum::S_ARACH_PLEX2 }, // S_ARACH_PLEX
    State { sprite: SpriteNum::SPR_APBX, frame: 32769, tics: 5, action: Action::None, nextstate: StateNum::S_ARACH_PLEX3 }, // S_ARACH_PLEX2
    State { sprite: SpriteNum::SPR_APBX, frame: 32770, tics: 5, action: Action::None, nextstate: StateNum::S_ARACH_PLEX4 }, // S_ARACH_PLEX3
    State { sprite: SpriteNum::SPR_APBX, frame: 32771, tics: 5, action: Action::None, nextstate: StateNum::S_ARACH_PLEX5 }, // S_ARACH_PLEX4
    State { sprite: SpriteNum::SPR_APBX, frame: 32772, tics: 5, action: Action::None, nextstate: StateNum::S_NULL }, // S_ARACH_PLEX5
    State { sprite: SpriteNum::SPR_CYBR, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_CYBER_STND2 }, // S_CYBER_STND
    State { sprite: SpriteNum::SPR_CYBR, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_CYBER_STND }, // S_CYBER_STND2
    State { sprite: SpriteNum::SPR_CYBR, frame: 0, tics: 3, action: Action::A_Hoof, nextstate: StateNum::S_CYBER_RUN2 }, // S_CYBER_RUN1
    State { sprite: SpriteNum::SPR_CYBR, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CYBER_RUN3 }, // S_CYBER_RUN2
    State { sprite: SpriteNum::SPR_CYBR, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CYBER_RUN4 }, // S_CYBER_RUN3
    State { sprite: SpriteNum::SPR_CYBR, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CYBER_RUN5 }, // S_CYBER_RUN4
    State { sprite: SpriteNum::SPR_CYBR, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CYBER_RUN6 }, // S_CYBER_RUN5
    State { sprite: SpriteNum::SPR_CYBR, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CYBER_RUN7 }, // S_CYBER_RUN6
    State { sprite: SpriteNum::SPR_CYBR, frame: 3, tics: 3, action: Action::A_Metal, nextstate: StateNum::S_CYBER_RUN8 }, // S_CYBER_RUN7
    State { sprite: SpriteNum::SPR_CYBR, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_CYBER_RUN1 }, // S_CYBER_RUN8
    State { sprite: SpriteNum::SPR_CYBR, frame: 4, tics: 6, action: Action::A_FaceTarget, nextstate: StateNum::S_CYBER_ATK2 }, // S_CYBER_ATK1
    State { sprite: SpriteNum::SPR_CYBR, frame: 5, tics: 12, action: Action::A_CyberAttack, nextstate: StateNum::S_CYBER_ATK3 }, // S_CYBER_ATK2
    State { sprite: SpriteNum::SPR_CYBR, frame: 4, tics: 12, action: Action::A_FaceTarget, nextstate: StateNum::S_CYBER_ATK4 }, // S_CYBER_ATK3
    State { sprite: SpriteNum::SPR_CYBR, frame: 5, tics: 12, action: Action::A_CyberAttack, nextstate: StateNum::S_CYBER_ATK5 }, // S_CYBER_ATK4
    State { sprite: SpriteNum::SPR_CYBR, frame: 4, tics: 12, action: Action::A_FaceTarget, nextstate: StateNum::S_CYBER_ATK6 }, // S_CYBER_ATK5
    State { sprite: SpriteNum::SPR_CYBR, frame: 5, tics: 12, action: Action::A_CyberAttack, nextstate: StateNum::S_CYBER_RUN1 }, // S_CYBER_ATK6
    State { sprite: SpriteNum::SPR_CYBR, frame: 6, tics: 10, action: Action::A_Pain, nextstate: StateNum::S_CYBER_RUN1 }, // S_CYBER_PAIN
    State { sprite: SpriteNum::SPR_CYBR, frame: 7, tics: 10, action: Action::None, nextstate: StateNum::S_CYBER_DIE2 }, // S_CYBER_DIE1
    State { sprite: SpriteNum::SPR_CYBR, frame: 8, tics: 10, action: Action::A_Scream, nextstate: StateNum::S_CYBER_DIE3 }, // S_CYBER_DIE2
    State { sprite: SpriteNum::SPR_CYBR, frame: 9, tics: 10, action: Action::None, nextstate: StateNum::S_CYBER_DIE4 }, // S_CYBER_DIE3
    State { sprite: SpriteNum::SPR_CYBR, frame: 10, tics: 10, action: Action::None, nextstate: StateNum::S_CYBER_DIE5 }, // S_CYBER_DIE4
    State { sprite: SpriteNum::SPR_CYBR, frame: 11, tics: 10, action: Action::None, nextstate: StateNum::S_CYBER_DIE6 }, // S_CYBER_DIE5
    State { sprite: SpriteNum::SPR_CYBR, frame: 12, tics: 10, action: Action::A_Fall, nextstate: StateNum::S_CYBER_DIE7 }, // S_CYBER_DIE6
    State { sprite: SpriteNum::SPR_CYBR, frame: 13, tics: 10, action: Action::None, nextstate: StateNum::S_CYBER_DIE8 }, // S_CYBER_DIE7
    State { sprite: SpriteNum::SPR_CYBR, frame: 14, tics: 10, action: Action::None, nextstate: StateNum::S_CYBER_DIE9 }, // S_CYBER_DIE8
    State { sprite: SpriteNum::SPR_CYBR, frame: 15, tics: 30, action: Action::None, nextstate: StateNum::S_CYBER_DIE10 }, // S_CYBER_DIE9
    State { sprite: SpriteNum::SPR_CYBR, frame: 15, tics: -1, action: Action::A_BossDeath, nextstate: StateNum::S_NULL }, // S_CYBER_DIE10
    State { sprite: SpriteNum::SPR_PAIN, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_PAIN_STND }, // S_PAIN_STND
    State { sprite: SpriteNum::SPR_PAIN, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_PAIN_RUN2 }, // S_PAIN_RUN1
    State { sprite: SpriteNum::SPR_PAIN, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_PAIN_RUN3 }, // S_PAIN_RUN2
    State { sprite: SpriteNum::SPR_PAIN, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_PAIN_RUN4 }, // S_PAIN_RUN3
    State { sprite: SpriteNum::SPR_PAIN, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_PAIN_RUN5 }, // S_PAIN_RUN4
    State { sprite: SpriteNum::SPR_PAIN, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_PAIN_RUN6 }, // S_PAIN_RUN5
    State { sprite: SpriteNum::SPR_PAIN, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_PAIN_RUN1 }, // S_PAIN_RUN6
    State { sprite: SpriteNum::SPR_PAIN, frame: 3, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_PAIN_ATK2 }, // S_PAIN_ATK1
    State { sprite: SpriteNum::SPR_PAIN, frame: 4, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_PAIN_ATK3 }, // S_PAIN_ATK2
    State { sprite: SpriteNum::SPR_PAIN, frame: 32773, tics: 5, action: Action::A_FaceTarget, nextstate: StateNum::S_PAIN_ATK4 }, // S_PAIN_ATK3
    State { sprite: SpriteNum::SPR_PAIN, frame: 32773, tics: 0, action: Action::A_PainAttack, nextstate: StateNum::S_PAIN_RUN1 }, // S_PAIN_ATK4
    State { sprite: SpriteNum::SPR_PAIN, frame: 6, tics: 6, action: Action::None, nextstate: StateNum::S_PAIN_PAIN2 }, // S_PAIN_PAIN
    State { sprite: SpriteNum::SPR_PAIN, frame: 6, tics: 6, action: Action::A_Pain, nextstate: StateNum::S_PAIN_RUN1 }, // S_PAIN_PAIN2
    State { sprite: SpriteNum::SPR_PAIN, frame: 32775, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_DIE2 }, // S_PAIN_DIE1
    State { sprite: SpriteNum::SPR_PAIN, frame: 32776, tics: 8, action: Action::A_Scream, nextstate: StateNum::S_PAIN_DIE3 }, // S_PAIN_DIE2
    State { sprite: SpriteNum::SPR_PAIN, frame: 32777, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_DIE4 }, // S_PAIN_DIE3
    State { sprite: SpriteNum::SPR_PAIN, frame: 32778, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_DIE5 }, // S_PAIN_DIE4
    State { sprite: SpriteNum::SPR_PAIN, frame: 32779, tics: 8, action: Action::A_PainDie, nextstate: StateNum::S_PAIN_DIE6 }, // S_PAIN_DIE5
    State { sprite: SpriteNum::SPR_PAIN, frame: 32780, tics: 8, action: Action::None, nextstate: StateNum::S_NULL }, // S_PAIN_DIE6
    State { sprite: SpriteNum::SPR_PAIN, frame: 12, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_RAISE2 }, // S_PAIN_RAISE1
    State { sprite: SpriteNum::SPR_PAIN, frame: 11, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_RAISE3 }, // S_PAIN_RAISE2
    State { sprite: SpriteNum::SPR_PAIN, frame: 10, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_RAISE4 }, // S_PAIN_RAISE3
    State { sprite: SpriteNum::SPR_PAIN, frame: 9, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_RAISE5 }, // S_PAIN_RAISE4
    State { sprite: SpriteNum::SPR_PAIN, frame: 8, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_RAISE6 }, // S_PAIN_RAISE5
    State { sprite: SpriteNum::SPR_PAIN, frame: 7, tics: 8, action: Action::None, nextstate: StateNum::S_PAIN_RUN1 }, // S_PAIN_RAISE6
    State { sprite: SpriteNum::SPR_SSWV, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SSWV_STND2 }, // S_SSWV_STND
    State { sprite: SpriteNum::SPR_SSWV, frame: 1, tics: 10, action: Action::A_Look, nextstate: StateNum::S_SSWV_STND }, // S_SSWV_STND2
    State { sprite: SpriteNum::SPR_SSWV, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN2 }, // S_SSWV_RUN1
    State { sprite: SpriteNum::SPR_SSWV, frame: 0, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN3 }, // S_SSWV_RUN2
    State { sprite: SpriteNum::SPR_SSWV, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN4 }, // S_SSWV_RUN3
    State { sprite: SpriteNum::SPR_SSWV, frame: 1, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN5 }, // S_SSWV_RUN4
    State { sprite: SpriteNum::SPR_SSWV, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN6 }, // S_SSWV_RUN5
    State { sprite: SpriteNum::SPR_SSWV, frame: 2, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN7 }, // S_SSWV_RUN6
    State { sprite: SpriteNum::SPR_SSWV, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN8 }, // S_SSWV_RUN7
    State { sprite: SpriteNum::SPR_SSWV, frame: 3, tics: 3, action: Action::A_Chase, nextstate: StateNum::S_SSWV_RUN1 }, // S_SSWV_RUN8
    State { sprite: SpriteNum::SPR_SSWV, frame: 4, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_SSWV_ATK2 }, // S_SSWV_ATK1
    State { sprite: SpriteNum::SPR_SSWV, frame: 5, tics: 10, action: Action::A_FaceTarget, nextstate: StateNum::S_SSWV_ATK3 }, // S_SSWV_ATK2
    State { sprite: SpriteNum::SPR_SSWV, frame: 32774, tics: 4, action: Action::A_CPosAttack, nextstate: StateNum::S_SSWV_ATK4 }, // S_SSWV_ATK3
    State { sprite: SpriteNum::SPR_SSWV, frame: 5, tics: 6, action: Action::A_FaceTarget, nextstate: StateNum::S_SSWV_ATK5 }, // S_SSWV_ATK4
    State { sprite: SpriteNum::SPR_SSWV, frame: 32774, tics: 4, action: Action::A_CPosAttack, nextstate: StateNum::S_SSWV_ATK6 }, // S_SSWV_ATK5
    State { sprite: SpriteNum::SPR_SSWV, frame: 5, tics: 1, action: Action::A_CPosRefire, nextstate: StateNum::S_SSWV_ATK2 }, // S_SSWV_ATK6
    State { sprite: SpriteNum::SPR_SSWV, frame: 7, tics: 3, action: Action::None, nextstate: StateNum::S_SSWV_PAIN2 }, // S_SSWV_PAIN
    State { sprite: SpriteNum::SPR_SSWV, frame: 7, tics: 3, action: Action::A_Pain, nextstate: StateNum::S_SSWV_RUN1 }, // S_SSWV_PAIN2
    State { sprite: SpriteNum::SPR_SSWV, frame: 8, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_DIE2 }, // S_SSWV_DIE1
    State { sprite: SpriteNum::SPR_SSWV, frame: 9, tics: 5, action: Action::A_Scream, nextstate: StateNum::S_SSWV_DIE3 }, // S_SSWV_DIE2
    State { sprite: SpriteNum::SPR_SSWV, frame: 10, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_SSWV_DIE4 }, // S_SSWV_DIE3
    State { sprite: SpriteNum::SPR_SSWV, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_DIE5 }, // S_SSWV_DIE4
    State { sprite: SpriteNum::SPR_SSWV, frame: 12, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SSWV_DIE5
    State { sprite: SpriteNum::SPR_SSWV, frame: 13, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_XDIE2 }, // S_SSWV_XDIE1
    State { sprite: SpriteNum::SPR_SSWV, frame: 14, tics: 5, action: Action::A_XScream, nextstate: StateNum::S_SSWV_XDIE3 }, // S_SSWV_XDIE2
    State { sprite: SpriteNum::SPR_SSWV, frame: 15, tics: 5, action: Action::A_Fall, nextstate: StateNum::S_SSWV_XDIE4 }, // S_SSWV_XDIE3
    State { sprite: SpriteNum::SPR_SSWV, frame: 16, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_XDIE5 }, // S_SSWV_XDIE4
    State { sprite: SpriteNum::SPR_SSWV, frame: 17, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_XDIE6 }, // S_SSWV_XDIE5
    State { sprite: SpriteNum::SPR_SSWV, frame: 18, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_XDIE7 }, // S_SSWV_XDIE6
    State { sprite: SpriteNum::SPR_SSWV, frame: 19, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_XDIE8 }, // S_SSWV_XDIE7
    State { sprite: SpriteNum::SPR_SSWV, frame: 20, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_XDIE9 }, // S_SSWV_XDIE8
    State { sprite: SpriteNum::SPR_SSWV, frame: 21, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SSWV_XDIE9
    State { sprite: SpriteNum::SPR_SSWV, frame: 12, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_RAISE2 }, // S_SSWV_RAISE1
    State { sprite: SpriteNum::SPR_SSWV, frame: 11, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_RAISE3 }, // S_SSWV_RAISE2
    State { sprite: SpriteNum::SPR_SSWV, frame: 10, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_RAISE4 }, // S_SSWV_RAISE3
    State { sprite: SpriteNum::SPR_SSWV, frame: 9, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_RAISE5 }, // S_SSWV_RAISE4
    State { sprite: SpriteNum::SPR_SSWV, frame: 8, tics: 5, action: Action::None, nextstate: StateNum::S_SSWV_RUN1 }, // S_SSWV_RAISE5
    State { sprite: SpriteNum::SPR_KEEN, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_KEENSTND }, // S_KEENSTND
    State { sprite: SpriteNum::SPR_KEEN, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN2 }, // S_COMMKEEN
    State { sprite: SpriteNum::SPR_KEEN, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN3 }, // S_COMMKEEN2
    State { sprite: SpriteNum::SPR_KEEN, frame: 2, tics: 6, action: Action::A_Scream, nextstate: StateNum::S_COMMKEEN4 }, // S_COMMKEEN3
    State { sprite: SpriteNum::SPR_KEEN, frame: 3, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN5 }, // S_COMMKEEN4
    State { sprite: SpriteNum::SPR_KEEN, frame: 4, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN6 }, // S_COMMKEEN5
    State { sprite: SpriteNum::SPR_KEEN, frame: 5, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN7 }, // S_COMMKEEN6
    State { sprite: SpriteNum::SPR_KEEN, frame: 6, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN8 }, // S_COMMKEEN7
    State { sprite: SpriteNum::SPR_KEEN, frame: 7, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN9 }, // S_COMMKEEN8
    State { sprite: SpriteNum::SPR_KEEN, frame: 8, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN10 }, // S_COMMKEEN9
    State { sprite: SpriteNum::SPR_KEEN, frame: 9, tics: 6, action: Action::None, nextstate: StateNum::S_COMMKEEN11 }, // S_COMMKEEN10
    State { sprite: SpriteNum::SPR_KEEN, frame: 10, tics: 6, action: Action::A_KeenDie, nextstate: StateNum::S_COMMKEEN12 }, // S_COMMKEEN11
    State { sprite: SpriteNum::SPR_KEEN, frame: 11, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_COMMKEEN12
    State { sprite: SpriteNum::SPR_KEEN, frame: 12, tics: 4, action: Action::None, nextstate: StateNum::S_KEENPAIN2 }, // S_KEENPAIN
    State { sprite: SpriteNum::SPR_KEEN, frame: 12, tics: 8, action: Action::A_Pain, nextstate: StateNum::S_KEENSTND }, // S_KEENPAIN2
    State { sprite: SpriteNum::SPR_BBRN, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BRAIN
    State { sprite: SpriteNum::SPR_BBRN, frame: 1, tics: 36, action: Action::A_BrainPain, nextstate: StateNum::S_BRAIN }, // S_BRAIN_PAIN
    State { sprite: SpriteNum::SPR_BBRN, frame: 0, tics: 100, action: Action::A_BrainScream, nextstate: StateNum::S_BRAIN_DIE2 }, // S_BRAIN_DIE1
    State { sprite: SpriteNum::SPR_BBRN, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_BRAIN_DIE3 }, // S_BRAIN_DIE2
    State { sprite: SpriteNum::SPR_BBRN, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_BRAIN_DIE4 }, // S_BRAIN_DIE3
    State { sprite: SpriteNum::SPR_BBRN, frame: 0, tics: -1, action: Action::A_BrainDie, nextstate: StateNum::S_NULL }, // S_BRAIN_DIE4
    State { sprite: SpriteNum::SPR_SSWV, frame: 0, tics: 10, action: Action::A_Look, nextstate: StateNum::S_BRAINEYE }, // S_BRAINEYE
    State { sprite: SpriteNum::SPR_SSWV, frame: 0, tics: 181, action: Action::A_BrainAwake, nextstate: StateNum::S_BRAINEYE1 }, // S_BRAINEYESEE
    State { sprite: SpriteNum::SPR_SSWV, frame: 0, tics: 150, action: Action::A_BrainSpit, nextstate: StateNum::S_BRAINEYE1 }, // S_BRAINEYE1
    State { sprite: SpriteNum::SPR_BOSF, frame: 32768, tics: 3, action: Action::A_SpawnSound, nextstate: StateNum::S_SPAWN2 }, // S_SPAWN1
    State { sprite: SpriteNum::SPR_BOSF, frame: 32769, tics: 3, action: Action::A_SpawnFly, nextstate: StateNum::S_SPAWN3 }, // S_SPAWN2
    State { sprite: SpriteNum::SPR_BOSF, frame: 32770, tics: 3, action: Action::A_SpawnFly, nextstate: StateNum::S_SPAWN4 }, // S_SPAWN3
    State { sprite: SpriteNum::SPR_BOSF, frame: 32771, tics: 3, action: Action::A_SpawnFly, nextstate: StateNum::S_SPAWN1 }, // S_SPAWN4
    State { sprite: SpriteNum::SPR_FIRE, frame: 32768, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE2 }, // S_SPAWNFIRE1
    State { sprite: SpriteNum::SPR_FIRE, frame: 32769, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE3 }, // S_SPAWNFIRE2
    State { sprite: SpriteNum::SPR_FIRE, frame: 32770, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE4 }, // S_SPAWNFIRE3
    State { sprite: SpriteNum::SPR_FIRE, frame: 32771, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE5 }, // S_SPAWNFIRE4
    State { sprite: SpriteNum::SPR_FIRE, frame: 32772, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE6 }, // S_SPAWNFIRE5
    State { sprite: SpriteNum::SPR_FIRE, frame: 32773, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE7 }, // S_SPAWNFIRE6
    State { sprite: SpriteNum::SPR_FIRE, frame: 32774, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_SPAWNFIRE8 }, // S_SPAWNFIRE7
    State { sprite: SpriteNum::SPR_FIRE, frame: 32775, tics: 4, action: Action::A_Fire, nextstate: StateNum::S_NULL }, // S_SPAWNFIRE8
    State { sprite: SpriteNum::SPR_MISL, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_BRAINEXPLODE2 }, // S_BRAINEXPLODE1
    State { sprite: SpriteNum::SPR_MISL, frame: 32770, tics: 10, action: Action::None, nextstate: StateNum::S_BRAINEXPLODE3 }, // S_BRAINEXPLODE2
    State { sprite: SpriteNum::SPR_MISL, frame: 32771, tics: 10, action: Action::A_BrainExplode, nextstate: StateNum::S_NULL }, // S_BRAINEXPLODE3
    State { sprite: SpriteNum::SPR_ARM1, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_ARM1A }, // S_ARM1
    State { sprite: SpriteNum::SPR_ARM1, frame: 32769, tics: 7, action: Action::None, nextstate: StateNum::S_ARM1 }, // S_ARM1A
    State { sprite: SpriteNum::SPR_ARM2, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_ARM2A }, // S_ARM2
    State { sprite: SpriteNum::SPR_ARM2, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_ARM2 }, // S_ARM2A
    State { sprite: SpriteNum::SPR_BAR1, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_BAR2 }, // S_BAR1
    State { sprite: SpriteNum::SPR_BAR1, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_BAR1 }, // S_BAR2
    State { sprite: SpriteNum::SPR_BEXP, frame: 32768, tics: 5, action: Action::None, nextstate: StateNum::S_BEXP2 }, // S_BEXP
    State { sprite: SpriteNum::SPR_BEXP, frame: 32769, tics: 5, action: Action::A_Scream, nextstate: StateNum::S_BEXP3 }, // S_BEXP2
    State { sprite: SpriteNum::SPR_BEXP, frame: 32770, tics: 5, action: Action::None, nextstate: StateNum::S_BEXP4 }, // S_BEXP3
    State { sprite: SpriteNum::SPR_BEXP, frame: 32771, tics: 10, action: Action::A_Explode, nextstate: StateNum::S_BEXP5 }, // S_BEXP4
    State { sprite: SpriteNum::SPR_BEXP, frame: 32772, tics: 10, action: Action::None, nextstate: StateNum::S_NULL }, // S_BEXP5
    State { sprite: SpriteNum::SPR_FCAN, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_BBAR2 }, // S_BBAR1
    State { sprite: SpriteNum::SPR_FCAN, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_BBAR3 }, // S_BBAR2
    State { sprite: SpriteNum::SPR_FCAN, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_BBAR1 }, // S_BBAR3
    State { sprite: SpriteNum::SPR_BON1, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_BON1A }, // S_BON1
    State { sprite: SpriteNum::SPR_BON1, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_BON1B }, // S_BON1A
    State { sprite: SpriteNum::SPR_BON1, frame: 2, tics: 6, action: Action::None, nextstate: StateNum::S_BON1C }, // S_BON1B
    State { sprite: SpriteNum::SPR_BON1, frame: 3, tics: 6, action: Action::None, nextstate: StateNum::S_BON1D }, // S_BON1C
    State { sprite: SpriteNum::SPR_BON1, frame: 2, tics: 6, action: Action::None, nextstate: StateNum::S_BON1E }, // S_BON1D
    State { sprite: SpriteNum::SPR_BON1, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_BON1 }, // S_BON1E
    State { sprite: SpriteNum::SPR_BON2, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_BON2A }, // S_BON2
    State { sprite: SpriteNum::SPR_BON2, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_BON2B }, // S_BON2A
    State { sprite: SpriteNum::SPR_BON2, frame: 2, tics: 6, action: Action::None, nextstate: StateNum::S_BON2C }, // S_BON2B
    State { sprite: SpriteNum::SPR_BON2, frame: 3, tics: 6, action: Action::None, nextstate: StateNum::S_BON2D }, // S_BON2C
    State { sprite: SpriteNum::SPR_BON2, frame: 2, tics: 6, action: Action::None, nextstate: StateNum::S_BON2E }, // S_BON2D
    State { sprite: SpriteNum::SPR_BON2, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_BON2 }, // S_BON2E
    State { sprite: SpriteNum::SPR_BKEY, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_BKEY2 }, // S_BKEY
    State { sprite: SpriteNum::SPR_BKEY, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_BKEY }, // S_BKEY2
    State { sprite: SpriteNum::SPR_RKEY, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_RKEY2 }, // S_RKEY
    State { sprite: SpriteNum::SPR_RKEY, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_RKEY }, // S_RKEY2
    State { sprite: SpriteNum::SPR_YKEY, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_YKEY2 }, // S_YKEY
    State { sprite: SpriteNum::SPR_YKEY, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_YKEY }, // S_YKEY2
    State { sprite: SpriteNum::SPR_BSKU, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_BSKULL2 }, // S_BSKULL
    State { sprite: SpriteNum::SPR_BSKU, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_BSKULL }, // S_BSKULL2
    State { sprite: SpriteNum::SPR_RSKU, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_RSKULL2 }, // S_RSKULL
    State { sprite: SpriteNum::SPR_RSKU, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_RSKULL }, // S_RSKULL2
    State { sprite: SpriteNum::SPR_YSKU, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_YSKULL2 }, // S_YSKULL
    State { sprite: SpriteNum::SPR_YSKU, frame: 32769, tics: 10, action: Action::None, nextstate: StateNum::S_YSKULL }, // S_YSKULL2
    State { sprite: SpriteNum::SPR_STIM, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_STIM
    State { sprite: SpriteNum::SPR_MEDI, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_MEDI
    State { sprite: SpriteNum::SPR_SOUL, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_SOUL2 }, // S_SOUL
    State { sprite: SpriteNum::SPR_SOUL, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_SOUL3 }, // S_SOUL2
    State { sprite: SpriteNum::SPR_SOUL, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_SOUL4 }, // S_SOUL3
    State { sprite: SpriteNum::SPR_SOUL, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_SOUL5 }, // S_SOUL4
    State { sprite: SpriteNum::SPR_SOUL, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_SOUL6 }, // S_SOUL5
    State { sprite: SpriteNum::SPR_SOUL, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_SOUL }, // S_SOUL6
    State { sprite: SpriteNum::SPR_PINV, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_PINV2 }, // S_PINV
    State { sprite: SpriteNum::SPR_PINV, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_PINV3 }, // S_PINV2
    State { sprite: SpriteNum::SPR_PINV, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_PINV4 }, // S_PINV3
    State { sprite: SpriteNum::SPR_PINV, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_PINV }, // S_PINV4
    State { sprite: SpriteNum::SPR_PSTR, frame: 32768, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_PSTR
    State { sprite: SpriteNum::SPR_PINS, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_PINS2 }, // S_PINS
    State { sprite: SpriteNum::SPR_PINS, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_PINS3 }, // S_PINS2
    State { sprite: SpriteNum::SPR_PINS, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_PINS4 }, // S_PINS3
    State { sprite: SpriteNum::SPR_PINS, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_PINS }, // S_PINS4
    State { sprite: SpriteNum::SPR_MEGA, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_MEGA2 }, // S_MEGA
    State { sprite: SpriteNum::SPR_MEGA, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_MEGA3 }, // S_MEGA2
    State { sprite: SpriteNum::SPR_MEGA, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_MEGA4 }, // S_MEGA3
    State { sprite: SpriteNum::SPR_MEGA, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_MEGA }, // S_MEGA4
    State { sprite: SpriteNum::SPR_SUIT, frame: 32768, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SUIT
    State { sprite: SpriteNum::SPR_PMAP, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_PMAP2 }, // S_PMAP
    State { sprite: SpriteNum::SPR_PMAP, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_PMAP3 }, // S_PMAP2
    State { sprite: SpriteNum::SPR_PMAP, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_PMAP4 }, // S_PMAP3
    State { sprite: SpriteNum::SPR_PMAP, frame: 32771, tics: 6, action: Action::None, nextstate: StateNum::S_PMAP5 }, // S_PMAP4
    State { sprite: SpriteNum::SPR_PMAP, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_PMAP6 }, // S_PMAP5
    State { sprite: SpriteNum::SPR_PMAP, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_PMAP }, // S_PMAP6
    State { sprite: SpriteNum::SPR_PVIS, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_PVIS2 }, // S_PVIS
    State { sprite: SpriteNum::SPR_PVIS, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_PVIS }, // S_PVIS2
    State { sprite: SpriteNum::SPR_CLIP, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CLIP
    State { sprite: SpriteNum::SPR_AMMO, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_AMMO
    State { sprite: SpriteNum::SPR_ROCK, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_ROCK
    State { sprite: SpriteNum::SPR_BROK, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BROK
    State { sprite: SpriteNum::SPR_CELL, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CELL
    State { sprite: SpriteNum::SPR_CELP, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CELP
    State { sprite: SpriteNum::SPR_SHEL, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SHEL
    State { sprite: SpriteNum::SPR_SBOX, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SBOX
    State { sprite: SpriteNum::SPR_BPAK, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BPAK
    State { sprite: SpriteNum::SPR_BFUG, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BFUG
    State { sprite: SpriteNum::SPR_MGUN, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_MGUN
    State { sprite: SpriteNum::SPR_CSAW, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CSAW
    State { sprite: SpriteNum::SPR_LAUN, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_LAUN
    State { sprite: SpriteNum::SPR_PLAS, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_PLAS
    State { sprite: SpriteNum::SPR_SHOT, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SHOT
    State { sprite: SpriteNum::SPR_SGN2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SHOT2
    State { sprite: SpriteNum::SPR_COLU, frame: 32768, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_COLU
    State { sprite: SpriteNum::SPR_SMT2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_STALAG
    State { sprite: SpriteNum::SPR_GOR1, frame: 0, tics: 10, action: Action::None, nextstate: StateNum::S_BLOODYTWITCH2 }, // S_BLOODYTWITCH
    State { sprite: SpriteNum::SPR_GOR1, frame: 1, tics: 15, action: Action::None, nextstate: StateNum::S_BLOODYTWITCH3 }, // S_BLOODYTWITCH2
    State { sprite: SpriteNum::SPR_GOR1, frame: 2, tics: 8, action: Action::None, nextstate: StateNum::S_BLOODYTWITCH4 }, // S_BLOODYTWITCH3
    State { sprite: SpriteNum::SPR_GOR1, frame: 1, tics: 6, action: Action::None, nextstate: StateNum::S_BLOODYTWITCH }, // S_BLOODYTWITCH4
    State { sprite: SpriteNum::SPR_PLAY, frame: 13, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_DEADTORSO
    State { sprite: SpriteNum::SPR_PLAY, frame: 18, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_DEADBOTTOM
    State { sprite: SpriteNum::SPR_POL2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HEADSONSTICK
    State { sprite: SpriteNum::SPR_POL5, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_GIBS
    State { sprite: SpriteNum::SPR_POL4, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HEADONASTICK
    State { sprite: SpriteNum::SPR_POL3, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_HEADCANDLES2 }, // S_HEADCANDLES
    State { sprite: SpriteNum::SPR_POL3, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_HEADCANDLES }, // S_HEADCANDLES2
    State { sprite: SpriteNum::SPR_POL1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_DEADSTICK
    State { sprite: SpriteNum::SPR_POL6, frame: 0, tics: 6, action: Action::None, nextstate: StateNum::S_LIVESTICK2 }, // S_LIVESTICK
    State { sprite: SpriteNum::SPR_POL6, frame: 1, tics: 8, action: Action::None, nextstate: StateNum::S_LIVESTICK }, // S_LIVESTICK2
    State { sprite: SpriteNum::SPR_GOR2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_MEAT2
    State { sprite: SpriteNum::SPR_GOR3, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_MEAT3
    State { sprite: SpriteNum::SPR_GOR4, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_MEAT4
    State { sprite: SpriteNum::SPR_GOR5, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_MEAT5
    State { sprite: SpriteNum::SPR_SMIT, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_STALAGTITE
    State { sprite: SpriteNum::SPR_COL1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_TALLGRNCOL
    State { sprite: SpriteNum::SPR_COL2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SHRTGRNCOL
    State { sprite: SpriteNum::SPR_COL3, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_TALLREDCOL
    State { sprite: SpriteNum::SPR_COL4, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SHRTREDCOL
    State { sprite: SpriteNum::SPR_CAND, frame: 32768, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CANDLESTIK
    State { sprite: SpriteNum::SPR_CBRA, frame: 32768, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_CANDELABRA
    State { sprite: SpriteNum::SPR_COL6, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SKULLCOL
    State { sprite: SpriteNum::SPR_TRE1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_TORCHTREE
    State { sprite: SpriteNum::SPR_TRE2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BIGTREE
    State { sprite: SpriteNum::SPR_ELEC, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_TECHPILLAR
    State { sprite: SpriteNum::SPR_CEYE, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_EVILEYE2 }, // S_EVILEYE
    State { sprite: SpriteNum::SPR_CEYE, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_EVILEYE3 }, // S_EVILEYE2
    State { sprite: SpriteNum::SPR_CEYE, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_EVILEYE4 }, // S_EVILEYE3
    State { sprite: SpriteNum::SPR_CEYE, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_EVILEYE }, // S_EVILEYE4
    State { sprite: SpriteNum::SPR_FSKU, frame: 32768, tics: 6, action: Action::None, nextstate: StateNum::S_FLOATSKULL2 }, // S_FLOATSKULL
    State { sprite: SpriteNum::SPR_FSKU, frame: 32769, tics: 6, action: Action::None, nextstate: StateNum::S_FLOATSKULL3 }, // S_FLOATSKULL2
    State { sprite: SpriteNum::SPR_FSKU, frame: 32770, tics: 6, action: Action::None, nextstate: StateNum::S_FLOATSKULL }, // S_FLOATSKULL3
    State { sprite: SpriteNum::SPR_COL5, frame: 0, tics: 14, action: Action::None, nextstate: StateNum::S_HEARTCOL2 }, // S_HEARTCOL
    State { sprite: SpriteNum::SPR_COL5, frame: 1, tics: 14, action: Action::None, nextstate: StateNum::S_HEARTCOL }, // S_HEARTCOL2
    State { sprite: SpriteNum::SPR_TBLU, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_BLUETORCH2 }, // S_BLUETORCH
    State { sprite: SpriteNum::SPR_TBLU, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_BLUETORCH3 }, // S_BLUETORCH2
    State { sprite: SpriteNum::SPR_TBLU, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_BLUETORCH4 }, // S_BLUETORCH3
    State { sprite: SpriteNum::SPR_TBLU, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_BLUETORCH }, // S_BLUETORCH4
    State { sprite: SpriteNum::SPR_TGRN, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_GREENTORCH2 }, // S_GREENTORCH
    State { sprite: SpriteNum::SPR_TGRN, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_GREENTORCH3 }, // S_GREENTORCH2
    State { sprite: SpriteNum::SPR_TGRN, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_GREENTORCH4 }, // S_GREENTORCH3
    State { sprite: SpriteNum::SPR_TGRN, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_GREENTORCH }, // S_GREENTORCH4
    State { sprite: SpriteNum::SPR_TRED, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_REDTORCH2 }, // S_REDTORCH
    State { sprite: SpriteNum::SPR_TRED, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_REDTORCH3 }, // S_REDTORCH2
    State { sprite: SpriteNum::SPR_TRED, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_REDTORCH4 }, // S_REDTORCH3
    State { sprite: SpriteNum::SPR_TRED, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_REDTORCH }, // S_REDTORCH4
    State { sprite: SpriteNum::SPR_SMBT, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_BTORCHSHRT2 }, // S_BTORCHSHRT
    State { sprite: SpriteNum::SPR_SMBT, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_BTORCHSHRT3 }, // S_BTORCHSHRT2
    State { sprite: SpriteNum::SPR_SMBT, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_BTORCHSHRT4 }, // S_BTORCHSHRT3
    State { sprite: SpriteNum::SPR_SMBT, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_BTORCHSHRT }, // S_BTORCHSHRT4
    State { sprite: SpriteNum::SPR_SMGT, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_GTORCHSHRT2 }, // S_GTORCHSHRT
    State { sprite: SpriteNum::SPR_SMGT, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_GTORCHSHRT3 }, // S_GTORCHSHRT2
    State { sprite: SpriteNum::SPR_SMGT, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_GTORCHSHRT4 }, // S_GTORCHSHRT3
    State { sprite: SpriteNum::SPR_SMGT, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_GTORCHSHRT }, // S_GTORCHSHRT4
    State { sprite: SpriteNum::SPR_SMRT, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_RTORCHSHRT2 }, // S_RTORCHSHRT
    State { sprite: SpriteNum::SPR_SMRT, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_RTORCHSHRT3 }, // S_RTORCHSHRT2
    State { sprite: SpriteNum::SPR_SMRT, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_RTORCHSHRT4 }, // S_RTORCHSHRT3
    State { sprite: SpriteNum::SPR_SMRT, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_RTORCHSHRT }, // S_RTORCHSHRT4
    State { sprite: SpriteNum::SPR_HDB1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HANGNOGUTS
    State { sprite: SpriteNum::SPR_HDB2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HANGBNOBRAIN
    State { sprite: SpriteNum::SPR_HDB3, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HANGTLOOKDN
    State { sprite: SpriteNum::SPR_HDB4, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HANGTSKULL
    State { sprite: SpriteNum::SPR_HDB5, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HANGTLOOKUP
    State { sprite: SpriteNum::SPR_HDB6, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_HANGTNOBRAIN
    State { sprite: SpriteNum::SPR_POB1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_COLONGIBS
    State { sprite: SpriteNum::SPR_POB2, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_SMALLPOOL
    State { sprite: SpriteNum::SPR_BRS1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_NULL }, // S_BRAINSTEM
    State { sprite: SpriteNum::SPR_TLMP, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_TECHLAMP2 }, // S_TECHLAMP
    State { sprite: SpriteNum::SPR_TLMP, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_TECHLAMP3 }, // S_TECHLAMP2
    State { sprite: SpriteNum::SPR_TLMP, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_TECHLAMP4 }, // S_TECHLAMP3
    State { sprite: SpriteNum::SPR_TLMP, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_TECHLAMP }, // S_TECHLAMP4
    State { sprite: SpriteNum::SPR_TLP2, frame: 32768, tics: 4, action: Action::None, nextstate: StateNum::S_TECH2LAMP2 }, // S_TECH2LAMP
    State { sprite: SpriteNum::SPR_TLP2, frame: 32769, tics: 4, action: Action::None, nextstate: StateNum::S_TECH2LAMP3 }, // S_TECH2LAMP2
    State { sprite: SpriteNum::SPR_TLP2, frame: 32770, tics: 4, action: Action::None, nextstate: StateNum::S_TECH2LAMP4 }, // S_TECH2LAMP3
    State { sprite: SpriteNum::SPR_TLP2, frame: 32771, tics: 4, action: Action::None, nextstate: StateNum::S_TECH2LAMP }, // S_TECH2LAMP4
    State { sprite: SpriteNum::SPR_TNT1, frame: 0, tics: -1, action: Action::None, nextstate: StateNum::S_TNT1 }, // S_TNT1
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobjInfo {
    pub doomednum: i32,
    pub spawnstate: StateNum,
    pub spawnhealth: i32,
    pub seestate: StateNum,
    pub seesound: SfxId,
    pub reactiontime: i32,
    pub attacksound: SfxId,
    pub painstate: StateNum,
    pub painchance: i32,
    pub painsound: SfxId,
    pub meleestate: StateNum,
    pub missilestate: StateNum,
    pub deathstate: StateNum,
    pub xdeathstate: StateNum,
    pub deathsound: SfxId,
    pub speed: i32,
    pub radius: i32,
    pub height: i32,
    pub mass: i32,
    pub damage: i32,
    pub activesound: SfxId,
    pub flags: u32,
    pub raisestate: StateNum,
}

pub const MOBJINFO: [MobjInfo; NUMMOBJTYPES] = [
    // MT_PLAYER
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_PLAY, spawnhealth: 100, seestate: StateNum::S_PLAY_RUN1, seesound: SfxId::None, reactiontime: 0, attacksound: SfxId::None, painstate: StateNum::S_PLAY_PAIN, painchance: 255, painsound: SfxId::Plpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_PLAY_ATK1, deathstate: StateNum::S_PLAY_DIE1, xdeathstate: StateNum::S_PLAY_XDIE1, deathsound: SfxId::Pldeth, speed: 0, radius: 16*FRACUNIT, height: 56*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SHOOTABLE|MF_DROPOFF|MF_PICKUP|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_POSSESSED
    MobjInfo { doomednum: 3004, spawnstate: StateNum::S_POSS_STND, spawnhealth: 20, seestate: StateNum::S_POSS_RUN1, seesound: SfxId::Posit1, reactiontime: 8, attacksound: SfxId::Pistol, painstate: StateNum::S_POSS_PAIN, painchance: 200, painsound: SfxId::Popain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_POSS_ATK1, deathstate: StateNum::S_POSS_DIE1, xdeathstate: StateNum::S_POSS_XDIE1, deathsound: SfxId::Podth1, speed: 8, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::Posact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_POSS_RAISE1 },
    // MT_SHOTGUY
    MobjInfo { doomednum: 9, spawnstate: StateNum::S_SPOS_STND, spawnhealth: 30, seestate: StateNum::S_SPOS_RUN1, seesound: SfxId::Posit2, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_SPOS_PAIN, painchance: 170, painsound: SfxId::Popain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_SPOS_ATK1, deathstate: StateNum::S_SPOS_DIE1, xdeathstate: StateNum::S_SPOS_XDIE1, deathsound: SfxId::Podth2, speed: 8, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::Posact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_SPOS_RAISE1 },
    // MT_VILE
    MobjInfo { doomednum: 64, spawnstate: StateNum::S_VILE_STND, spawnhealth: 700, seestate: StateNum::S_VILE_RUN1, seesound: SfxId::Vilsit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_VILE_PAIN, painchance: 10, painsound: SfxId::Vipain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_VILE_ATK1, deathstate: StateNum::S_VILE_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Vildth, speed: 15, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 500, damage: 0, activesound: SfxId::Vilact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_NULL },
    // MT_FIRE
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_FIRE1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_UNDEAD
    MobjInfo { doomednum: 66, spawnstate: StateNum::S_SKEL_STND, spawnhealth: 300, seestate: StateNum::S_SKEL_RUN1, seesound: SfxId::Skesit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_SKEL_PAIN, painchance: 100, painsound: SfxId::Popain, meleestate: StateNum::S_SKEL_FIST1, missilestate: StateNum::S_SKEL_MISS1, deathstate: StateNum::S_SKEL_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Skedth, speed: 10, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 500, damage: 0, activesound: SfxId::Skeact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_SKEL_RAISE1 },
    // MT_TRACER
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_TRACER, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Skeatk, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_TRACEEXP1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Barexp, speed: 10*FRACUNIT, radius: 11*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 10, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_SMOKE
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_SMOKE1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_FATSO
    MobjInfo { doomednum: 67, spawnstate: StateNum::S_FATT_STND, spawnhealth: 600, seestate: StateNum::S_FATT_RUN1, seesound: SfxId::Mansit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_FATT_PAIN, painchance: 80, painsound: SfxId::Mnpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_FATT_ATK1, deathstate: StateNum::S_FATT_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Mandth, speed: 8, radius: 48*FRACUNIT, height: 64*FRACUNIT, mass: 1000, damage: 0, activesound: SfxId::Posact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_FATT_RAISE1 },
    // MT_FATSHOT
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_FATSHOT1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Firsht, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_FATSHOTX1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 20*FRACUNIT, radius: 6*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 8, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_CHAINGUY
    MobjInfo { doomednum: 65, spawnstate: StateNum::S_CPOS_STND, spawnhealth: 70, seestate: StateNum::S_CPOS_RUN1, seesound: SfxId::Posit2, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_CPOS_PAIN, painchance: 170, painsound: SfxId::Popain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_CPOS_ATK1, deathstate: StateNum::S_CPOS_DIE1, xdeathstate: StateNum::S_CPOS_XDIE1, deathsound: SfxId::Podth2, speed: 8, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::Posact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_CPOS_RAISE1 },
    // MT_TROOP
    MobjInfo { doomednum: 3001, spawnstate: StateNum::S_TROO_STND, spawnhealth: 60, seestate: StateNum::S_TROO_RUN1, seesound: SfxId::Bgsit1, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_TROO_PAIN, painchance: 200, painsound: SfxId::Popain, meleestate: StateNum::S_TROO_ATK1, missilestate: StateNum::S_TROO_ATK1, deathstate: StateNum::S_TROO_DIE1, xdeathstate: StateNum::S_TROO_XDIE1, deathsound: SfxId::Bgdth1, speed: 8, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::Bgact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_TROO_RAISE1 },
    // MT_SERGEANT
    MobjInfo { doomednum: 3002, spawnstate: StateNum::S_SARG_STND, spawnhealth: 150, seestate: StateNum::S_SARG_RUN1, seesound: SfxId::Sgtsit, reactiontime: 8, attacksound: SfxId::Sgtatk, painstate: StateNum::S_SARG_PAIN, painchance: 180, painsound: SfxId::Dmpain, meleestate: StateNum::S_SARG_ATK1, missilestate: StateNum::S_NULL, deathstate: StateNum::S_SARG_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Sgtdth, speed: 10, radius: 30*FRACUNIT, height: 56*FRACUNIT, mass: 400, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_SARG_RAISE1 },
    // MT_SHADOWS
    MobjInfo { doomednum: 58, spawnstate: StateNum::S_SARG_STND, spawnhealth: 150, seestate: StateNum::S_SARG_RUN1, seesound: SfxId::Sgtsit, reactiontime: 8, attacksound: SfxId::Sgtatk, painstate: StateNum::S_SARG_PAIN, painchance: 180, painsound: SfxId::Dmpain, meleestate: StateNum::S_SARG_ATK1, missilestate: StateNum::S_NULL, deathstate: StateNum::S_SARG_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Sgtdth, speed: 10, radius: 30*FRACUNIT, height: 56*FRACUNIT, mass: 400, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_SHADOW|MF_COUNTKILL, raisestate: StateNum::S_SARG_RAISE1 },
    // MT_HEAD
    MobjInfo { doomednum: 3005, spawnstate: StateNum::S_HEAD_STND, spawnhealth: 400, seestate: StateNum::S_HEAD_RUN1, seesound: SfxId::Cacsit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_HEAD_PAIN, painchance: 128, painsound: SfxId::Dmpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_HEAD_ATK1, deathstate: StateNum::S_HEAD_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Cacdth, speed: 8, radius: 31*FRACUNIT, height: 56*FRACUNIT, mass: 400, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_FLOAT|MF_NOGRAVITY|MF_COUNTKILL, raisestate: StateNum::S_HEAD_RAISE1 },
    // MT_BRUISER
    MobjInfo { doomednum: 3003, spawnstate: StateNum::S_BOSS_STND, spawnhealth: 1000, seestate: StateNum::S_BOSS_RUN1, seesound: SfxId::Brssit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_BOSS_PAIN, painchance: 50, painsound: SfxId::Dmpain, meleestate: StateNum::S_BOSS_ATK1, missilestate: StateNum::S_BOSS_ATK1, deathstate: StateNum::S_BOSS_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Brsdth, speed: 8, radius: 24*FRACUNIT, height: 64*FRACUNIT, mass: 1000, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_BOSS_RAISE1 },
    // MT_BRUISERSHOT
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_BRBALL1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Firsht, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_BRBALLX1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 15*FRACUNIT, radius: 6*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 8, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_KNIGHT
    MobjInfo { doomednum: 69, spawnstate: StateNum::S_BOS2_STND, spawnhealth: 500, seestate: StateNum::S_BOS2_RUN1, seesound: SfxId::Kntsit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_BOS2_PAIN, painchance: 50, painsound: SfxId::Dmpain, meleestate: StateNum::S_BOS2_ATK1, missilestate: StateNum::S_BOS2_ATK1, deathstate: StateNum::S_BOS2_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Kntdth, speed: 8, radius: 24*FRACUNIT, height: 64*FRACUNIT, mass: 1000, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_BOS2_RAISE1 },
    // MT_SKULL
    MobjInfo { doomednum: 3006, spawnstate: StateNum::S_SKULL_STND, spawnhealth: 100, seestate: StateNum::S_SKULL_RUN1, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::Sklatk, painstate: StateNum::S_SKULL_PAIN, painchance: 256, painsound: SfxId::Dmpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_SKULL_ATK1, deathstate: StateNum::S_SKULL_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 8, radius: 16*FRACUNIT, height: 56*FRACUNIT, mass: 50, damage: 3, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_FLOAT|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_SPIDER
    MobjInfo { doomednum: 7, spawnstate: StateNum::S_SPID_STND, spawnhealth: 3000, seestate: StateNum::S_SPID_RUN1, seesound: SfxId::Spisit, reactiontime: 8, attacksound: SfxId::Shotgn, painstate: StateNum::S_SPID_PAIN, painchance: 40, painsound: SfxId::Dmpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_SPID_ATK1, deathstate: StateNum::S_SPID_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Spidth, speed: 12, radius: 128*FRACUNIT, height: 100*FRACUNIT, mass: 1000, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_NULL },
    // MT_BABY
    MobjInfo { doomednum: 68, spawnstate: StateNum::S_BSPI_STND, spawnhealth: 500, seestate: StateNum::S_BSPI_SIGHT, seesound: SfxId::Bspsit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_BSPI_PAIN, painchance: 128, painsound: SfxId::Dmpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_BSPI_ATK1, deathstate: StateNum::S_BSPI_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Bspdth, speed: 12, radius: 64*FRACUNIT, height: 64*FRACUNIT, mass: 600, damage: 0, activesound: SfxId::Bspact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_BSPI_RAISE1 },
    // MT_CYBORG
    MobjInfo { doomednum: 16, spawnstate: StateNum::S_CYBER_STND, spawnhealth: 4000, seestate: StateNum::S_CYBER_RUN1, seesound: SfxId::Cybsit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_CYBER_PAIN, painchance: 20, painsound: SfxId::Dmpain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_CYBER_ATK1, deathstate: StateNum::S_CYBER_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Cybdth, speed: 16, radius: 40*FRACUNIT, height: 110*FRACUNIT, mass: 1000, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_NULL },
    // MT_PAIN
    MobjInfo { doomednum: 71, spawnstate: StateNum::S_PAIN_STND, spawnhealth: 400, seestate: StateNum::S_PAIN_RUN1, seesound: SfxId::Pesit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_PAIN_PAIN, painchance: 128, painsound: SfxId::Pepain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_PAIN_ATK1, deathstate: StateNum::S_PAIN_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Pedth, speed: 8, radius: 31*FRACUNIT, height: 56*FRACUNIT, mass: 400, damage: 0, activesound: SfxId::Dmact, flags: MF_SOLID|MF_SHOOTABLE|MF_FLOAT|MF_NOGRAVITY|MF_COUNTKILL, raisestate: StateNum::S_PAIN_RAISE1 },
    // MT_WOLFSS
    MobjInfo { doomednum: 84, spawnstate: StateNum::S_SSWV_STND, spawnhealth: 50, seestate: StateNum::S_SSWV_RUN1, seesound: SfxId::Sssit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_SSWV_PAIN, painchance: 170, painsound: SfxId::Popain, meleestate: StateNum::S_NULL, missilestate: StateNum::S_SSWV_ATK1, deathstate: StateNum::S_SSWV_DIE1, xdeathstate: StateNum::S_SSWV_XDIE1, deathsound: SfxId::Ssdth, speed: 8, radius: 20*FRACUNIT, height: 56*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::Posact, flags: MF_SOLID|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_SSWV_RAISE1 },
    // MT_KEEN
    MobjInfo { doomednum: 72, spawnstate: StateNum::S_KEENSTND, spawnhealth: 100, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_KEENPAIN, painchance: 256, painsound: SfxId::Keenpn, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_COMMKEEN, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Keendt, speed: 0, radius: 16*FRACUNIT, height: 72*FRACUNIT, mass: 10000000, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY|MF_SHOOTABLE|MF_COUNTKILL, raisestate: StateNum::S_NULL },
    // MT_BOSSBRAIN
    MobjInfo { doomednum: 88, spawnstate: StateNum::S_BRAIN, spawnhealth: 250, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_BRAIN_PAIN, painchance: 255, painsound: SfxId::Bospn, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_BRAIN_DIE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Bosdth, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 10000000, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SHOOTABLE, raisestate: StateNum::S_NULL },
    // MT_BOSSSPIT
    MobjInfo { doomednum: 89, spawnstate: StateNum::S_BRAINEYE, spawnhealth: 1000, seestate: StateNum::S_BRAINEYESEE, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 32*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOSECTOR, raisestate: StateNum::S_NULL },
    // MT_BOSSTARGET
    MobjInfo { doomednum: 87, spawnstate: StateNum::S_NULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 32*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOSECTOR, raisestate: StateNum::S_NULL },
    // MT_SPAWNSHOT
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_SPAWN1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Bospit, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 10*FRACUNIT, radius: 6*FRACUNIT, height: 32*FRACUNIT, mass: 100, damage: 3, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY|MF_NOCLIP, raisestate: StateNum::S_NULL },
    // MT_SPAWNFIRE
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_SPAWNFIRE1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_BARREL
    MobjInfo { doomednum: 2035, spawnstate: StateNum::S_BAR1, spawnhealth: 20, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_BEXP, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Barexp, speed: 0, radius: 10*FRACUNIT, height: 42*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SHOOTABLE|MF_NOBLOOD, raisestate: StateNum::S_NULL },
    // MT_TROOPSHOT
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_TBALL1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Firsht, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_TBALLX1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 10*FRACUNIT, radius: 6*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 3, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_HEADSHOT
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_RBALL1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Firsht, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_RBALLX1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 10*FRACUNIT, radius: 6*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 5, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_ROCKET
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_ROCKET, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Rlaunc, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_EXPLODE1, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Barexp, speed: 20*FRACUNIT, radius: 11*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 20, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_PLASMA
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_PLASBALL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Plasma, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_PLASEXP, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 25*FRACUNIT, radius: 13*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 5, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_BFG
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_BFGSHOT, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_BFGLAND, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Rxplod, speed: 25*FRACUNIT, radius: 13*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 100, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_ARACHPLAZ
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_ARACH_PLAZ, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::Plasma, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_ARACH_PLEX, xdeathstate: StateNum::S_NULL, deathsound: SfxId::Firxpl, speed: 25*FRACUNIT, radius: 13*FRACUNIT, height: 8*FRACUNIT, mass: 100, damage: 5, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_MISSILE|MF_DROPOFF|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_PUFF
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_PUFF1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_BLOOD
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_BLOOD1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP, raisestate: StateNum::S_NULL },
    // MT_TFOG
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_TFOG, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_IFOG
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_IFOG, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_TELEPORTMAN
    MobjInfo { doomednum: 14, spawnstate: StateNum::S_NULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOSECTOR, raisestate: StateNum::S_NULL },
    // MT_EXTRABFG
    MobjInfo { doomednum: -1, spawnstate: StateNum::S_BFGEXP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC0
    MobjInfo { doomednum: 2018, spawnstate: StateNum::S_ARM1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC1
    MobjInfo { doomednum: 2019, spawnstate: StateNum::S_ARM2, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC2
    MobjInfo { doomednum: 2014, spawnstate: StateNum::S_BON1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_MISC3
    MobjInfo { doomednum: 2015, spawnstate: StateNum::S_BON2, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_MISC4
    MobjInfo { doomednum: 5, spawnstate: StateNum::S_BKEY, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_MISC5
    MobjInfo { doomednum: 13, spawnstate: StateNum::S_RKEY, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_MISC6
    MobjInfo { doomednum: 6, spawnstate: StateNum::S_YKEY, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_MISC7
    MobjInfo { doomednum: 39, spawnstate: StateNum::S_YSKULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_MISC8
    MobjInfo { doomednum: 38, spawnstate: StateNum::S_RSKULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_MISC9
    MobjInfo { doomednum: 40, spawnstate: StateNum::S_BSKULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_NOTDMATCH, raisestate: StateNum::S_NULL },
    // MT_MISC10
    MobjInfo { doomednum: 2011, spawnstate: StateNum::S_STIM, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC11
    MobjInfo { doomednum: 2012, spawnstate: StateNum::S_MEDI, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC12
    MobjInfo { doomednum: 2013, spawnstate: StateNum::S_SOUL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_INV
    MobjInfo { doomednum: 2022, spawnstate: StateNum::S_PINV, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_MISC13
    MobjInfo { doomednum: 2023, spawnstate: StateNum::S_PSTR, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_INS
    MobjInfo { doomednum: 2024, spawnstate: StateNum::S_PINS, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_MISC14
    MobjInfo { doomednum: 2025, spawnstate: StateNum::S_SUIT, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC15
    MobjInfo { doomednum: 2026, spawnstate: StateNum::S_PMAP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_MISC16
    MobjInfo { doomednum: 2045, spawnstate: StateNum::S_PVIS, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_MEGA
    MobjInfo { doomednum: 83, spawnstate: StateNum::S_MEGA, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL|MF_COUNTITEM, raisestate: StateNum::S_NULL },
    // MT_CLIP
    MobjInfo { doomednum: 2007, spawnstate: StateNum::S_CLIP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC17
    MobjInfo { doomednum: 2048, spawnstate: StateNum::S_AMMO, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC18
    MobjInfo { doomednum: 2010, spawnstate: StateNum::S_ROCK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC19
    MobjInfo { doomednum: 2046, spawnstate: StateNum::S_BROK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC20
    MobjInfo { doomednum: 2047, spawnstate: StateNum::S_CELL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC21
    MobjInfo { doomednum: 17, spawnstate: StateNum::S_CELP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC22
    MobjInfo { doomednum: 2008, spawnstate: StateNum::S_SHEL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC23
    MobjInfo { doomednum: 2049, spawnstate: StateNum::S_SBOX, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC24
    MobjInfo { doomednum: 8, spawnstate: StateNum::S_BPAK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC25
    MobjInfo { doomednum: 2006, spawnstate: StateNum::S_BFUG, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_CHAINGUN
    MobjInfo { doomednum: 2002, spawnstate: StateNum::S_MGUN, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC26
    MobjInfo { doomednum: 2005, spawnstate: StateNum::S_CSAW, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC27
    MobjInfo { doomednum: 2003, spawnstate: StateNum::S_LAUN, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC28
    MobjInfo { doomednum: 2004, spawnstate: StateNum::S_PLAS, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_SHOTGUN
    MobjInfo { doomednum: 2001, spawnstate: StateNum::S_SHOT, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_SUPERSHOTGUN
    MobjInfo { doomednum: 82, spawnstate: StateNum::S_SHOT2, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPECIAL, raisestate: StateNum::S_NULL },
    // MT_MISC29
    MobjInfo { doomednum: 85, spawnstate: StateNum::S_TECHLAMP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC30
    MobjInfo { doomednum: 86, spawnstate: StateNum::S_TECH2LAMP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC31
    MobjInfo { doomednum: 2028, spawnstate: StateNum::S_COLU, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC32
    MobjInfo { doomednum: 30, spawnstate: StateNum::S_TALLGRNCOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC33
    MobjInfo { doomednum: 31, spawnstate: StateNum::S_SHRTGRNCOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC34
    MobjInfo { doomednum: 32, spawnstate: StateNum::S_TALLREDCOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC35
    MobjInfo { doomednum: 33, spawnstate: StateNum::S_SHRTREDCOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC36
    MobjInfo { doomednum: 37, spawnstate: StateNum::S_SKULLCOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC37
    MobjInfo { doomednum: 36, spawnstate: StateNum::S_HEARTCOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC38
    MobjInfo { doomednum: 41, spawnstate: StateNum::S_EVILEYE, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC39
    MobjInfo { doomednum: 42, spawnstate: StateNum::S_FLOATSKULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC40
    MobjInfo { doomednum: 43, spawnstate: StateNum::S_TORCHTREE, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC41
    MobjInfo { doomednum: 44, spawnstate: StateNum::S_BLUETORCH, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC42
    MobjInfo { doomednum: 45, spawnstate: StateNum::S_GREENTORCH, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC43
    MobjInfo { doomednum: 46, spawnstate: StateNum::S_REDTORCH, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC44
    MobjInfo { doomednum: 55, spawnstate: StateNum::S_BTORCHSHRT, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC45
    MobjInfo { doomednum: 56, spawnstate: StateNum::S_GTORCHSHRT, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC46
    MobjInfo { doomednum: 57, spawnstate: StateNum::S_RTORCHSHRT, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC47
    MobjInfo { doomednum: 47, spawnstate: StateNum::S_STALAGTITE, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC48
    MobjInfo { doomednum: 48, spawnstate: StateNum::S_TECHPILLAR, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC49
    MobjInfo { doomednum: 34, spawnstate: StateNum::S_CANDLESTIK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC50
    MobjInfo { doomednum: 35, spawnstate: StateNum::S_CANDELABRA, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC51
    MobjInfo { doomednum: 49, spawnstate: StateNum::S_BLOODYTWITCH, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 68*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC52
    MobjInfo { doomednum: 50, spawnstate: StateNum::S_MEAT2, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 84*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC53
    MobjInfo { doomednum: 51, spawnstate: StateNum::S_MEAT3, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 84*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC54
    MobjInfo { doomednum: 52, spawnstate: StateNum::S_MEAT4, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 68*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC55
    MobjInfo { doomednum: 53, spawnstate: StateNum::S_MEAT5, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 52*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC56
    MobjInfo { doomednum: 59, spawnstate: StateNum::S_MEAT2, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 84*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC57
    MobjInfo { doomednum: 60, spawnstate: StateNum::S_MEAT4, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 68*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC58
    MobjInfo { doomednum: 61, spawnstate: StateNum::S_MEAT3, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 52*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC59
    MobjInfo { doomednum: 62, spawnstate: StateNum::S_MEAT5, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 52*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC60
    MobjInfo { doomednum: 63, spawnstate: StateNum::S_BLOODYTWITCH, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 68*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC61
    MobjInfo { doomednum: 22, spawnstate: StateNum::S_HEAD_DIE6, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC62
    MobjInfo { doomednum: 15, spawnstate: StateNum::S_PLAY_DIE7, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC63
    MobjInfo { doomednum: 18, spawnstate: StateNum::S_POSS_DIE5, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC64
    MobjInfo { doomednum: 21, spawnstate: StateNum::S_SARG_DIE6, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC65
    MobjInfo { doomednum: 23, spawnstate: StateNum::S_SKULL_DIE6, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC66
    MobjInfo { doomednum: 20, spawnstate: StateNum::S_TROO_DIE5, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC67
    MobjInfo { doomednum: 19, spawnstate: StateNum::S_SPOS_DIE5, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC68
    MobjInfo { doomednum: 10, spawnstate: StateNum::S_PLAY_XDIE9, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC69
    MobjInfo { doomednum: 12, spawnstate: StateNum::S_PLAY_XDIE9, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC70
    MobjInfo { doomednum: 28, spawnstate: StateNum::S_HEADSONSTICK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC71
    MobjInfo { doomednum: 24, spawnstate: StateNum::S_GIBS, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: 0, raisestate: StateNum::S_NULL },
    // MT_MISC72
    MobjInfo { doomednum: 27, spawnstate: StateNum::S_HEADONASTICK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC73
    MobjInfo { doomednum: 29, spawnstate: StateNum::S_HEADCANDLES, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC74
    MobjInfo { doomednum: 25, spawnstate: StateNum::S_DEADSTICK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC75
    MobjInfo { doomednum: 26, spawnstate: StateNum::S_LIVESTICK, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC76
    MobjInfo { doomednum: 54, spawnstate: StateNum::S_BIGTREE, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 32*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC77
    MobjInfo { doomednum: 70, spawnstate: StateNum::S_BBAR1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID, raisestate: StateNum::S_NULL },
    // MT_MISC78
    MobjInfo { doomednum: 73, spawnstate: StateNum::S_HANGNOGUTS, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 88*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC79
    MobjInfo { doomednum: 74, spawnstate: StateNum::S_HANGBNOBRAIN, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 88*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC80
    MobjInfo { doomednum: 75, spawnstate: StateNum::S_HANGTLOOKDN, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 64*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC81
    MobjInfo { doomednum: 76, spawnstate: StateNum::S_HANGTSKULL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 64*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC82
    MobjInfo { doomednum: 77, spawnstate: StateNum::S_HANGTLOOKUP, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 64*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC83
    MobjInfo { doomednum: 78, spawnstate: StateNum::S_HANGTNOBRAIN, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 16*FRACUNIT, height: 64*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_SOLID|MF_SPAWNCEILING|MF_NOGRAVITY, raisestate: StateNum::S_NULL },
    // MT_MISC84
    MobjInfo { doomednum: 79, spawnstate: StateNum::S_COLONGIBS, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP, raisestate: StateNum::S_NULL },
    // MT_MISC85
    MobjInfo { doomednum: 80, spawnstate: StateNum::S_SMALLPOOL, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP, raisestate: StateNum::S_NULL },
    // MT_MISC86
    MobjInfo { doomednum: 81, spawnstate: StateNum::S_BRAINSTEM, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 20*FRACUNIT, height: 16*FRACUNIT, mass: 100, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP, raisestate: StateNum::S_NULL },
    // MT_PUSH (Boom v2.02)
    MobjInfo { doomednum: 5001, spawnstate: StateNum::S_TNT1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 8, height: 8, mass: 10, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP, raisestate: StateNum::S_NULL },
    // MT_PULL (Boom v2.02)
    MobjInfo { doomednum: 5002, spawnstate: StateNum::S_TNT1, spawnhealth: 1000, seestate: StateNum::S_NULL, seesound: SfxId::None, reactiontime: 8, attacksound: SfxId::None, painstate: StateNum::S_NULL, painchance: 0, painsound: SfxId::None, meleestate: StateNum::S_NULL, missilestate: StateNum::S_NULL, deathstate: StateNum::S_NULL, xdeathstate: StateNum::S_NULL, deathsound: SfxId::None, speed: 0, radius: 8, height: 8, mass: 10, damage: 0, activesound: SfxId::None, flags: MF_NOBLOCKMAP, raisestate: StateNum::S_NULL },
];

/// Lookup `MobjType` by Vanilla `doomednum` (`p_mobj.c:P_SpawnMapThing`).
pub fn mobj_type_by_doomednum(doomednum: i16) -> Option<MobjType> {
    let target = doomednum as i32;
    for (i, info) in MOBJINFO.iter().enumerate() {
        if info.doomednum == target {
            return crate::savegame_tables::mobj_type_from_index(i as u32);
        }
    }
    None
}

/// Effective state tics accounting for `-fast` / Nightmare Pinky Demon speed-up (`g_game.c:1416-1425`).
#[inline]
pub fn state_tics(state: StateNum, fast_monsters: bool) -> i32 {
    let base = STATES[state as usize].tics;
    if fast_monsters && (state as u16) >= (StateNum::S_SARG_RUN1 as u16) && (state as u16) <= (StateNum::S_SARG_PAIN2 as u16) {
        base >> 1
    } else {
        base
    }
}

/// Effective mobj speed accounting for `-fast` / Nightmare projectile speed-up (`g_game.c:1426-1436`).
#[inline]
pub fn mobj_speed(mobj_type: MobjType, fast_monsters: bool) -> i32 {
    if fast_monsters {
        match mobj_type {
            MobjType::MT_BRUISERSHOT | MobjType::MT_HEADSHOT | MobjType::MT_TROOPSHOT => 20 * FRACUNIT,
            _ => MOBJINFO[mobj_type as usize].speed,
        }
    } else {
        MOBJINFO[mobj_type as usize].speed
    }
}
