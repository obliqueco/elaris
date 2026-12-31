//! Platform-neutral file handles returned by [`Tx::pick_file`](crate::Tx::pick_file),
//! [`Tx::pick_files`](crate::Tx::pick_files) and [`Tx::pick_save_file`](crate::Tx::pick_save_file).

use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Backend for a platform- or host-supplied [`FileHandle`] that has no local filesystem path.
pub trait FileHandleProvider: Send + Sync {
    /// Opens a fresh stream positioned at the start of the file.
    fn reader(&self) -> io::Result<Box<dyn Read + Send>>;

    /// Opens a fresh stream that replaces the file's contents (truncating write, `"wt"`).
    /// Read-only providers inherit the default `Unsupported` error.
    fn writer(&self) -> io::Result<Box<dyn Write + Send>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "this file handle is read-only"))
    }

    /// The file's MIME type when known (for example `"image/png"`), or `None` when unknown.
    fn mime(&self) -> Option<&str> {
        None
    }

    /// The file's size in bytes when known without reading, or `None` when unknown.
    fn size(&self) -> Option<u64> {
        None
    }
}

/// A platform-neutral handle to a file chosen through [`Tx::pick_file`](crate::Tx::pick_file),
/// [`Tx::pick_files`](crate::Tx::pick_files), [`Tx::pick_save_file`](crate::Tx::pick_save_file),
/// or [`FileDialogs::pick_file`](crate::FileDialogs::pick_file) /
/// [`FileDialogs::pick_files`](crate::FileDialogs::pick_files) /
/// [`FileDialogs::pick_save_file`](crate::FileDialogs::pick_save_file).
///
/// Desktop hosts and headless path fixtures return path-backed handles whose [`path`](Self::path)
/// is `Some`. Document providers
/// pickers (`<input type="file">`, File System Access handles) return handles whose
/// [`path`](Self::path) is `None` without copying into app cache.
///
/// Handles are cheaply [`Clone`]able, [`Send`] + [`Sync`], and scoped to the current session/task
/// (not persisted across launches). Run blocking I/O ([`reader`](Self::reader),
/// [`writer`](Self::writer), [`read_bytes`](Self::read_bytes), [`write_bytes`](Self::write_bytes))
/// on a worker thread ([`Latest`](crate::Latest) or [`task::spawn`](crate::task::spawn)), never
/// on the UI thread. Async [`read`](Self::read) and [`write`](Self::write) work on every target,
/// including browsers without JSPI.
#[derive(Clone)]
pub struct FileHandle(Arc<Inner>);

struct Inner {
    name: String,
    mime: Option<String>,
    size: Option<u64>,
    backend: Backend,
}

#[derive(Clone)]
enum Backend {
    Path(PathBuf),
    Memory(Arc<Mutex<Vec<u8>>>),
    Provider(Arc<dyn FileHandleProvider>),
}

