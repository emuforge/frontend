//! **The savestates of a server's game**: the ten slots are the same on every device and in the
//! browser. The last one that was saved in a slot is in it. One that was saved elsewhere in the
//! meantime is kept on the server, beside the slots.

use forge_app::slots::Slots;
use forge_menu::SLOTS;

use super::*;
use crate::remote::slot_note;

/// One device's slots are compared with a server's one after another.
static ONE: Mutex<()> = Mutex::new(());

impl GameSaves {
    /// The same for another disc of the game, which has slots of its own: its file on the server,
    /// and what it is.
    pub fn of_disc(&self, file: String, game: String) -> Self {
        Self { file, game, ..self.clone() }
    }

    /// Brings the slots here and on the server to the same states, while the game is played or
    /// after it.
    ///
    /// # Errors
    /// As [`GameSaves::before`]. The slots that were not reached are compared the next time.
    pub fn states(&self) -> Result<(), String> {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        if self.game.is_empty() {
            return Ok(());
        }
        let slots = Slots::new(&self.folder, &self.core, &self.game);
        let all = self.client.saves(&self.file)?;
        for slot in 0..SLOTS {
            // What such a state needs can be gigabytes.
            if slots.needs_files(slot) {
                continue;
            }
            let there = all.iter().find(|save| save.slot() == Some(slot));
            let key = format!("{}/{}/{}/state{slot}", self.server, self.system, self.game);
            let known = known(&self.data, &key);
            let here = self.state(&slots, slot);
            if here.is_none() && there.is_none() {
                continue;
            }
            if let (None, Some(there)) = (&here, there)
                && known.as_deref() == Some(&there.sha256)
            {
                // It was deleted here.
                self.client.delete_save(there.id)?;
                forget(&self.data, &key);
                continue;
            }
            if let (Some((_, sha, _)), None) = (&here, there)
                && known.as_deref() == Some(sha)
            {
                // It was deleted on another device. The one here stays, and stays here.
                continue;
            }
            let step = decide(
                here.as_ref().map(|(_, sha, at)| (sha.as_str(), *at)),
                known.as_deref(),
                there.map(|save| (save.sha256.as_str(), save.at)),
            );
            if step != Do::Nothing {
                log::info!(target: "server", "{} slot {slot}: {step:?}", self.file);
            }
            if let (Do::Bring | Do::BringAndTake, Some((state, sha, at))) = (step, &here) {
                let last = step == Do::Bring;
                // What both had is written over. Another one is kept.
                let replaces = there.filter(|t| known.as_deref() == Some(&t.sha256)).map(|t| t.id);
                self.bring_state(&slots, slot, (state, *at), last, replaces)?;
                note(&self.data, &key, sha);
            }
            if let (Do::Take | Do::BringAndTake, Some(there)) = (step, there) {
                let state = self.client.save_bytes(there.id)?;
                if sha256(&state) != there.sha256 {
                    return Err("the savestate did not come whole".into());
                }
                let picture =
                    there.picture.then(|| self.client.save_picture(there.id)).and_then(Result::ok);
                let picture = picture.and_then(|bytes| crate::meta::pictures::decode(&bytes).ok());
                // The player saved in it while it came: that one is the last.
                let now = self.state(&slots, slot);
                if now.as_ref().map(|(_, sha, _)| sha) != here.as_ref().map(|(_, sha, _)| sha) {
                    continue;
                }
                let (size, rgba) =
                    picture.map_or(((0, 0), Vec::new()), |(rgba, w, h)| ((w, h), rgba));
                slots.save(slot, &state, size, &rgba).map_err(|e| e.to_string())?;
                let file = std::fs::File::options().write(true).open(slots.state_path(slot));
                file.and_then(|file| file.set_modified(time(there.at)))
                    .map_err(|e| e.to_string())?;
                note(&self.data, &key, &there.sha256);
            }
        }
        Ok(())
    }

    /// The state that is in a slot, its SHA-256, and when it was saved.
    fn state(&self, slots: &Slots, slot: usize) -> Option<(Vec<u8>, String, i64)> {
        let at = seconds(slots.state_path(slot).metadata().and_then(|m| m.modified()));
        let state = slots.load(slot).ok()?;
        let sha = sha256(&state);
        Some((state, sha, at))
    }

    fn bring_state(
        &self,
        slots: &Slots,
        slot: usize,
        (state, at): (&[u8], i64),
        last: bool,
        replaces: Option<i64>,
    ) -> Result<(), String> {
        let (device, note) = (device(), slot_note(slot));
        let new = NewSave {
            kind: "state",
            slot: 1,
            note: if last { &note } else { "" },
            device: &device,
            core: &self.core,
            build: &self.build,
            session: "",
            at,
            use_it: false,
            replaces,
        };
        let kept = self.client.bring_save(&self.file, &new, state)?;
        if let Some((size, rgba)) = slots.picture(slot)
            && let Ok(picture) = forge_app::files::png_of(size, &rgba)
            && let Err(e) = self.client.bring_picture(kept.id, &picture)
        {
            log::info!(target: "server", "{e}");
        }
        Ok(())
    }
}
