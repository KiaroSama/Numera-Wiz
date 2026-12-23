/// Verified cleanup outcomes in the donor's report categories.
pub enum Outcome {
    Remuxed,
    CopiedUnchanged,
    Skipped,
    NoAudioMatch,
    Failed,
    CompanionCopied,
    CompanionSkipped,
    CompanionFailed,
}

#[derive(Default)]
pub struct OutcomeCounts {
    pub remuxed: usize,
    pub copied_unchanged: usize,
    pub skipped: usize,
    pub no_audio_match: usize,
    pub failed: usize,
    pub companion_copied: usize,
    pub companion_skipped: usize,
    pub companion_failed: usize,
}

impl OutcomeCounts {
    pub fn record(&mut self, outcome: Outcome) {
        let count = match outcome {
            Outcome::Remuxed => &mut self.remuxed,
            Outcome::CopiedUnchanged => &mut self.copied_unchanged,
            Outcome::Skipped => &mut self.skipped,
            Outcome::NoAudioMatch => &mut self.no_audio_match,
            Outcome::Failed => &mut self.failed,
            Outcome::CompanionCopied => &mut self.companion_copied,
            Outcome::CompanionSkipped => &mut self.companion_skipped,
            Outcome::CompanionFailed => &mut self.companion_failed,
        };
        *count += 1;
    }
}
