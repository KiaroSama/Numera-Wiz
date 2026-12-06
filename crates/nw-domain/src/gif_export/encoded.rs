//! Verify the emitted GIF block stream independently of decoder defaults.

use super::{Loop, MAX_INLINE_BYTES, TimedPicture, invalid};
use crate::Result;

const LOOP_DECLARATION: &[u8] = b"\x0bNETSCAPE2.0\x03\x01\x00\x00\x00";
const WRONG_LOOP: &str = "GIF loop declaration differs from the reviewed Once or Forever setting";

struct GifBlocks<'a> {
    remaining: &'a [u8],
}

impl<'a> GifBlocks<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (prefix, rest) = self
            .remaining
            .split_at_checked(count)
            .ok_or_else(|| invalid("Encoded GIF block is incomplete"))?;
        self.remaining = rest;
        Ok(prefix)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn color_table(&mut self, packed: u8) -> Result<()> {
        if packed & 0x80 != 0 {
            self.take(3 * (2 << usize::from(packed & 7)))?;
        }
        Ok(())
    }

    fn image(&mut self) -> Result<()> {
        let descriptor = self.take(9)?;
        self.color_table(descriptor[8])?;
        if !(2..=8).contains(&self.byte()?) {
            return Err(invalid("Encoded GIF image has an invalid LZW code size"));
        }
        let mut length = self.byte()?;
        if length == 0 {
            return Err(invalid("Encoded GIF image has no data sub-block"));
        }
        while length != 0 {
            self.take(usize::from(length))?;
            length = self.byte()?;
        }
        Ok(())
    }
}

impl TimedPicture {
    /// Verify authored delays and loop declarations in the pinned muxer's GIF89a stream.
    /// The caller must independently verify the decoded frames and their cadence.
    pub fn verify_encoded(self, bytes: &[u8], loop_mode: Loop) -> Result<()> {
        if bytes.len() > MAX_INLINE_BYTES || !bytes.starts_with(b"GIF89a") {
            return Err(invalid(
                "GIF encoder did not produce a bounded GIF89a document",
            ));
        }
        let mut blocks = GifBlocks { remaining: bytes };
        let screen = blocks.take(13)?;
        blocks.color_table(screen[10])?;
        let mut infinite_loop = false;
        let mut has_control = false;
        let mut images = 0;
        loop {
            match blocks.byte()? {
                0x21 => match blocks.byte()? {
                    0xff => {
                        if loop_mode != Loop::Forever
                            || infinite_loop
                            || images != 0
                            || has_control
                            || blocks.take(LOOP_DECLARATION.len())? != LOOP_DECLARATION
                        {
                            return Err(invalid(WRONG_LOOP));
                        }
                        infinite_loop = true;
                    }
                    0xf9 => {
                        let control = blocks.take(6)?;
                        if has_control || control[0] != 4 || control[1] & 2 != 0 || control[5] != 0
                        {
                            return Err(invalid(
                                "Encoded GIF image has an invalid graphic control block",
                            ));
                        }
                        let delay = u16::from_le_bytes([control[2], control[3]]);
                        if delay == 0 || delay != self.delay_centiseconds {
                            return Err(invalid(
                                "Encoded GIF delay does not match the reviewed cadence",
                            ));
                        }
                        has_control = true;
                    }
                    _ => {
                        return Err(invalid(
                            "Encoded GIF contains an unexpected extension block",
                        ));
                    }
                },
                0x2c => {
                    if !has_control {
                        return Err(invalid(
                            "Encoded GIF image is missing its graphic control block",
                        ));
                    }
                    images += 1;
                    if images > self.frames {
                        return Err(invalid(
                            "Encoded GIF image count exceeds the reviewed frame count",
                        ));
                    }
                    blocks.image()?;
                    has_control = false;
                }
                0x3b => {
                    if !blocks.remaining.is_empty() || has_control || images != self.frames {
                        return Err(invalid(
                            "Encoded GIF images or trailer differ from the reviewed stream",
                        ));
                    }
                    if infinite_loop != (loop_mode == Loop::Forever) {
                        return Err(invalid(WRONG_LOOP));
                    }
                    return Ok(());
                }
                _ => return Err(invalid("Encoded GIF contains an unexpected block")),
            }
        }
    }
}
