mod common;

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

use common::{Kiosk, snapshot};
use infokiosk_display::state::Update;
use infokiosk_protocol::{DisplayEvent, Language};
use slint::ComponentHandle;

/// a channel may differ this much, for anti-aliasing differences
const CHANNEL_TOLERANCE: u8 = 4;
/// share of pixels that may differ by more than that
const PIXEL_TOLERANCE: f64 = 0.001;

struct Image {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

fn reference(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/screenshots")
        .join(format!("{name}.png"))
}

fn take(kiosk: &Kiosk) -> Image {
    let buffer = kiosk.window().window().take_snapshot().unwrap();
    Image {
        width: buffer.width(),
        height: buffer.height(),
        rgb: buffer
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|rgba| &rgba[..3])
            .copied()
            .collect(),
    }
}

fn write(path: &Path, image: &Image) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create(path).unwrap()),
        image.width,
        image.height,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&image.rgb).unwrap();
}

fn read(path: &Path) -> Image {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap_or_else(|_| {
        panic!(
            "{} is missing, run `UPDATE_SCREENSHOTS=1 just test` to create it",
            path.display()
        )
    })));
    let mut reader = decoder.read_info().unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    rgb.truncate(info.buffer_size());
    Image {
        width: info.width,
        height: info.height,
        rgb,
    }
}

/// Compares the window with `tests/screenshots/<name>.png`. With `UPDATE_SCREENSHOTS`
/// set, the reference is rewritten instead; review the change in the commit.
fn check(kiosk: &Kiosk, name: &str) {
    let actual = take(kiosk);
    let path = reference(name);
    if std::env::var_os("UPDATE_SCREENSHOTS").is_some() {
        write(&path, &actual);
        return;
    }
    let expected = read(&path);
    assert_eq!(
        (actual.width, actual.height),
        (expected.width, expected.height),
        "{name}: size"
    );
    let differing = actual
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(expected.rgb.as_chunks::<3>().0)
        .filter(|(a, e)| {
            a.iter()
                .zip(*e)
                .any(|(a, e)| a.abs_diff(*e) > CHANNEL_TOLERANCE)
        })
        .count();
    let share = differing as f64 / f64::from(actual.width * actual.height);
    if share > PIXEL_TOLERANCE {
        let failed = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("screenshots")
            .join(format!("{name}.png"));
        write(&failed, &actual);
        panic!(
            "{name}: {differing} pixels differ, the screenshot is at {}",
            failed.display()
        );
    }
}

fn in_both_languages(kiosk: &mut Kiosk, name: &str) {
    in_both_languages_then(kiosk, name, |_| {});
}

/// `prepare` runs after each language switch, which as an event also counts as connected
fn in_both_languages_then(kiosk: &mut Kiosk, name: &str, prepare: impl Fn(&mut Kiosk)) {
    for (language, code) in [(Language::De, "de"), (Language::En, "en")] {
        let mut settings = snapshot().settings;
        settings.language = language;
        kiosk.event(DisplayEvent::SettingsChanged(settings));
        prepare(kiosk);
        check(kiosk, &format!("{name}-{code}"));
    }
}

#[test]
fn text_layout() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    in_both_languages(&mut kiosk, "text");
}

#[test]
fn stale_and_error_markers() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.tap_on("Verkehr");
    in_both_languages(&mut kiosk, "stale");
    kiosk.tap_on("Schule");
    in_both_languages(&mut kiosk, "error");
}

#[test]
fn details_overlay() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.tap_on("Meldung 2");
    assert!(kiosk.window().get_detail_open());
    in_both_languages(&mut kiosk, "detail");
}

#[test]
fn connection_lost() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    in_both_languages_then(&mut kiosk, "connection-lost", |kiosk| {
        kiosk.apply(Update::Lost);
    });
}

#[test]
fn connecting() {
    let kiosk = Kiosk::new();
    check(&kiosk, "connecting-de");
}
