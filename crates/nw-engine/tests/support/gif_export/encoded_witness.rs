//! Corrupt actual encoded output without relying on decoder-normalized values.

use nw_domain::gif_export::{Loop, TimedPicture};

const LOOP: &[u8] = b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00";
const CONTROL: &[u8] = b"\x21\xf9\x04";

fn table_bytes(packed: u8) -> usize {
    if packed & 0x80 == 0 {
        0
    } else {
        3 * (2 << (packed & 7))
    }
}

pub(super) fn check(bytes: &[u8], timed: TimedPicture, mode: Loop) {
    timed.verify_encoded(bytes, mode).unwrap();
    let leading = 13 + table_bytes(bytes[10]);
    let first_control = match mode {
        Loop::Once => leading,
        Loop::Forever => {
            assert_eq!(&bytes[leading..leading + LOOP.len()], LOOP);
            leading + LOOP.len()
        }
    };
    assert_eq!(&bytes[first_control..first_control + 3], CONTROL);
    let image = first_control + 8;
    assert_eq!(bytes[image], 0x2c);
    let mut terminator = image + 11 + table_bytes(bytes[image + 9]);
    while bytes[terminator] != 0 {
        terminator += 1 + usize::from(bytes[terminator]);
    }
    let second_control = terminator + 1;
    assert_eq!(&bytes[second_control..second_control + 3], CONTROL);

    let mut zero_delay = bytes.to_vec();
    zero_delay[second_control + 4..second_control + 6].fill(0);
    assert!(
        timed
            .verify_encoded(&zero_delay, mode)
            .is_err_and(|error| error.message.contains("delay"))
    );
    let mut no_control = bytes.to_vec();
    no_control.drain(second_control..second_control + 8);
    assert!(timed.verify_encoded(&no_control, mode).is_err());
    let mut repeated_control = bytes.to_vec();
    repeated_control.splice(
        second_control..second_control,
        bytes[second_control..second_control + 8].iter().copied(),
    );
    assert!(timed.verify_encoded(&repeated_control, mode).is_err());

    let mut later_loop = bytes.to_vec();
    later_loop.splice(second_control..second_control, LOOP.iter().copied());
    assert!(
        timed
            .verify_encoded(&later_loop, mode)
            .is_err_and(|error| error.message.contains("loop"))
    );
    if mode == Loop::Forever {
        later_loop.drain(leading..first_control);
        assert!(timed.verify_encoded(&later_loop, mode).is_err());
        let mut finite_declaration = bytes.to_vec();
        finite_declaration[leading + LOOP.len() - 3] = 1;
        assert!(timed.verify_encoded(&finite_declaration, mode).is_err());
    }

    // The same byte sequence inside a length-prefixed image data block is not an extension.
    let mut payload = bytes.to_vec();
    payload.splice(
        terminator..terminator,
        std::iter::once(LOOP.len() as u8).chain(LOOP.iter().copied()),
    );
    timed.verify_encoded(&payload, mode).unwrap();

    let mut after_trailer = bytes.to_vec();
    after_trailer.push(0x3b);
    assert!(timed.verify_encoded(&after_trailer, mode).is_err());
    assert!(timed.verify_encoded(&bytes[..terminator], mode).is_err());
}
