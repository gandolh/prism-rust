//! What is known about newer versions of the mods on the page, and the job that puts them in. One such
//! job runs at a time, and it goes on while another page or another installation is shown.

use prism_rust_core::modplatform::modrinth::{Checked, Update};
use prism_rust_core::mods::ModInfo;
use prism_rust_core::task::Progress;

use crate::messages;

#[derive(Default)]
pub struct Updates {
    is_checking: bool,
    /// Each for a file that is as it was at the check.
    found: Vec<Update>,
    /// What the last check or the last job came to. Empty once the folder is another one.
    said: String,
    job: Option<Job>,
}

#[derive(Default)]
struct Job {
    progress: Progress,
    is_cancelled: bool,
}

impl Updates {
    /// The page is for another installation now. A job that runs goes on.
    pub fn forget(&mut self) {
        self.is_checking = false;
        self.found.clear();
        self.said.clear();
    }

    pub fn start_check(&mut self) {
        self.is_checking = true;
        self.said.clear();
    }

    /// `None` when there was no answer. Then what the last one said still holds.
    pub fn end_check(&mut self, checked: Option<Checked>, mods: &[ModInfo]) {
        self.is_checking = false;
        if let Some(checked) = checked {
            self.said = messages::updates_found(&checked);
            self.found = checked.updates;
            // One may have been removed or switched meanwhile.
            self.found
                .retain(|one| mods.iter().any(|info| info.file_name == one.file));
        }
    }

    /// The folder was read again. What was said about it holds until something in it differs, and an
    /// update until its own file does.
    pub fn follow(&mut self, old: &[ModInfo], new: &[ModInfo]) {
        if old == new {
            return;
        }
        self.said.clear();
        fn file<'a>(mods: &'a [ModInfo], name: &str) -> Option<&'a ModInfo> {
            mods.iter().find(|one| one.file_name == name)
        }
        self.found.retain(|one| {
            file(new, &one.file).is_some_and(|now| Some(now) == file(old, &one.file))
        });
        for one in &mut self.found {
            // They came with another mod, or were switched.
            one.new_deps
                .retain(|need| file(new, &need.file_name).is_none());
            one.switch_on
                .retain(|need| file(new, &need.file_name).is_some());
        }
    }

    pub fn start_job(&mut self) {
        self.said.clear();
        self.job = Some(Job::default());
    }

    pub fn show_progress(&mut self, progress: Progress) {
        if let Some(job) = &mut self.job {
            job.progress = progress;
        }
    }

    /// Says whether there is something to cancel.
    pub fn cancel(&mut self) -> bool {
        let can_cancel = self.can_cancel();
        if let Some(job) = &mut self.job {
            job.is_cancelled = true;
        }
        can_cancel
    }

    pub fn end_job(&mut self) {
        self.job = None;
    }

    /// These files have their new version. `said` is about all of them.
    pub fn take_out(&mut self, files: &[String], said: String) {
        self.found.retain(|one| !files.contains(&one.file));
        self.said = said;
    }

    /// Whether files are on their way into a mods folder.
    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn is_checking(&self) -> bool {
        self.is_checking
    }

    pub fn can_cancel(&self) -> bool {
        self.job.as_ref().is_some_and(|job| !job.is_cancelled)
    }

    pub fn found(&self) -> &[Update] {
        &self.found
    }

    pub fn of(&self, file: &str) -> Option<&Update> {
        self.found.iter().find(|one| one.file == file)
    }

    /// What is being done, or what came of it.
    pub fn line(&self) -> String {
        match &self.job {
            Some(job) => messages::updating(job.progress),
            None if self.is_checking => messages::CHECKING.to_owned(),
            None => self.said.clone(),
        }
    }
}
