//! Bound track pointer input to a ready, painted sidebar in the hosted fixture.
use super::Driver;
use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(super) const WIDTH: u32 = 1440;
pub(super) const HEIGHT: u32 = 861;
const COLUMN: u32 = 13;
// The selected sequence is above this strip. The track list can move within it.
const TOP: u32 = 300;
const STRIP_BYTES: usize = (HEIGHT - TOP) as usize * 3;
const TRACKS: usize = 3;
const ENABLED: [[u8; 3]; 2] = [[47, 107, 223], [50, 50, 50]];
const DISABLED: [[u8; 3]; 2] = [[38, 68, 126], [39, 39, 39]];

pub(super) fn open_screenshot(png: &Path) -> File {
    let mut file = File::open(png).expect("Open retained screenshot");
    let metadata = file.metadata().expect("Inspect retained screenshot");
    assert!(metadata.is_file() && (24..=8 * 1024 * 1024).contains(&metadata.len()));
    let mut header = [0; 24];
    file.read_exact(&mut header)
        .expect("Read screenshot header");
    assert_eq!(&header[..16], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    assert_eq!(header[16..20], WIDTH.to_be_bytes());
    assert_eq!(header[20..24], HEIGHT.to_be_bytes());
    file.rewind().expect("Rewind retained screenshot");
    file
}

pub(super) async fn target<D: Driver>(
    driver: &mut D,
    evidence: &str,
    current: usize,
    requested: usize,
) -> (u32, u32) {
    let png = driver.screenshot_path(evidence);
    let y = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            driver.screenshot(evidence).await;
            if let Some(y) = read_target(&png, current, requested).await {
                return y;
            }
            tokio::time::sleep(Duration::from_millis(125)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Track controls did not become ready in {}", png.display()));
    (COLUMN, y)
}

async fn read_target(png: &Path, current: usize, requested: usize) -> Option<u32> {
    let file = open_screenshot(png);
    let strip = format!("1x{}+{COLUMN}+{TOP}", HEIGHT - TOP);
    let args = [
        "-limit", "thread", "1", "-limit", "memory", "32MiB", "-limit", "map", "0", "-limit",
        "disk", "0", "png:-", "-crop", &strip, "+repage", "-alpha", "off", "-depth", "8", "rgb:-",
    ]
    .map(str::to_owned);
    let decoded = nw_platform::process::run_readonly(
        Path::new("/usr/bin/convert"),
        &args,
        Duration::from_secs(5),
        STRIP_BYTES,
        file,
        CancellationToken::new(),
    )
    .await
    .expect("Decode the retained track screenshot strip");
    assert_eq!(
        decoded.diagnostic_bytes, 0,
        "Track screenshot decoder reported an error"
    );
    assert_eq!(
        decoded.exit_code,
        Some(0),
        "Track screenshot decoder failed"
    );
    match (
        painted_row(&decoded.stdout, current, requested, ENABLED),
        painted_row(&decoded.stdout, current, requested, DISABLED),
    ) {
        (Some(y), None) => Some(y),
        // Owner reads can finish before the client publishes and paints the fresh capture.
        (None, Some(_)) => None,
        _ => panic!(
            "No unique painted track control from row {current} to {requested} in {}",
            png.display()
        ),
    }
}

fn painted_row(
    bytes: &[u8],
    current: usize,
    requested: usize,
    colors: [[u8; 3]; 2],
) -> Option<u32> {
    if bytes.len() != STRIP_BYTES || current >= TRACKS || requested >= TRACKS {
        return None;
    }
    let [active, idle] = colors;
    let mut top = TOP;
    let mut bands = Vec::new();
    for run in bytes.as_chunks::<3>().0.chunk_by(PartialEq::eq) {
        let height = run.len() as u32;
        let fill = run[0];
        if (16..=28).contains(&height) && (fill == active || fill == idle) {
            bands.push((top + height / 2, fill == active));
        }
        top += height;
    }
    let mut selected = bands.iter().enumerate().filter(|(_, (_, active))| *active);
    let first = selected.next()?.0.checked_sub(current)?;
    let tracks = bands.get(first..first + TRACKS)?;
    if selected.next().is_some()
        || !tracks.windows(2).all(|rows| (43..=45).contains(&(rows[1].0 - rows[0].0)))
        // The first track follows the Tracks heading, not another button in its row run.
        || (first > 0 && tracks[0].0 - bands[first - 1].0 < 55)
    {
        return None;
    }
    Some(tracks[requested].0)
}