impl FileHandle {
    /// Creates a path-backed handle for a local filesystem path.
    ///
    /// `name()` returns the path's final component (lossy UTF-8), falling back to the path's
    /// display string when it has no file name component.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self(Arc::new(Inner { name, mime: None, size: None, backend: Backend::Path(path) }))
    }

    /// Creates an in-memory handle with no filesystem path, for tests and headless fixtures.
    /// Clones share the same underlying buffer, so writing through one clone is visible to reads
    /// from another.
    pub fn from_bytes(name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self(Arc::new(Inner {
            name: name.into(),
            mime: None,
            size: None,
            backend: Backend::Memory(Arc::new(Mutex::new(bytes.into()))),
        }))
    }

    /// Creates a handle backed by a custom [`FileHandleProvider`].
    pub fn from_provider(name: impl Into<String>, provider: impl FileHandleProvider + 'static) -> Self {
        Self(Arc::new(Inner {
            name: name.into(),
            mime: None,
            size: None,
            backend: Backend::Provider(Arc::new(provider)),
        }))
    }

    /// Returns a handle sharing the same backing file with its MIME type set to `mime`
    /// (or cleared to `None` when `mime` is empty).
    pub fn with_mime(self, mime: impl Into<String>) -> Self {
        let mime = mime.into();
        let mime = (!mime.is_empty()).then_some(mime);
        Self(Arc::new(Inner {
            name: self.0.name.clone(),
            mime,
            size: self.0.size,
            backend: self.0.backend.clone(),
        }))
    }

    /// The file's display name (for example `"export.csv"`), without any directory prefix when
    /// known.
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The file's extension from [`name`](Self::name) (without a leading `.`), or `None` when
    /// the name has no extension.
    pub fn extension(&self) -> Option<&str> {
        Path::new(&self.0.name).extension().and_then(|e| e.to_str())
    }

    /// The file's MIME type when known (for example `"image/png"`), or `None` when unknown.
    ///
    /// On web, populated from the browser `File.type` when non-empty. Custom providers report
    /// [`FileHandleProvider::mime`]. Path-backed and in-memory handles return `None` unless
    /// annotated with [`with_mime`](Self::with_mime).
    pub fn mime(&self) -> Option<&str> {
        self.0.mime.as_deref().filter(|m| !m.is_empty()).or_else(|| match &self.0.backend {
            Backend::Provider(provider) => provider.mime().filter(|m| !m.is_empty()),
            _ => None,
        })
    }

    /// The file's size in bytes when known, or `None` when unavailable.
    ///
    /// Browser handles return `File.size`, in-memory handles return the current buffer length,
    /// custom providers return [`FileHandleProvider::size`], and desktop path-backed handles
    /// query filesystem metadata.
    pub fn size(&self) -> Option<u64> {
        if let Some(size) = self.0.size {
            return Some(size);
        }
        match &self.0.backend {
            Backend::Memory(buf) => Some(buf.lock().unwrap_or_else(|e| e.into_inner()).len() as u64),
            Backend::Provider(provider) => provider.size(),
            Backend::Path(path) => {
                std::fs::metadata(path).ok().map(|m| m.len())
            }
        }
    }

    /// The local filesystem path when this handle is path-backed (desktop hosts, headless path
    /// fixtures), or `None` for document-provider, browser, and in-memory handles.
    pub fn path(&self) -> Option<&Path> {
        match &self.0.backend {
            Backend::Path(path) => Some(path.as_path()),
            Backend::Memory(_) | Backend::Provider(_) => None,
        }
    }

    /// Opens a fresh blocking stream for reading from byte 0. Run on a worker thread
    /// ([`Latest`](crate::Latest) or [`task::spawn`](crate::task::spawn)), never on the UI thread.
    pub fn reader(&self) -> io::Result<Box<dyn Read + Send>> {
        match &self.0.backend {
            Backend::Path(path) => {
                Ok(Box::new(std::fs::File::open(path)?))
            }
            Backend::Memory(buf) => {
                let bytes = buf.lock().unwrap_or_else(|e| e.into_inner()).clone();
                Ok(Box::new(io::Cursor::new(bytes)))
            }
            Backend::Provider(provider) => provider.reader(),
        }
    }

    /// Opens a fresh blocking stream that replaces the file's contents (truncating write,
    /// matching `std::fs::File::create` and
    /// `FileSystemFileHandle.createWritable()`). Run on a worker thread, never on the UI thread.
    pub fn writer(&self) -> io::Result<Box<dyn Write + Send>> {
        match &self.0.backend {
            Backend::Path(path) => {
                Ok(Box::new(std::fs::File::create(path)?))
            }
            Backend::Memory(buf) => {
                buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
                Ok(Box::new(MemoryWriter(Arc::clone(buf))))
            }
            Backend::Provider(provider) => provider.writer(),
        }
    }

    /// Reads the entire file into memory, blocking the calling worker thread.
    pub fn read_bytes(&self) -> io::Result<Vec<u8>> {
        match &self.0.backend {
            Backend::Path(path) => {
                std::fs::read(path)
            }
            Backend::Memory(buf) => Ok(buf.lock().unwrap_or_else(|e| e.into_inner()).clone()),
            Backend::Provider(provider) => {
                let mut r = provider.reader()?;
                let mut out = Vec::new();
                r.read_to_end(&mut out)?;
                Ok(out)
            }
        }
    }

    /// Replaces the file's entire contents with `bytes`, blocking the calling worker thread.
    pub fn write_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        match &self.0.backend {
            Backend::Path(path) => {
                std::fs::write(path, bytes)
            }
            Backend::Memory(buf) => {
                let mut guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                guard.clear();
                guard.extend_from_slice(bytes);
                Ok(())
            }
            Backend::Provider(provider) => {
                let mut w = provider.writer()?;
                w.write_all(bytes)?;
                w.flush()
            }
        }
    }

    /// Asynchronously reads the entire file into memory.
    ///
    /// On native targets this runs on Rune's background task pool so it does not block the caller's
    /// thread or UI event loop.
    pub async fn read(&self) -> io::Result<Vec<u8>> {
        let handle = self.clone();
        spawn_io(move || handle.read_bytes()).await
    }

    /// Asynchronously replaces the file's entire contents with `bytes`.
    ///
    /// On native targets this runs on Rune's background task pool.
    pub async fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let handle = self.clone();
        let owned = bytes.to_vec();
        spawn_io(move || handle.write_bytes(&owned)).await
    }
}

impl fmt::Debug for FileHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("FileHandle");
        s.field("name", &self.0.name);
        if let Some(mime) = self.mime() {
            s.field("mime", &mime);
        }
        if let Some(size) = self.0.size {
            s.field("size", &size);
        }
        if let Some(path) = self.path() {
            s.field("path", &path);
        }
        s.finish()
    }
}

const _: fn() = || {
    fn assert_send_sync_clone<T: Send + Sync + Clone>() {}
    assert_send_sync_clone::<FileHandle>();
};

struct MemoryWriter(Arc<Mutex<Vec<u8>>>);

impl Write for MemoryWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn spawn_io<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> Oneshot<io::Result<T>> {
    use std::task::Waker;
    #[allow(clippy::type_complexity)]
    let state: Arc<Mutex<(Option<io::Result<T>>, Option<Waker>)>> = Arc::new(Mutex::new((None, None)));
    let writer = Arc::clone(&state);
    if let Err(err) = elaris_ui_core::task::spawn("rune-file-handle", move || {
        let res = work();
        let waker = {
            let mut guard = writer.lock().unwrap_or_else(|e| e.into_inner());
            guard.0 = Some(res);
            guard.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }) {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.0 = Some(Err(err));
    }
    Oneshot(state)
}

struct Oneshot<T>(Arc<Mutex<(Option<T>, Option<std::task::Waker>)>>);

impl<T> std::future::Future for Oneshot<T> {
    type Output = T;

    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(val) = guard.0.take() {
            std::task::Poll::Ready(val)
        } else {
            guard.1 = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

