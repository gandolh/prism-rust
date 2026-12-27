//! The Settings screen: what the player chose and what can be chosen. [About](super::about) is at
//! its foot.

use prism_rust_core::settings::{MOST_DOWNLOADS, Settings};

use super::Choice;
use crate::messages::{self, Failure};

const GB: u32 = 1024;
/// What the rest of the computer should keep.
const LEFT_FREE_MB: u32 = 2 * GB;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the window.
    PickMemory(String),
    PickDownloads(String),
    // From the workers.
    /// All the memory of this computer.
    Memory(u32),
    Saved(Result<(), Failure>),
    Failed(Failure),
}

pub struct SettingsScreen {
    settings: Settings,
    /// 0 until a worker has asked.
    total_mb: u32,
    problem: Option<Failure>,
}

impl SettingsScreen {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            total_mb: 0,
            problem: None,
        }
    }

    /// Whether the settings changed and have to be saved.
    pub fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::PickMemory(id) => {
                return self.change(|settings| settings.default_memory_mb = size_of(&id));
            }
            Event::PickDownloads(id) => {
                let Ok(downloads) = id.parse() else {
                    return false;
                };
                return self.change(|settings| settings.concurrent_downloads = downloads);
            }
            Event::Memory(total_mb) => self.total_mb = total_mb,
            Event::Saved(saved) => self.problem = saved.err(),
            Event::Failed(failure) => self.problem = Some(failure),
        }
        false
    }

    /// Whether that made a difference.
    pub fn change(&mut self, change: impl FnOnce(&mut Settings)) -> bool {
        let before = self.settings.clone();
        change(&mut self.settings);
        self.settings != before
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn memory(&self) -> MemoryPicker {
        let chosen = self.settings.default_memory_mb;
        MemoryPicker::new(messages::AUTOMATIC, chosen, self.total_mb)
    }

    pub fn downloads(&self) -> Vec<Choice> {
        let usual = Settings::default().concurrent_downloads;
        let row = |count: u8| {
            let note = if count == usual { "default" } else { "" };
            Choice::new(count.to_string(), count.to_string(), note)
        };
        (1..=MOST_DOWNLOADS).map(row).collect()
    }

    pub fn problem(&self) -> Option<&Failure> {
        self.problem.as_ref()
    }
}

/// How much memory the game may use, here and in the installation form.
#[derive(Debug, PartialEq, Eq)]
pub struct MemoryPicker {
    /// The first is for no size at all.
    pub choices: Vec<Choice>,
    pub chosen: usize,
    /// Empty when there is nothing to warn of.
    pub warning: &'static str,
}

impl MemoryPicker {
    /// Whole gigabytes up to the computer's total. A size that is none of them, from the dev CLI or
    /// another computer, gets a row of its own.
    pub fn new(none: &str, chosen: Option<u32>, total_mb: u32) -> Self {
        let mut sizes: Vec<u32> = (1..=total_mb / GB)
            .map(|gigabytes| gigabytes * GB)
            .collect();
        if let Some(size) = chosen
            && let Err(place) = sizes.binary_search(&size)
        {
            sizes.insert(place, size);
        }
        let leaves_little = |size| total_mb > 0 && total_mb.saturating_sub(size) < LEFT_FREE_MB;
        let place = chosen.and_then(|size| sizes.iter().position(|one| *one == size));
        let mut choices = vec![Choice::new("", none, "")];
        let rows = sizes.into_iter();
        choices.extend(rows.map(|size| Choice::new(size.to_string(), messages::size(size), "")));
        Self {
            choices,
            chosen: place.map_or(0, |place| place + 1),
            warning: if chosen.is_some_and(leaves_little) {
                messages::LITTLE_LEFT
            } else {
                ""
            },
        }
    }
}

/// The size a row of [`MemoryPicker`] stands for.
pub fn size_of(id: &str) -> Option<u32> {
    id.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(picker: &MemoryPicker) -> Vec<&str> {
        let rows = picker.choices.iter();
        rows.map(|row| row.text.as_str()).collect()
    }

    #[test]
    fn memory_goes_up_to_what_the_computer_has() {
        // What a computer sold with 4 GB says it has.
        let picker = MemoryPicker::new("Automatic", Some(2048), 3950);
        assert_eq!(texts(&picker), ["Automatic", "1 GB", "2 GB", "3 GB"]);
        assert_eq!(picker.chosen, 2);
        assert_eq!(size_of(&picker.choices[3].id), Some(3072));
        assert_eq!(size_of(&picker.choices[0].id), None);

        let unknown = MemoryPicker::new("Automatic", None, 0);
        assert_eq!((texts(&unknown), unknown.chosen), (vec!["Automatic"], 0));
    }

    #[test]
    fn a_size_of_another_kind_keeps_its_row() {
        let odd = MemoryPicker::new("Automatic", Some(1500), 3950);
        assert_eq!(
            texts(&odd),
            ["Automatic", "1 GB", "1,500 MB", "2 GB", "3 GB"]
        );
        assert_eq!(odd.chosen, 2);
        let large = MemoryPicker::new("Automatic", Some(8192), 2048);
        assert_eq!(texts(&large), ["Automatic", "1 GB", "2 GB", "8 GB"]);
        assert_eq!((large.chosen, large.warning), (3, messages::LITTLE_LEFT));
    }

    #[test]
    fn a_size_that_leaves_under_2_gb_is_warned_of() {
        let warning = |size, total| MemoryPicker::new("", size, total).warning;
        assert_eq!(warning(Some(6144), 8192), "");
        assert_eq!(warning(Some(6144), 8191), messages::LITTLE_LEFT);
        assert_eq!(warning(None, 1024), "", "nobody chose it");
        assert_eq!(warning(Some(6144), 0), "", "not known yet");
    }

    #[test]
    fn a_choice_is_saved_when_it_changes_something() {
        let mut screen = SettingsScreen::new(Settings::default());
        screen.handle(Event::Memory(8192));
        assert!(screen.handle(Event::PickMemory("3072".to_owned())));
        assert!(!screen.handle(Event::PickMemory("3072".to_owned())));
        assert_eq!(screen.settings().default_memory_mb, Some(3072));
        assert_eq!(screen.memory().chosen, 3);
        assert!(screen.handle(Event::PickMemory(String::new())));
        assert_eq!(screen.settings().default_memory_mb, None);

        let downloads = screen.downloads();
        assert_eq!(downloads.len(), 16);
        assert_eq!(downloads[5], Choice::new("6", "6", "default"));
        assert!(screen.handle(Event::PickDownloads("16".to_owned())));
        assert_eq!(screen.settings().concurrent_downloads, 16);
    }

    #[test]
    fn a_failed_save_is_shown_until_one_works() {
        let mut screen = SettingsScreen::new(Settings::default());
        let failure = Failure::plain("It broke.");
        screen.handle(Event::Saved(Err(failure.clone())));
        assert_eq!(screen.problem(), Some(&failure));
        screen.handle(Event::Saved(Ok(())));
        assert_eq!(screen.problem(), None);
    }
}
