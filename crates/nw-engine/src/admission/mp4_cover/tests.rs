use super::*;
use std::io::Write;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage\0\0\0\0IEND\xaeB`\x82";
const JPEG: &[u8] = b"\xff\xd8\xffimage\xff\xd9";

fn atom(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut result = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    result.extend(kind);
    result.extend(payload);
    result
}

fn data(kind: u32, locale: u32, image: &[u8]) -> Vec<u8> {
    let mut content = kind.to_be_bytes().to_vec();
    content.extend(locale.to_be_bytes());
    content.extend(image);
    atom(b"data", &content)
}

fn metadata(items: &[u8]) -> Vec<u8> {
    let mut contents = vec![0; 4];
    contents.extend(atom(b"hdlr", ITUNES_HANDLER));
    contents.extend(atom(b"ilst", items));
    atom(b"meta", &contents)
}

fn movie(items: &[u8]) -> Vec<u8> {
    atom(b"moov", &atom(b"udta", &metadata(items)))
}

fn mdta(key: &[u8], item_type: &[u8; 4]) -> Vec<u8> {
    let mut contents = vec![0; 4];
    contents.extend(atom(b"hdlr", MDTA_HANDLER));
    let mut keys = vec![0; 4];
    keys.extend(1u32.to_be_bytes());
    keys.extend(atom(b"mdta", key));
    contents.extend(atom(b"keys", &keys));
    contents.extend(atom(
        b"ilst",
        &atom(item_type, &data(1, 0, b"sample value")),
    ));
    atom(b"moov", &atom(b"udta", &atom(b"meta", &contents)))
}

fn inspect_fixture(payload: &[u8], cancel: &CancellationToken) -> Result<Option<CoverAtom>> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(payload).unwrap();
    file.seek(SeekFrom::Start(5)).unwrap();
    let result = inspect(&mut file, cancel);
    assert_eq!(file.stream_position().unwrap(), 5);
    result
}

pub(in crate::admission) fn exercise() {
    let cancel = CancellationToken::new();
    for (kind, format, image) in [(14, ImageFormat::Png, PNG), (13, ImageFormat::Jpeg, JPEG)] {
        let valid = movie(&atom(b"covr", &data(kind, 0, image)));
        let observed = inspect_fixture(&valid, &cancel).unwrap().unwrap();
        assert_eq!(
            observed,
            CoverAtom {
                format,
                bytes: image.len() as u64,
                sha256: hex::encode(Sha256::digest(image)),
            }
        );
    }
    for valid in [
        atom(b"moov", b""),
        movie(&atom(b"\xa9too", &data(1, 0, b"ffmpeg"))),
    ] {
        assert!(inspect_fixture(&valid, &cancel).unwrap().is_none());
    }

    assert!(
        inspect_fixture(&mdta(b"title", &1u32.to_be_bytes()), &cancel)
            .unwrap()
            .is_none()
    );

    let supported = data(14, 0, PNG);
    let hidden = data(42, 0, b"unsupported hidden cover");
    let mut extra = supported.clone();
    extra.extend(&hidden);
    let mut trailing = supported.clone();
    trailing.extend(b"junk");
    let mut implicit_data_size = supported.clone();
    implicit_data_size[..4].fill(0);
    let mut oversized_header = 1u32.to_be_bytes().to_vec();
    oversized_header.extend(b"data");
    oversized_header.extend((supported.len() as u64 + 8).to_be_bytes());
    oversized_header.extend(&supported[8..]);
    let mut covr_repeat = atom(b"covr", &supported);
    covr_repeat.extend(atom(b"covr", &hidden));
    let mut meta_repeat = metadata(&atom(b"covr", &supported));
    meta_repeat.extend(metadata(&atom(b"covr", &hidden)));
    let wrong_scope = atom(b"moov", &atom(b"trak", &atom(b"udta", &metadata(b""))));
    let mut generic = vec![0; 4];
    generic.extend(atom(b"hdlr", b"\0\0\0\0\0\0\0\0mdta\0\0\0\0"));
    generic.extend(atom(b"keys", b""));
    let mut hidden_movie = movie(b"");
    hidden_movie.extend(atom(b"hoov", &atom(b"mvhd", b"")));
    let mut disguised_movie = movie(b"");
    disguised_movie.extend(atom(b"free", &atom(b"mvhd", b"")));
    for invalid in [
        mdta(MDTA_ARTWORK, &1u32.to_be_bytes()),
        mdta(b"com.apple.quicktime.artwork\0hidden", &1u32.to_be_bytes()),
        mdta(b"title", b"covr"),
        mdta(b"title", &2u32.to_be_bytes()),
        hidden_movie,
        disguised_movie,
        movie(&atom(b"covr", &extra)),
        movie(&atom(b"covr", &trailing)),
        movie(&atom(b"covr", &implicit_data_size)),
        movie(&atom(b"covr", &oversized_header)),
        movie(&atom(b"covr", &hidden)),
        movie(&atom(b"covr", &data(13, 0, PNG))),
        movie(&atom(b"covr", &data(14, 0, b""))),
        movie(&atom(b"covr", &data(14, 1, PNG))),
        movie(&covr_repeat),
        atom(b"moov", &atom(b"udta", &meta_repeat)),
        atom(b"moov", &atom(b"udta", &atom(b"meta", &generic))),
        wrong_scope,
    ] {
        assert_eq!(
            inspect_fixture(&invalid, &cancel).unwrap_err().code,
            "COVER_UNSUPPORTED"
        );
    }
    cancel.cancel();
    assert_eq!(
        inspect_fixture(&movie(&atom(b"covr", &supported)), &cancel)
            .unwrap_err()
            .code,
        "CANCELLED"
    );
}
