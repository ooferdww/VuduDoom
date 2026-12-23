//! Vanilla Doom cheat effects (`doom_og/st_stuff.c`, `doom_og/p_inter.c`).
//!
//! Input parsing and mode policy live in the app layer (`doom_app::cheats`).
//! This module contains only deterministic player-state mutations used by the
//! cheat dispatcher and the runtime checks for `CF_GODMODE` / `CF_NOCLIP`.

use crate::game_tables::GameTables;
use crate::player::PlayerBody;
use crate::weapons::WP_CHAINSAW;

/// Vanilla `player_t.cheats` bitflags (`doom_og/d_player.h:71-75`).
pub const CF_NOCLIP: i32 = 1;
pub const CF_GODMODE: i32 = 2;
pub const CF_NOMOMENTUM: i32 = 4;

pub const NUMWEAPONS: usize = 9;
pub const NUMAMMO: usize = 4;
pub const NUMCARDS: usize = 6;

/// Vanilla `powertype_t` (`doom_og/doomdef.h:216-221`).
pub const PW_INVULNERABILITY: usize = 0;
pub const PW_STRENGTH: usize = 1;
pub const PW_INVISIBILITY: usize = 2;
pub const PW_IRONFEET: usize = 3;
pub const PW_ALLMAP: usize = 4;
pub const PW_INFRARED: usize = 5;

/// Vanilla `INVULNTICS`, `INVISTICS`, `IRONTICS`, `INFRATICS` (`p_inter.c`).
pub const INVULNTICS: i32 = 30 * 35;
pub const INVISTICS: i32 = 60 * 35;
pub const IRONTICS: i32 = 60 * 35;
pub const INFRATICS: i32 = 120 * 35;

/// Vanilla `P_GiveBody` (`doom_og/p_inter.c:229-242`), capped at `MAXHEALTH = 100`.
pub fn give_body(body: &mut PlayerBody, tables: &GameTables, num: i32) -> bool {
    let max_health = tables.misc.max_health;
    if body.health >= max_health {
        return false;
    }
    body.health = (body.health + num).min(max_health);
    // `p_inter.c:239`: `player->mo->health = player->health;`
    body.mobj_health = body.health;
    true
}

/// Vanilla `P_GiveArmor` (`doom_og/p_inter.c:252-266`).
pub fn give_armor(body: &mut PlayerBody, armor_type: i32) -> bool {
    let hits = armor_type * 100;
    if body.armorpoints >= hits {
        return false;
    }
    body.armortype = armor_type;
    body.armorpoints = hits;
    true
}

#[inline]
fn power_timer(body: &mut PlayerBody, power: usize) -> Option<&mut i32> {
    match power {
        PW_INVULNERABILITY => Some(&mut body.invulnerability_tics),
        PW_STRENGTH => Some(&mut body.strength_tics),
        PW_INVISIBILITY => Some(&mut body.invisibility_tics),
        PW_IRONFEET => Some(&mut body.ironfeet_tics),
        PW_ALLMAP => Some(&mut body.allmap_tics),
        PW_INFRARED => Some(&mut body.infrared_tics),
        _ => None,
    }
}

#[inline]
fn power_timer_value(body: &PlayerBody, power: usize) -> i32 {
    match power {
        PW_INVULNERABILITY => body.invulnerability_tics,
        PW_STRENGTH => body.strength_tics,
        PW_INVISIBILITY => body.invisibility_tics,
        PW_IRONFEET => body.ironfeet_tics,
        PW_ALLMAP => body.allmap_tics,
        PW_INFRARED => body.infrared_tics,
        _ => 0,
    }
}

/// Vanilla `P_GivePower` (`doom_og/p_inter.c:290-331`).
pub fn give_power(body: &mut PlayerBody, tables: &GameTables, power: usize) -> bool {
    match power {
        PW_INVULNERABILITY => {
            body.invulnerability_tics = INVULNTICS;
            true
        }
        PW_INVISIBILITY => {
            // `player->mo->flags |= MF_SHADOW` is represented by the timer in Vudu.
            body.invisibility_tics = INVISTICS;
            true
        }
        PW_INFRARED => {
            body.infrared_tics = INFRATICS;
            true
        }
        PW_IRONFEET => {
            body.ironfeet_tics = IRONTICS;
            true
        }
        PW_STRENGTH => {
            let _ = give_body(body, tables, 100);
            body.strength_tics = 1;
            true
        }
        PW_ALLMAP => {
            if body.allmap_tics != 0 {
                return false;
            }
            body.allmap_tics = 1;
            true
        }
        _ => false,
    }
}

