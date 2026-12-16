//! The buzzer tones of a radio that has one (see `maarse_core::tones`): the
//! person's tones in flash, the commands for them, and which tone a
//! notification gets.

use super::{FwNode, Settings, emit, err};
use crate::bus;
use maarse_core::companion::{Command, Event, ToneName, ToneNotes, error_code};
use maarse_core::tones::{self, LEN, kind};
use rand_core::{CryptoRng, RngCore};

impl<R: RngCore + CryptoRng, S: Settings> FwNode<R, S> {
    /// The stored block, or the built-in choice when there is none.
    fn tone_block(&mut self) -> [u8; LEN] {
        let mut block = [0; LEN];
        self.settings.load_tones(&mut block);
        tones::check(&mut block);
        block
    }

    /// `GetTones`, `SetTone`, `SetToneKinds` and `PlayTone` (local only).
    #[inline(never)]
    pub(super) fn tone_command(&mut self, cmd: &Command) {
        match cmd {
            Command::GetTones => send_tones(&self.tone_block()),
            Command::SetTone { slot, name, notes } => {
                let mut block = self.tone_block();
                if !tones::set_slot(&mut block, usize::from(*slot), name, notes) {
                    return err(0, error_code::BAD_FRAME, "The radio does not accept this tone");
                }
                if !self.settings.save_tones(&block) {
                    return err(0, error_code::BAD_FRAME, "The radio could not store the tone");
                }
                send_tones(&block);
            }
            Command::SetToneKinds { kinds } => {
                let mut block = self.tone_block();
                if !tones::set_kinds(&mut block, kinds) || !self.settings.save_tones(&block) {
                    return err(0, error_code::BAD_FRAME, "The radio could not store the choice of tones");
                }
                emit(&Event::ToneKinds { kinds: *kinds });
            }
            Command::PlayTone { kind, notes } if *kind == tones::PLAY_NOTES => {
                if tones::valid(notes) {
                    bus::TUNE.signal(bus::Tune { notes: notes.clone(), urgent: true });
                }
            }
            Command::PlayTone { kind, .. } => self.ring(*kind),
            _ => {}
        }
    }

    /// Plays the tone chosen for this kind of notification.
    #[inline(never)]
    pub(super) fn ring(&mut self, kind: u8) {
        if usize::from(kind) >= tones::KINDS {
            return;
        }
        let block = self.tone_block();
        let Some((_, data)) = tones::tone(&block, tones::kinds(&block)[usize::from(kind)]) else { return };
        if let Ok(notes) = ToneNotes::from_slice(data) {
            bus::TUNE.signal(bus::Tune { notes, urgent: tones::urgent(kind) });
        }
    }

    /// A message for us arrived while this radio is the node.
    pub(super) fn ring_message(&mut self, kind: u8, text: &[u8]) {
        let name = core::str::from_utf8(&self.ext.name).unwrap_or("");
        let kind = if tones::mentions(text, name) { kind::MENTION } else { kind };
        self.ring(kind);
    }
}

fn send_tones(block: &[u8; LEN]) {
    let ids = (1..=tones::BUILT_IN.len() as u8).chain(tones::OWN..tones::OWN + tones::SLOTS as u8);
    for id in ids {
        if let Some((name, data)) = tones::tone(block, id)
            && let (Ok(name), Ok(notes)) = (ToneName::from_slice(name), ToneNotes::from_slice(data))
        {
            emit(&Event::Tone { id, name, notes });
        }
    }
    emit(&Event::ToneKinds { kinds: tones::kinds(block) });
}
