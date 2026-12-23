use super::*;
use nw_domain::records::FileIdentity;
use tempfile::NamedTempFile;

const PALETTE_BYTES: u64 = 16 * 1024;
const BOUNDS: [u64; 2] = [MAX_INTERMEDIATE_BYTES, PALETTE_BYTES];

pub(super) struct GifStages {
    files: [NamedTempFile; 2],
}

pub(super) struct CapturedStages {
    files: [NamedTempFile; 2],
    stamps: [SourceStamp; 2],
    identities: [FileIdentity; 2],
}

pub(super) fn retain(files: [NamedTempFile; 2]) {
    for file in files {
        if let Err(error) = file.keep() {
            tracing::warn!(%error, "Could not retain owned GIF artifact after uncertain process settlement");
        }
    }
}

impl GifStages {
    pub(super) fn new(workspace: &DirectoryStamp) -> Result<Self> {
        let stage = |suffix| {
            tempfile::Builder::new()
                .prefix(".numera-owned-gif-")
                .suffix(suffix)
                .tempfile_in(workspace.path())
                .map_err(files::io_error)
        };
        Ok(Self {
            files: [stage(".nut")?, stage(".png")?],
        })
    }

    pub(super) fn retain(self) {
        retain(self.files);
    }

    pub(super) fn append_generation(&self, args: &mut Vec<String>) -> Result<()> {
        args.extend(
            [
                "-map",
                "[edit]",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "ffv1",
                "-threads:v",
                "1",
                "-pix_fmt",
                "bgra",
                "-fps_mode",
                "passthrough",
                "-enc_time_base:v",
                "1/100",
                "-f",
                "nut",
                "-fs",
            ]
            .map(str::to_owned),
        );
        args.extend([
            MAX_INTERMEDIATE_BYTES.to_string(),
            format!("file:{}", files::path_text(self.files[0].path())?),
        ]);
        args.extend(
            [
                "-map",
                "[palette]",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-frames:v",
                "1",
                "-c:v",
                "png",
                "-threads:v",
                "1",
                "-pix_fmt",
                "rgba",
                "-f",
                "image2pipe",
                "-fs",
            ]
            .map(str::to_owned),
        );
        args.extend([
            PALETTE_BYTES.to_string(),
            format!("file:{}", files::path_text(self.files[1].path())?),
        ]);
        Ok(())
    }

    pub(super) async fn capture(self, cancel: &CancellationToken) -> Result<CapturedStages> {
        let token = cancel.clone();
        blocking(move || {
            let capture = |index: usize| {
                let file = &self.files[index];
                let stamp = SourceStamp::capture_open_resolved(
                    file.path(),
                    file.as_file().try_clone().map_err(files::io_error)?,
                )?;
                let limit = BOUNDS[index];
                if stamp.byte_len()? == 0 || stamp.byte_len()? >= limit {
                    return Err(invalid(
                        "GIF intermediate is empty or exceeded its reserved capacity",
                    ));
                }
                Ok((stamp.identity_with_limit(&token, limit)?, stamp))
            };
            let (edit, edit_stamp) = capture(0)?;
            let (palette, palette_stamp) = capture(1)?;
            let mut reader = palette_stamp.try_clone_file()?;
            use std::io::Read as _;
            reader.rewind().map_err(files::io_error)?;
            let mut png = Vec::new();
            reader
                .take(PALETTE_BYTES)
                .read_to_end(&mut png)
                .map_err(files::io_error)?;
            crate::media::preview::verify_rgba_png(&png, 16, 16, &token)?;
            Ok(CapturedStages {
                files: self.files,
                stamps: [edit_stamp, palette_stamp],
                identities: [edit, palette],
            })
        })
        .await
    }
}

impl CapturedStages {
    pub(super) async fn verified_inputs(
        &self,
        workspace: &DirectoryStamp,
        cancel: &CancellationToken,
    ) -> Result<Vec<String>> {
        workspace.revalidate()?;
        self.verified_hashes(cancel).await?;
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
        ]
        .map(str::to_owned)
        .to_vec();
        for (demuxer, file) in ["nut", "png_pipe"].into_iter().zip(&self.files) {
            args.extend(
                [
                    "-protocol_whitelist",
                    "file",
                    "-format_whitelist",
                    demuxer,
                    "-f",
                    demuxer,
                    "-threads",
                    "1",
                    "-i",
                ]
                .map(str::to_owned),
            );
            args.push(format!("file:{}", files::path_text(file.path())?));
        }
        Ok(args)
    }

    pub(super) async fn verified_hashes(&self, cancel: &CancellationToken) -> Result<[String; 2]> {
        // Re-read the same owned handles and their native path binding before/after consumption.
        let clone = |index: usize| {
            let stamp = &self.stamps[index];
            SourceStamp::capture_open_resolved(self.files[index].path(), stamp.try_clone_file()?)
        };
        let stamps = [clone(0)?, clone(1)?];
        let expected = self.identities.clone();
        let token = cancel.clone();
        blocking(move || {
            for ((stamp, expected), limit) in stamps.into_iter().zip(&expected).zip(BOUNDS) {
                if stamp.identity_with_limit(&token, limit)? != *expected {
                    return Err(invalid("Prepared GIF frames or palette changed"));
                }
                stamp.revalidate()?;
            }
            Ok(expected.map(|identity| identity.sha256))
        })
        .await
    }

    pub(super) fn into_files(self) -> [NamedTempFile; 2] {
        self.files
    }
}
