//! Locate a unique visible target from the bounded screenshot, without fixed clicks.

use std::{
    fs::File,
    io::{Read, Seek, Write},
    ops::RangeInclusive,
    path::Path,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
pub(super) struct Rect {
    pub(super) left: u32,
    top: u32,
    right: u32,
    pub(super) bottom: u32,
}

impl Rect {
    pub(super) fn center(self) -> (u32, u32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

struct Word<'a> {
    line: [&'a str; 4],
    text: &'a str,
    bounds: Rect,
}

fn parse<'a>(tsv: &'a str, rows: &RangeInclusive<u32>) -> Vec<Word<'a>> {
    tsv.lines()
        .skip(1)
        .filter_map(|line| {
            let columns: Vec<_> = line.splitn(12, '\t').collect();
            if columns.len() != 12 || columns[0] != "5" {
                return None;
            }
            let left: u32 = columns[6].parse().ok()?;
            let top: u32 = columns[7].parse().ok()?;
            let right = left.checked_add(columns[8].parse().ok()?)?;
            let bottom = top.checked_add(columns[9].parse().ok()?)?;
            let text =
                columns[11].trim_matches(|character: char| !character.is_ascii_alphanumeric());
            (rows.contains(&top) && rows.contains(&bottom) && right <= 1440 && !text.is_empty())
                .then(|| Word {
                    line: [columns[1], columns[2], columns[3], columns[4]],
                    text,
                    bounds: Rect {
                        left,
                        top,
                        right,
                        bottom,
                    },
                })
        })
        .collect()
}

fn matched(output: &str, label: &str, rows: &RangeInclusive<u32>) -> Option<Rect> {
    let tokens: Vec<_> = label.split_ascii_whitespace().collect();
    let observed = parse(output, rows);
    let mut hits = observed.windows(tokens.len()).filter(|words| {
        words.iter().zip(&tokens).all(|(word, token)| {
            word.line == words[0].line && word.text.eq_ignore_ascii_case(token)
        }) && words
            .windows(2)
            .all(|pair| pair[1].bounds.left.saturating_sub(pair[0].bounds.right) <= 30)
    });
    let hit = hits.next()?;
    assert!(
        hits.next().is_none(),
        "Ambiguous painted workspace label {label:?}"
    );
    hit.iter().map(|word| word.bounds).reduce(Rect::union)
}

fn screenshot(path: &Path) -> File {
    let mut file = File::open(path).expect("Read retained workspace screenshot");
    assert!((24..=8 * 1024 * 1024).contains(&file.metadata().unwrap().len()));
    let mut header = [0; 24];
    file.read_exact(&mut header).unwrap();
    assert_eq!(&header[..16], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    assert_eq!(header[16..20], 1440u32.to_be_bytes());
    assert_eq!(header[20..24], 861u32.to_be_bytes());
    file.rewind().unwrap();
    file
}

async fn recognize(file: File, mode: &str) -> String {
    let args = [
        "stdin", "stdout", "-l", "eng", "--dpi", "300", "--psm", mode, "tsv",
    ]
    .map(str::to_owned);
    let result = nw_platform::process::run_readonly(
        Path::new("/usr/bin/tesseract"),
        &args,
        Duration::from_secs(4),
        96 * 1024,
        file,
        CancellationToken::new(),
    )
    .await
    .expect("Run installed workspace screenshot locator");
    assert_eq!(result.exit_code, Some(0));
    assert!(result.stdout.len() < 96 * 1024);
    String::from_utf8(result.stdout).unwrap()
}

pub(super) async fn find(path: &Path, label: &str, rows: &RangeInclusive<u32>) -> Option<Rect> {
    for mode in ["11", "6"] {
        let output = recognize(screenshot(path), mode).await;
        if let Some(hit) = matched(&output, label, rows) {
            return Some(hit);
        }
    }
    None
}

pub(super) async fn filter(path: &Path) -> Option<Rect> {
    // The hint text on a fresh empty filter is too small for full-frame OCR.
    // Keep the full evidence PNG and enlarge only the painted filter row.
    let args = [
        "png:-",
        "-crop",
        "288x33+0+35",
        "+repage",
        "-resize",
        "300%",
        "png:-",
    ]
    .map(str::to_owned);
    let result = nw_platform::process::run_readonly(
        Path::new("/usr/bin/convert"),
        &args,
        Duration::from_secs(4),
        256 * 1024,
        screenshot(path),
        CancellationToken::new(),
    )
    .await
    .expect("Enlarge the bounded Commands filter row");
    assert_eq!(result.exit_code, Some(0));
    assert!((24..256 * 1024).contains(&result.stdout.len()));
    let mut crop = tempfile::tempfile().unwrap();
    crop.write_all(&result.stdout).unwrap();
    crop.rewind().unwrap();
    let output = recognize(crop, "7").await;
    let rect = matched(&output, "Filter commands", &(0..=99))?;
    Some(Rect {
        left: rect.left / 3,
        top: 35 + rect.top / 3,
        right: rect.right / 3,
        bottom: 35 + rect.bottom / 3,
    })
}
