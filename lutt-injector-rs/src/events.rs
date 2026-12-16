//! The one channel type background worker threads use to talk back to the GUI thread.
//! Installer/updater code only ever needs to append a log line or report a result, so
//! everything funnels through this small enum instead of each module inventing its own
//! ad-hoc callback shape.

use crate::updater::UpdateInfo;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Log(String),
    UpdateAvailable(UpdateInfo),
    /// An install/uninstall/UE4SS-repair run finished; re-enable the buttons.
    OperationFinished,
}