/// `iddqd`: toggle `CF_GODMODE`; enabling restores health to 100
/// (`doom_og/st_stuff.c:549-562`). Returns the new enabled state.
pub fn toggle_god(body: &mut PlayerBody, tables: &GameTables) -> bool {
    body.cheats ^= CF_GODMODE;
    let enabled = (body.cheats & CF_GODMODE) != 0;
    if enabled {
        body.health = tables.misc.god_health;
        // `st_stuff.c:554-557`: `plyr->mo->health = 100; plyr->health = 100;`
        body.mobj_health = tables.misc.god_health;
    }
    enabled
}

/// `idfa`: `Ammo (no keys) Added` (`doom_og/st_stuff.c:564-576`).
pub fn give_fa(body: &mut PlayerBody, tables: &GameTables) {
    give_fa_values(
        body,
        tables.misc.idfa_armor,
        tables.misc.idfa_armor_class,
    );
}

fn give_fa_values(body: &mut PlayerBody, armorpoints: i32, armortype: i32) {
    body.armorpoints = armorpoints;
    body.armortype = armortype;
    body.weapons.owned = [true; NUMWEAPONS];
    for i in 0..NUMAMMO {
        body.weapons.ammo[i] = body.weapons.max_ammo[i];
    }
}

/// `idkfa`: `Very Happy Ammo Added` (`doom_og/st_stuff.c:578-593`).
pub fn give_kfa(body: &mut PlayerBody, tables: &GameTables) {
    give_fa_values(
        body,
        tables.misc.idkfa_armor,
        tables.misc.idkfa_armor_class,
    );
    body.cards = [true; NUMCARDS];
}

/// `idspispopd` / `idclip`: toggle `CF_NOCLIP`.
pub fn toggle_noclip(body: &mut PlayerBody) -> bool {
    body.cheats ^= CF_NOCLIP;
    (body.cheats & CF_NOCLIP) != 0
}

/// `idbehold?` (`doom_og/st_stuff.c:636-649`):
/// - if the power is absent, call `P_GivePower`;
/// - otherwise force non-strength powers to `1` and toggle strength to `0`.
pub fn toggle_power(body: &mut PlayerBody, tables: &GameTables, power: usize) {
    if !(0..=PW_INFRARED).contains(&power) {
        return;
    }
    if power_timer_value(body, power) == 0 {
        let _ = give_power(body, tables, power);
    } else if power != PW_STRENGTH {
        if let Some(timer) = power_timer(body, power) {
            *timer = 1;
        }
    } else {
        body.strength_tics = 0;
    }
}

/// `idchoppers`: grant the chainsaw and boolean invulnerability
/// (`doom_og/st_stuff.c:656-662` stores `powers[pw_invulnerability] = true`).
pub fn give_choppers(body: &mut PlayerBody) {
    body.weapons.owned[WP_CHAINSAW] = true;
    body.invulnerability_tics = 1;
}

/// Vanilla `P_CheckPosition`/`P_TryMove` no-clip test for a player body.
#[inline]
pub fn player_noclip(body: &PlayerBody) -> bool {
    (body.cheats & CF_NOCLIP) != 0
}

/// Vanilla `P_PlayerThink` god-mode damage test (`doom_og/p_inter.c:847-852`).
#[inline]
pub fn player_god(body: &PlayerBody) -> bool {
    (body.cheats & CF_GODMODE) != 0
}

