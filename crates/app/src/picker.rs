//! The system's own file dialog, behind a trait: no test opens one.

use std::path::PathBuf;
use std::pin::Pin;

use rfd::AsyncFileDialog;

/// How the player answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    File(PathBuf),
    /// The dialog was closed.
    Nothing,
    /// There was no dialog.
    NotOpened,
}

pub type Answer = Pin<Box<dyn Future<Output = Picked> + Send>>;

/// What the file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Mod,
    Modpack,
}

/// Asks for a mod's file, or a modpack's.
pub trait ModPicker {
    /// The dialog belongs to this window.
    fn ask(&self, wanted: Wanted, window: &slint::Window) -> Answer;
}

pub struct SystemPicker;

impl ModPicker for SystemPicker {
    fn ask(&self, wanted: Wanted, window: &slint::Window) -> Answer {
        let (title, files, ending) = match wanted {
            Wanted::Mod => ("Add a mod", "Mods", "jar"),
            Wanted::Modpack => ("Open a modpack file", "Modrinth modpacks", "mrpack"),
        };
        let dialog = AsyncFileDialog::new()
            .set_title(title)
            .add_filter(files, &[ending])
            .set_parent(&window.window_handle());
        Box::pin(async move {
            if !can_open().await {
                tracing::warn!("there is no file dialog: no portal answers and there is no zenity");
                return Picked::NotOpened;
            }
            let file = dialog.pick_file().await;
            file.map_or(Picked::Nothing, |file| Picked::File(file.path().to_owned()))
        })
    }
}

#[cfg(not(target_os = "linux"))]
async fn can_open() -> bool {
    true
}

#[cfg(target_os = "linux")]
use portal::can_open;

/// `rfd` answers the same for a dialog that was closed and for one that never opened. So this looks
/// first for what it would open: the desktop's portal, or `zenity`.
#[cfg(target_os = "linux")]
mod portal {
    use std::env;
    use std::time::Duration;

    use zbus::Connection;
    use zbus::connection::Builder;

    /// A portal may have to be started first.
    const PATIENCE: Duration = Duration::from_secs(10);

    pub async fn can_open() -> bool {
        has_zenity() || on_the_session_bus().await.unwrap_or(false)
    }

    fn has_zenity() -> bool {
        let folders = env::var_os("PATH").unwrap_or_default();
        env::split_paths(&folders).any(|folder| folder.join("zenity").is_file())
    }

    async fn on_the_session_bus() -> zbus::Result<bool> {
        let bus = Builder::session()?.method_timeout(PATIENCE).build().await?;
        Ok(opens_files(&bus).await)
    }

    /// A portal without a dialog of its own leaves this part of it out.
    async fn opens_files(bus: &Connection) -> bool {
        let version = bus.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.portal.FileChooser", "version"),
        );
        version.await.is_ok()
    }

    #[cfg(test)]
    mod tests {
        use std::os::unix::net::UnixStream;

        use super::*;

        const PLACE: &str = "/org/freedesktop/portal/desktop";

        struct OpenUri;

        #[zbus::interface(name = "org.freedesktop.portal.OpenURI")]
        impl OpenUri {
            #[zbus(property, name = "version")]
            fn version(&self) -> u32 {
                5
            }
        }

        struct FileChooser;

        #[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
        impl FileChooser {
            #[zbus(property, name = "version")]
            fn version(&self) -> u32 {
                4
            }
        }

        /// Both ends of a connection, with the test at the portal's.
        async fn portal(chooses_files: bool) -> (Connection, Connection) {
            let (portal, launcher) = UnixStream::pair().unwrap();
            let mut portal = Builder::async_io_unix_stream(portal)
                .server(zbus::Guid::generate())
                .unwrap()
                .p2p()
                .serve_at(PLACE, OpenUri)
                .unwrap();
            if chooses_files {
                portal = portal.serve_at(PLACE, FileChooser).unwrap();
            }
            let launcher = Builder::async_io_unix_stream(launcher).p2p();
            tokio::try_join!(portal.build(), launcher.build()).unwrap()
        }

        #[tokio::test]
        async fn a_portal_opens_files_only_when_it_has_that_part() {
            let (_portal, launcher) = portal(true).await;
            assert!(opens_files(&launcher).await);
            let (_portal, launcher) = portal(false).await;
            assert!(!opens_files(&launcher).await);
        }
    }
}
