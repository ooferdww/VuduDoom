//! App-side demo recording file I/O.
//!
//! OS file access stays above the simulation boundary. `doom_sim::demo`
//! handles only in-memory encoding/buffering; this module implements Vanilla
//! `G_RecordDemo`'s unconditional `.lmp` suffix and `M_WriteFile`'s
//! create/truncate write relative to the process CWD.

use std::fs;
use std::path::PathBuf;

use doom_sim::boom::BoomDemoRecorder;
use doom_sim::demo::DemoRecorder;

/// Resolve a `-record <name>` argument to its output path.
///
/// Matches Vanilla `strcpy(demoname, name); strcat(demoname, ".lmp")`
/// (`doom_og/g_game.c:1536-1537`): `.lmp` is appended unconditionally, so
/// `foo` becomes `foo.lmp` and `foo.lmp` becomes `foo.lmp.lmp`.
pub fn record_path(name: &str) -> PathBuf {
    PathBuf::from(format!("{}.lmp", name))
}

/// Write finished demo bytes to `<name>.lmp`.
///
/// Relative names resolve against the process CWD; existing files are
/// truncated. Parent directories are not created, matching `M_WriteFile`
/// (`doom_og/m_misc.c:112-133`). Errors include the resolved path and are
/// returned to the caller for visible reporting.
pub fn write_recorded_demo(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = record_path(name);
    fs::write(&path, bytes)
        .map_err(|e| format!("Failed to write demo '{}': {}", path.display(), e))?;
    Ok(path)
}

/// Append the Vanilla `0x80` end marker via `DemoRecorder::finish` (if needed)
/// and write the completed buffer to `<name>.lmp`.
pub fn finalize_recording(recorder: &mut DemoRecorder, name: &str) -> Result<PathBuf, String> {
    let bytes = recorder.finish();
    write_recorded_demo(name, bytes)
}

/// Append the Boom `0x80` end marker via `BoomDemoRecorder::finish` (if needed)
/// and write the completed buffer to `<name>.lmp`.
pub fn finalize_boom_recording(
    recorder: &mut BoomDemoRecorder,
    name: &str,
) -> Result<PathBuf, String> {
    let bytes = recorder.finish();
    write_recorded_demo(name, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use doom_sim::demo::{
        DemoHeader, TicCmd, VanillaDemo, DEMOMARKER, VANILLA_V19_DEMO_VERSION,
    };

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "vudu_demo_io_test_{}_{}_{}_{}",
                std::process::id(),
                seq,
                nanos,
                tag
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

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

    #[test]
    fn record_path_appends_lmp_unconditionally() {
        assert_eq!(record_path("foo"), PathBuf::from("foo.lmp"));
        assert_eq!(record_path("foo.lmp"), PathBuf::from("foo.lmp.lmp"));
        assert_eq!(
            record_path("dir/demo"),
            PathBuf::from("dir/demo.lmp")
        );
    }

    #[test]
    fn finalize_recording_writes_header_marker_and_truncates() {
        let dir = TempDir::new("finalize");
        let prefix = dir.path("capture").to_string_lossy().into_owned();
        let expected = record_path(&prefix);
        assert_eq!(expected.extension().and_then(|e| e.to_str()), Some("lmp"));

        let mut recorder = DemoRecorder::new(test_header(), 0x20000).unwrap();
        let path = finalize_recording(&mut recorder, &prefix).unwrap();
        assert_eq!(path, expected);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 13 + 1);
        assert_eq!(&bytes[..13], &test_header().encode_v19());
        assert_eq!(bytes[13], DEMOMARKER);
        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.header.version, 109);
        assert!(demo.tics.is_empty());

        // A second write overwrites via truncation, not append.
        fs::write(&path, [1u8; 64]).unwrap();
        let short = [109u8, 0x80];
        let second_path = write_recorded_demo(&prefix, &short).unwrap();
        assert_eq!(second_path, expected);
        let reloaded = fs::read(&path).unwrap();
        assert_eq!(reloaded, short);
    }

    #[test]
    fn finalize_recording_writes_marker_once_when_recorder_already_finished() {
        let dir = TempDir::new("already_finished");
        let prefix = dir.path("full").to_string_lossy().into_owned();
        let expected = record_path(&prefix);
        // Minimum buffer allows zero tics and finalizes on the first write attempt.
        let mut recorder = DemoRecorder::new(test_header(), 14).unwrap();
        let mut cmd = doom_sim::demo::TicCmd::default();
        assert!(!recorder.write_tic(&mut cmd));
        assert!(recorder.is_finished());

        let path = finalize_recording(&mut recorder, &prefix).unwrap();
        assert_eq!(path, expected);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 14);
        assert_eq!(bytes[13], DEMOMARKER);
        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert!(demo.tics.is_empty());
    }

    #[test]
    fn write_recorded_demo_reports_missing_parent_without_creating_dirs() {
        let dir = TempDir::new("missing_parent");
        let prefix = dir
            .path("does_not_exist")
            .join("demo")
            .to_string_lossy()
            .into_owned();
        let err = write_recorded_demo(&prefix, &[109, 0x80]).unwrap_err();
        assert!(err.contains("Failed to write demo"), "err: {}", err);
        assert!(err.contains(".lmp"), "err: {}", err);
        assert!(!dir.path("does_not_exist").exists());
    }

    #[test]
    fn finalize_recording_writes_short_tic_stream_and_quantized_commands() {
        let dir = TempDir::new("turning_stream");
        let prefix = dir.path("turning").to_string_lossy().into_owned();
        let mut recorder = DemoRecorder::new(test_header(), 0x20000).unwrap();
        let mut expected = Vec::new();
        for raw_angle in [100i16, 100, -640, 128] {
            let mut cmd = TicCmd {
                forward_move: 50,
                side_move: -24,
                angle_turn: raw_angle,
                buttons: 0x05,
            };
            assert!(recorder.write_tic(&mut cmd));
            expected.push(cmd);
        }
        let path = finalize_recording(&mut recorder, &prefix).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 13 + 4 * 4 + 1);
        assert_eq!(bytes[bytes.len() - 1], DEMOMARKER);
        // Stored high bytes for no-carry, negative, and +128 tie turning cases.
        assert_eq!(bytes[13 + 0 * 4 + 2], 0);
        assert_eq!(bytes[13 + 1 * 4 + 2], 0);
        assert_eq!(bytes[13 + 2 * 4 + 2], 0xFE);
        assert_eq!(bytes[13 + 3 * 4 + 2], 0x01);
        let demo = VanillaDemo::parse(&bytes).unwrap();
        assert_eq!(demo.tics, expected);
        assert_eq!(demo.tics[0].angle_turn, 0);
        assert_eq!(demo.tics[1].angle_turn, 0);
        assert_eq!(demo.tics[2].angle_turn, -512);
        assert_eq!(demo.tics[3].angle_turn, 256);
    }
}