/// Vanilla `P_DamageMobj` god/invulnerability threshold test.
#[inline]
pub fn player_immune_to_damage(body: &PlayerBody, damage: i32) -> bool {
    damage < 1000 && (player_god(body) || body.invulnerability_tics > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::{Fixed, FRACUNIT};

    fn tables() -> GameTables {
        GameTables::vanilla()
    }

    fn test_body() -> PlayerBody {
        PlayerBody::spawn(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(128),
            0,
        )
    }

    #[test]
    fn god_toggle_flags_and_health() {
        let mut body = test_body();
        body.health = 37;
        assert!(toggle_god(&mut body, &tables()));
        assert_eq!(body.cheats & CF_GODMODE, CF_GODMODE);
        assert_eq!(body.health, 100);

        // Damage below 1000 is ignored while god mode is active.
        body.damage_player(50);
        assert_eq!(body.health, 100);
        assert_eq!(body.player_state, crate::player::PlayerState::Live);

        assert!(!toggle_god(&mut body, &tables()));
        assert_eq!(body.cheats & CF_GODMODE, 0);
        body.damage_player(25);
        assert_eq!(body.health, 75);
    }

    #[test]
    fn fa_and_kfa_fill_inventory() {
        let mut body = test_body();
        give_fa(&mut body, &tables());
        assert_eq!(body.armorpoints, 200);
        assert_eq!(body.armortype, 2);
        assert!(body.weapons.owned.iter().all(|&o| o));
        assert_eq!(body.weapons.ammo, body.weapons.max_ammo);
        assert_eq!(body.cards, [false; 6]);

        let mut body = test_body();
        body.weapons.max_ammo = [400, 100, 600, 100];
        give_kfa(&mut body, &tables());
        assert_eq!(body.weapons.ammo, [400, 100, 600, 100]);
        assert_eq!(body.cards, [true; 6]);
    }

    #[test]
    fn noclip_toggles_flag() {
        let mut body = test_body();
        assert!(!player_noclip(&body));
        assert!(toggle_noclip(&mut body));
        assert!(player_noclip(&body));
        assert!(!toggle_noclip(&mut body));
        assert!(!player_noclip(&body));
    }

    #[test]
    fn powerup_effects_and_toggles_match_vanilla() {
        let mut body = test_body();
        body.health = 20;
        toggle_power(&mut body, &tables(), PW_STRENGTH);
        assert_eq!(body.health, 100);
        assert_eq!(body.strength_tics, 1);
        toggle_power(&mut body, &tables(), PW_STRENGTH);
        assert_eq!(body.strength_tics, 0);

        let mut body = test_body();
        toggle_power(&mut body, &tables(), PW_INVULNERABILITY);
        assert_eq!(body.invulnerability_tics, INVULNTICS);
        body.invulnerability_tics = 25;
        toggle_power(&mut body, &tables(), PW_INVULNERABILITY);
        assert_eq!(body.invulnerability_tics, 1);

        let mut body = test_body();
        toggle_power(&mut body, &tables(), PW_INVISIBILITY);
        assert_eq!(body.invisibility_tics, INVISTICS);
        toggle_power(&mut body, &tables(), PW_IRONFEET);
        assert_eq!(body.ironfeet_tics, IRONTICS);
        toggle_power(&mut body, &tables(), PW_INFRARED);
        assert_eq!(body.infrared_tics, INFRATICS);
        toggle_power(&mut body, &tables(), PW_ALLMAP);
        assert_eq!(body.allmap_tics, 1);
    }

    #[test]
    fn choppers_grants_chainsaw_and_boolean_invulnerability() {
        let mut body = test_body();
        give_choppers(&mut body);
        assert!(body.weapons.owned[WP_CHAINSAW]);
        assert_eq!(body.invulnerability_tics, 1);
    }

    #[test]
    fn god_mode_blocks_damage_paths() {
        let mut body = test_body();
        toggle_god(&mut body, &tables());
        assert!(player_immune_to_damage(&body, 999));
        assert!(!player_immune_to_damage(&body, 1000));
        body.damage_player_from(200, Some((Fixed(FRACUNIT), Fixed::ZERO)));
        assert_eq!(body.health, 100);
    }

    #[test]
    fn level_finish_keeps_cheat_flags_but_reborn_clears_them() {
        let mut body = test_body();
        body.cheats = CF_GODMODE | CF_NOCLIP;
        body.invulnerability_tics = 123;
        body.cards[0] = true;

        // Vanilla `G_PlayerFinishLevel`: powers/cards cleared, cheats kept.
        body.clear_level_powers();
        assert_eq!(body.cheats, CF_GODMODE | CF_NOCLIP);
        assert_eq!(body.invulnerability_tics, 0);
        assert!(!body.cards[0]);

        // Vanilla `G_PlayerReborn`: death resets cheat flags.
        body.reborn();
        assert_eq!(body.cheats, 0);
    }
}
