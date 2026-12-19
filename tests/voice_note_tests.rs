use snipping_tool_ul::clipboard_image::hdrop_bytes;
use std::path::Path;

#[test]
fn file_clipboard_data_matches_dropfiles_layout() {
    let bytes = hdrop_bytes(&[Path::new(r"C:\a b.m4a"), Path::new("Ünï.mp4")]);
    assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
    assert_eq!(&bytes[4..16], &[0; 12], "point and fNC are zero");
    assert_eq!(
        u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
        1,
        "wide paths"
    );
    let units: Vec<u16> = bytes[20..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let expected: Vec<u16> = r"C:\a b.m4a"
        .encode_utf16()
        .chain([0])
        .chain("Ünï.mp4".encode_utf16())
        .chain([0, 0])
        .collect();
    assert_eq!(units, expected);
}

#[cfg(windows)]
mod windows_only {
    use snipping_tool_ul::recording::{m4a, voice};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ul-voice-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Com;
    impl Com {
        fn init() -> Self {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .unwrap();
            Com
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }

    #[test]
    fn a_tone_survives_aac_encoding_and_decoding() {
        let _com = Com::init();
        let dir = temp_dir("tone");
        let path = dir.join("tone.m4a");
        let rate = 48_000u32;
        let tone: Vec<i16> = (0..rate * 2)
            .map(|n| {
                ((n as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16
            })
            .collect();
        let mut writer = m4a::AacWriter::create(&path, rate, 1).unwrap();
        // Uneven chunks, like the 10 ms polls of a live recording.
        for chunk in tone.chunks(479) {
            writer.write(chunk).unwrap();
        }
        assert!((writer.seconds_written() - 2.0).abs() < 1e-9);
        writer.finish().unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp", "an MPEG-4 file");
        // 96 kbit/s for 2 s is 24 KB of audio, plus a small header.
        assert!(
            (20_000..40_000).contains(&bytes.len()),
            "{} bytes",
            bytes.len()
        );

        let (decoded_rate, channels, samples) = m4a::decode_pcm(&path).unwrap();
        assert_eq!((decoded_rate, channels), (48_000, 1));
        let seconds = samples.len() as f64 / 48_000.0;
        assert!((seconds - 2.0).abs() < 0.1, "decoded {seconds} s");
        // Skip the encoder's start-up delay, then count zero crossings:
        // a 440 Hz tone crosses zero 880 times a second.
        let body = &samples[4_800..samples.len() - 4_800];
        let crossings = body.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count() as f64;
        let expected = 880.0 * body.len() as f64 / 48_000.0;
        assert!(
            (crossings - expected).abs() < expected * 0.03,
            "{crossings} vs {expected}"
        );
        let rms =
            (body.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / body.len() as f64).sqrt();
        assert!((rms - 12_000.0 / 2f64.sqrt()).abs() < 1_500.0, "rms {rms}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_voice_note_needs_a_sound_source() {
        let dir = temp_dir("none");
        let error = voice::VoiceRecorder::start(
            voice::Sources {
                microphone: false,
                pc_sound: false,
            },
            dir.join("none.m4a"),
        )
        .err()
        .expect("refused");
        assert!(error.contains("microphone"), "{error}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_note_paths_never_reuse_a_name() {
        let dir = temp_dir("names");
        let first = snipping_tool_ul::recording::new_voice_note_path(&dir);
        std::fs::write(&first, b"x").unwrap();
        let second = snipping_tool_ul::recording::new_voice_note_path(&dir);
        assert_ne!(first, second);
        assert!(second.to_string_lossy().ends_with(" (2).m4a"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Records one second of PC sound (loopback hears nothing on a quiet PC,
    /// which still exercises the clock and padding). Run by hand: it opens
    /// the real audio devices.
    #[test]
    #[ignore = "opens real audio devices"]
    fn records_a_second_of_pc_sound() {
        let dir = temp_dir("live");
        let recorder = voice::VoiceRecorder::start(
            voice::Sources {
                microphone: false,
                pc_sound: true,
            },
            dir.join("live.m4a"),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1_000));
        let note = recorder.stop().unwrap();
        assert!((note.seconds - 1.0).abs() < 0.15, "{} s", note.seconds);
        let (_, _, samples) = m4a::decode_pcm(&note.path).unwrap();
        assert!((samples.len() as f64 / 48_000.0 - 1.0).abs() < 0.2);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
