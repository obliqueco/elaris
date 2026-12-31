//! Startup, lifetime flags, and event-loop entry points on [`App`].

use super::*;

impl<S: 'static> App<S> {
    /// Build the first state with `f` instead of `AppSpec::init`, so it can capture what the
    /// host already made (a channel, a handle to its runtime). Scenes still apply on top.
    pub fn init(mut self, f: impl FnOnce() -> S + 'static) -> Self {
        self.init = Some(Box::new(f));
        self
    }

    /// Read Rune's flags from `argv` (without the program name) instead of the process's
    /// arguments. An app that owns its command line passes only what it means for Rune, often
    /// nothing.
    pub fn args(mut self, argv: impl IntoIterator<Item = String>) -> Self {
        self.argv = Some(argv.into_iter().collect());
        self
    }

    /// Start without a window; `AppHandle::open` or `activate` shows it. Implies `keep_running`.
    pub fn windowless(mut self) -> Self {
        self.open = false;
        self.keep_running = true;
        self
    }

    /// Closing the window, or a failed window creation, keeps the app and event loop running
    /// until `AppHandle::quit` or `Tx::quit` (for tray apps and apps that retry on `window_error`).
    pub fn keep_running(mut self) -> Self {
        self.keep_running = true;
        self
    }

    /// Closing the window also releases the GPU device and renderer (and destroys the window
    /// everywhere), so an app idling without a window holds no UI GPU memory. Reopening
    /// recreates them, which costs a device creation.
    pub fn release_gpu_when_closed(mut self) -> Self {
        self.release_gpu = true;
        self
    }

    /// Runs until the app quits. Agent-tooling arguments (`--snap`, `--tree`, ...) render
    /// headless instead: the window requests are ignored there, and updates apply each frame.
    /// Prints the error to stderr and exits 1 when the app can't start (no display, or the first
    /// window can't be created) or loses its display connection, or exits 2 when a headless
    /// tooling run (`--snap`, `--tree`, ...) fails; use [`App::try_run`] to
    /// receive the error instead of exiting. See `keep_running`.
    pub fn run(self) {
        crate::tooling::finish_start(self.try_run_start());
    }

    pub fn try_run(self) -> Result<(), String> {
        self.try_run_start().map_err(crate::tooling::StartError::message)
    }

    fn try_run_start(mut self) -> Result<(), crate::tooling::StartError> {
        // Windows' word dictionaries start loading now, on their own thread (`elaris_ui_text::segmenter`).
        #[cfg(all(target_os = "windows", not(feature = "segmenter-dictionaries")))]
        elaris_ui_text::segmenter::install();
        let args = match self.argv.take() {
            Some(argv) => Args::parse_from(argv),
            None => Args::parse(),
        };
        if args.headless() {
            #[cfg(any(feature = "tooling", debug_assertions))]
            {
                crate::render::discard_prewarm();
                crate::tooling::try_headless(self, args)
            }
            #[cfg(not(any(feature = "tooling", debug_assertions)))]
            Err(crate::tooling::StartError::Window(crate::tooling::WITHOUT_TOOLING.into()))
        } else {
            crate::window::run(self, args).map_err(crate::tooling::StartError::Window)
        }
    }
}

impl<S: 'static> App<S> {
    pub(crate) fn resolve_args(&mut self, inherited: Args) -> Args {
        self.argv.take().map_or(inherited, Args::parse_from)
    }

    pub(crate) fn into_parts(mut self, scene: Option<&str>) -> (AppSpec<S>, S, Arc<Shared<S>>, RuntimeConfig<S>) {
        let (state, scene_setup) = crate::with_scene_setup(|| {
            crate::tooling::perf_warn::launch::init(|| match self.init {
                Some(init) => crate::tooling::with_scene(&self.spec, init(), scene),
                None => crate::tooling::initial_state(&self.spec, scene),
            })
        });
        if !scene_setup.is_empty() {
            self.runtime.scene_setup = Some(scene_setup);
        }
        (self.spec, state, self.shared, self.runtime)
    }
}
