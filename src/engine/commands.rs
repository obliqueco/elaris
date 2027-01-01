// SPDX-License-Identifier: GPL-3.0-only

//! Requests from windows to the engine. Session-wide commands carry a lease;
//! view commands carry a tab ID in the enclosing command.

#[cfg(feature = "ladybird-bridge")]
use super::QuitCleanupReply;
use super::{ClearReply, Surface};
use crate::tab::TabId;
use elaris::engine_api::{KeyEvent, MediaAction, MouseEvent};
use elaris_core::downloads::{DownloadId, Request as DownloadRequest};
use elaris_core::extension_access::ExtensionAccess;
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::SiteForceDark;
use std::sync::Arc;

/// Page replies belong to one visit. A removal also clears pins and grants even if the
/// Extensions page or the site that requested it has since closed.
#[derive(Debug, PartialEq)]
pub(crate) enum ExtensionTarget {
    Visit(u64),
    Removal { id: String, visit: Option<u64> },
}

/// What the browser asks of the engine.
#[derive(Debug, PartialEq)]
pub(crate) enum Command {
    ReportWindow(Box<elaris::ladybird::WindowReport>),
    ExtensionWindowsReady,
    WindowRequestDone(u64, Result<Option<u64>, &'static str>),
    /// Every container that extensions may run in, replacing what was sent before.
    SetExtensionAccess(ExtensionAccess),
    /// Creates the tab's view, which shows its frames in the surface and paces them to the
    /// display. The context travels with the request, so a view can never open in another
    /// session because an earlier command was lost. The revision is captured before later
    /// queued navigation requests invalidate the surface.
    Open(
        TabId,
        Surface,
        ViewContext,
        elaris::engine_api::DisplayMetadata,
        u64,
    ),
    AdoptPopup {
        source: TabId,
        request: u64,
        tab: TabId,
        surface: Surface,
        display: elaris::engine_api::DisplayMetadata,
    },
    AdoptExtensionSidebar {
        source: TabId,
        request: u64,
        tab: TabId,
        surface: Surface,
        display: elaris::engine_api::DisplayMetadata,
    },
    View(TabId, ViewCommand),
    Shields(elaris_core::context::ContextKey, crate::shields::Policy),
    ShieldsSnapshot(TabId, Option<bool>),
    /// Destroys the tab's view. Nothing more is reported for it.
    Close(TabId),
    /// Closes a prepared sleeping view only if no Save request still needs it.
    CloseForSleep(TabId),
    /// Closes the old view and reports a barrier before a reset reuses its tab identity.
    CloseForReset(TabId, u64),
    /// Forgets what a sleeping tab had, as it closed without waking.
    ForgetSleep(TabId),
    PreflightClose(TabId),
    /// Starts a browser-owned transfer through Ladybird (a retry, Save Link As).
    StartDownload(DownloadId, DownloadRequest),
    /// Applies a browser-owned download action on the engine thread. The context is the sender's,
    /// which must be the one the download belongs to.
    DownloadAction(DownloadId, DownloadAction, elaris_core::context::ContextKey),
    /// The profile's last private window has closed. Nothing more is reported of its private
    /// downloads, and the engine answers so its next private window hears of its own.
    ForgetPrivateDownloads(elaris_core::context::ProfileId),
    /// A download operation in one profile's own native session, which opens on first use and stays
    /// open, holding the profile's lease, while a transfer of it runs.
    InSession(SessionScope, SessionCommand),
    /// Whether pages see a dark colour scheme.
    ColorScheme(bool),
    /// Paces these tabs' views to the display their window is on.
    SetDisplay(Vec<TabId>, elaris::engine_api::DisplayMetadata),
    /// Changes the native destination for subsequent downloads.
    SetDownloadDirectory(Option<std::path::PathBuf>),
    SetDownloadPrompt(bool),
    SetSpareRenderer(bool),
    /// Replaces the autoplay default and its site exceptions.
    SetAutoplay(
        elaris_core::permissions::AutoplayPolicy,
        Vec<(String, elaris_core::permissions::AutoplayPolicy)>,
    ),
    /// Replaces the global force-dark setting and the saved host overrides.
    SetForceDark(bool, Vec<(String, bool)>),
    /// Clears engine data last used at or after the Unix millisecond time, or for all time.
    ClearBrowsingData(Option<i64>, elaris::engine_api::BrowsingData, ClearReply),
    /// Clears the HTTP cache and reloads the tab without cached resources when it completes.
    ClearCacheAndReload(TabId),
    /// What each profile clears at quit: its native session, or the engine's own when `None`.
    #[cfg(feature = "ladybird-bridge")]
    ClearOnQuit(
        Vec<(Option<SessionScope>, elaris::engine_api::BrowsingData)>,
        QuitCleanupReply,
    ),
    #[cfg(any(test, feature = "ladybird-bridge"))]
    SetPermissions(elaris_core::permissions::PermissionStore),
    SetPermissionDefault(elaris_core::permissions::PermissionKind, bool),
    SetPermission(
        String,
        elaris_core::permissions::PermissionKind,
        elaris_core::permissions::PermissionState,
    ),
    /// Reads or changes site permissions in the private session of this tab.
    PrivateSitePermissions(TabId, String, PrivatePermissionChange),
    /// Reads or changes a temporary force-dark choice in the shared private session.
    PrivateSiteForceDark(TabId, String, PrivateForceDarkChange),
    /// Describes every engine process for the Task Manager in this tab.
    Processes(TabId),
    /// Updates Memory Saver's byte counts without waking a window for a reply.
    MeasureMemory(super::tab_memory::TabMemory),
    /// Ends the engine process with this Ladybird child ID and operating-system process ID, for
    /// the Task Manager in this tab. One whose pair no longer names a live process is left alone.
    EndProcess(TabId, u64, i64),
    /// The requesting tab, engine generation, reply destination and action.
    Extensions(
        TabId,
        u64,
        ExtensionTarget,
        elaris::ladybird::ExtensionManagement,
    ),
    /// Closes every view and stops the engine.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    Shutdown,
}

/// Site permissions the pinned Ladybird manager supports in private sessions.
pub(crate) const PRIVATE_PERMISSION_KINDS: [PermissionKind; 4] = [
    PermissionKind::Microphone,
    PermissionKind::Camera,
    PermissionKind::Location,
    PermissionKind::Notifications,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrivatePermissionChange {
    Read,
    Set(PermissionKind, PermissionState),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrivateForceDarkChange {
    Read,
    Set(SiteForceDark),
}

/// The context a view opens in, with the profile lease the engine keeps while it has that session
/// open. The engine's own sessions, and the private ones, need no lease.
#[derive(Clone, Debug)]
pub(crate) struct ViewContext {
    pub(crate) key: elaris_core::context::ContextKey,
    pub(crate) lease: Option<Arc<elaris_core::profiles::ProfileLease>>,
}

impl ViewContext {
    #[cfg(test)]
    pub(crate) const DEFAULT: Self = Self {
        key: elaris_core::context::ContextKey::DEFAULT,
        lease: None,
    };
}

impl PartialEq for ViewContext {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

/// The native session of a persistent context a command acts in, with the profile lease that
/// keeps that profile's storage from deletion while the session exists.
#[derive(Clone, Debug)]
pub(crate) struct SessionScope {
    pub(crate) key: elaris_core::context::ContextKey,
    pub(crate) lease: Arc<elaris_core::profiles::ProfileLease>,
}

impl PartialEq for SessionScope {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

/// What a command asks of one native session, in place of the engine-wide command that acts on the
/// engine's own session. A setting is kept by the engine and applied whenever the session opens.
#[derive(Debug, PartialEq)]
pub(crate) enum SessionCommand {
    #[cfg(any(test, feature = "ladybird-bridge"))]
    RestoreSessionCookies,
    Start(DownloadId, DownloadRequest),
    Action(DownloadId, DownloadAction),
    /// Where this session's later downloads are saved. None is the platform Downloads directory.
    Directory(Option<std::path::PathBuf>),
    DownloadPrompt(bool),
    /// Force dark for this session's pages, with the saved host overrides.
    ForceDark(bool, Vec<(String, bool)>),
    /// This session's autoplay default and site exceptions.
    Autoplay(
        elaris_core::permissions::AutoplayPolicy,
        Vec<(String, elaris_core::permissions::AutoplayPolicy)>,
    ),
    Shields(crate::shields::Policy),
    /// Clears this session's data, and no other's. Opens the session if it is not open.
    ClearBrowsingData(Option<i64>, elaris::engine_api::BrowsingData, ClearReply),
    /// Whether sites with no decision are blocked from this permission in this session.
    PermissionDefault(PermissionKind, bool),
    /// One site's decision for this session.
    Permission(String, PermissionKind, PermissionState),
    /// Replaces every site decision of this session.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    Permissions(elaris_core::permissions::PermissionStore),
}

/// An operation applied to a download on the engine thread.
#[derive(Debug, PartialEq)]
pub(crate) enum DownloadAction {
    Cancel,
    Pause,
    Resume,
    /// Opens the completed file at this path with the system's default handler.
    Open(std::path::PathBuf),
    /// Shows the completed file at this path in the system file manager.
    Reveal(std::path::PathBuf),
}

/// What one tab's view is asked to do.
#[derive(Debug, PartialEq)]
pub(crate) enum ViewCommand {
    Load(String),
    CheckSearchHost {
        input: String,
        request: u64,
    },
    Extension(elaris::ladybird::ExtensionCommand),
    ExtensionShortcut(String),
    PopupLayout([u32; 2]),
    Reload,
    ReloadBypassingCache,
    /// Opens the page's highlighted source in a new tab.
    ViewSource,
    SetZoom(u16),
    TraverseToStep(i32),
    NavigationItems {
        direction: i32,
        request: u64,
    },
    StopLoading,
    /// Moves through the session history: -1 goes back, 1 forward.
    Traverse(i32),
    /// The viewport in device pixels and the display scale it is laid out at.
    Resize {
        width: i32,
        height: i32,
        scale: f64,
    },
    ScreenOrigin([i32; 2]),
    Mouse(MouseEvent),
    Pinch(elaris::engine_api::PinchEvent),
    Key(KeyEvent),
    Edit(elaris::engine_api::Edit),
    /// One stage of a file drag from another app over the page, at a point in device pixels.
    FileDrag {
        stage: elaris::engine_api::FileDragStage,
        point: [i32; 2],
        modifiers: i32,
        paths: Vec<std::path::PathBuf>,
    },
    /// Grants the page's pointer lock once the host holds the pointer, or refuses it.
    AnswerPointerLock(bool),
    /// Releases the pointer lock the page holds.
    ReleasePointerLock,
    LoadPrepared {
        source: TabId,
        request: u64,
    },
    DiscardPrepared(u64),
    OpenContext {
        request: u64,
        new_tab: bool,
    },
    /// Keeps the link a page menu was opened on as a prepared navigation under its request, so
    /// another view can load it with `LoadPrepared`, as a middle click's would.
    PrepareContext(u64),
    /// Opens the link a page menu was opened on in Peek, as a Shift click on it would.
    PeekContext(u64),
    /// Asks for the image a page menu was opened on, to copy it.
    CopyContextImage(u64),
    MediaAction(MediaAction),
    Playback(elaris::engine_api::PlaybackAction),
    /// Clicks an item an extension added to the page menu.
    ExtensionMenuItem(u64),
    /// Mutes or unmutes the whole page, as the tab's speaker button does.
    SetMuted(bool),
    /// The page text selection colour, as `0xAARRGGBB`, on light and dark pages.
    SelectionColors {
        light: u32,
        dark: u32,
    },
    /// Searches the page asynchronously and highlights every result.
    Find {
        query: String,
        request_id: u64,
    },
    /// Selects the next highlighted match and reports the resulting position.
    FindNext {
        request_id: u64,
    },
    /// Selects the previous highlighted match and reports the resulting position.
    FindPrevious {
        request_id: u64,
    },
    /// Clears Ladybird's active match and highlights.
    FindEnd,
    ExitWebFullscreen,
    /// Starts or stops reporting the page's accessibility tree; starting asks for it whole.
    SetAccessibility(bool),
    /// Asks the page to `"press"`, `"focus"` or `"scroll_into_view"` an accessibility node.
    AccessibilityAction {
        node: i64,
        action: &'static str,
    },
    /// Sets a range input's value.
    AccessibilitySetValue {
        node: i64,
        value: f64,
    },
    AccessibilitySetText {
        node: i64,
        text: String,
        replace_selection: bool,
    },
    /// Sets the caret or selection in a text node, in character offsets.
    AccessibilitySelect {
        node: i64,
        start: i32,
        end: i32,
    },
    ReplyToExternalUrl {
        request_id: u64,
        open: bool,
    },
    ReplyToPasskey {
        request_id: u64,
        answer: elaris::engine_api::PasskeyAnswer,
    },
    /// Answers a permission prompt. A lasting `answer` is saved once the page has taken the reply.
    ReplyToPermission {
        request_id: u64,
        choice: Option<bool>,
        #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
        answer: Option<crate::profiles::PermissionAnswer>,
    },
    /// Allows a permission only while its site is in use; nothing is saved.
    AllowPermissionWhileVisiting {
        request_id: u64,
    },
    ReplyToDownload {
        request_id: u64,
        destination: Option<std::path::PathBuf>,
    },
    ReplyToDialog {
        request_id: u64,
        response: Option<String>,
    },
    ReplyToAuthentication {
        request_id: u64,
        credentials: Option<elaris::engine_api::AuthenticationCredentials>,
    },
    /// Asks to put the hidden tab to sleep; the engine answers with [`super::TabUpdate::Slept`]. A forced
    /// request sleeps the tab even when Ladybird would keep it loaded, say while it plays audio.
    Sleep {
        memory_pressure: bool,
        force: bool,
    },
    /// Wakes a sleeping tab in its new view: the history it had, or the page loaded afresh.
    Restore(String),
    /// Translates the page into `language`, or downloads what that needs; an empty language shows
    /// the page as it was.
    Translate {
        language: String,
        download: bool,
    },
    /// Saves a PNG of the visible page, or the whole page, to the download directory.
    Screenshot {
        full: bool,
    },
    /// Reads the current webpage selection without blocking the UI thread.
    SelectedText {
        request_id: u64,
    },
    DevTools(u64, elaris::engine_api::devtools::Command),
    RequestReader(u64),
    CancelReader,
    RecheckElement {
        request_id: u64,
        depth: u8,
    },
    PreviewElement {
        request_id: u64,
        point: Option<[i32; 2]>,
        depth: Option<u8>,
        /// Classes of the element at `depth`, as a bit mask, whose other elements to outline too.
        classes: u32,
    },
    PickElement {
        request_id: u64,
        point: [i32; 2],
    },
    ReplyToPicker {
        request_id: u64,
        response: Option<Vec<u8>>,
    },
    Focus(bool),
    /// Whether the view is on screen; hidden ones stop painting.
    Visible(bool),
    /// Whether the Compositor shows the view's frames itself, in a layer under the window's UI
    /// (`Surface::hosts_layer`), rather than handing them to the engine to show.
    HostLayer(bool),
}

impl ViewCommand {
    pub(crate) fn invalidates_move_preflight(&self, awaiting_close: bool) -> bool {
        use elaris::engine_api::MouseKind;
        use elaris::engine_api::devtools::Command::{Attribute, Evaluate, Text};

        match self {
            // Answering the unload prompt itself must still let the move finish.
            Self::ReplyToDialog { .. } => !awaiting_close,
            Self::Mouse(event) => {
                event.buttons != 0
                    || matches!(
                        event.kind,
                        MouseKind::Down | MouseKind::Up | MouseKind::Wheel
                    )
            }
            Self::Key(_)
            | Self::Edit(_)
            | Self::ExtensionShortcut(_)
            | Self::ExtensionMenuItem(_)
            | Self::Extension(elaris::ladybird::ExtensionCommand::Click(_))
            | Self::DevTools(_, Evaluate { .. } | Text { .. } | Attribute { .. })
            | Self::Pinch(_)
            | Self::FileDrag { .. }
            | Self::AccessibilityAction { .. }
            | Self::AccessibilitySetValue { .. }
            | Self::AccessibilitySetText { .. }
            | Self::AccessibilitySelect { .. }
            | Self::ReplyToPicker { .. } => true,
            _ => false,
        }
    }

    pub(crate) fn invalidates_preview(&self) -> bool {
        matches!(
            self,
            Self::Load(_)
                | Self::LoadPrepared { .. }
                | Self::ReloadBypassingCache
                | Self::TraverseToStep(_)
                | Self::Reload
                | Self::Restore(_)
                | Self::Traverse(_)
                | Self::OpenContext { new_tab: false, .. }
        )
    }
}
