//! Error-scope checks for the primary (uber) shader and pipeline.
//!
//! Devices answer synchronously inside `Renderer::try_new`, so a rejected last-resort shader
//! returns `ShaderError` immediately and drives the adapter fallback chain
//! (`elaris_ui_gpu::fallback::Failure::ShaderRejected`).

/// Why creating the last-resort uber shader or pipeline failed, separating transient out-of-memory
/// pressure from a driver/validation rejection so the adapter fallback chain knows whether to move
/// on to another adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShaderErrorKind {
    /// Validation or internal driver error compiling the shader or linking the pipeline.
    Rejected,
    /// Transient out-of-memory error (`wgpu::Error::OutOfMemory`).
    OutOfMemory,
}

impl From<ShaderErrorKind> for elaris_ui_gpu::fallback::Failure {
    fn from(kind: ShaderErrorKind) -> Self {
        match kind {
            ShaderErrorKind::Rejected => Self::ShaderRejected,
            ShaderErrorKind::OutOfMemory => Self::OutOfMemory,
        }
    }
}

/// Structured failure from building the renderer's last-resort shader or pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShaderError {
    pub kind: ShaderErrorKind,
    pub message: String,
}

impl std::fmt::Display for ShaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<ShaderError> for String {
    fn from(error: ShaderError) -> Self {
        error.message
    }
}

/// Classifies the first captured wgpu error scope result, prioritizing out-of-memory over
/// internal or validation shader rejections.
pub(crate) fn classify_scope_error(
    memory: Option<wgpu::Error>,
    internal: Option<wgpu::Error>,
    validation: Option<wgpu::Error>,
) -> Option<ShaderError> {
    if let Some(error) = memory {
        return Some(ShaderError {
            kind: ShaderErrorKind::OutOfMemory,
            message: format!("the GPU ran out of memory building Rune's shader: {error}"),
        });
    }
    if let Some(error) = internal.or(validation) {
        let kind = match error {
            wgpu::Error::OutOfMemory { .. } => ShaderErrorKind::OutOfMemory,
            wgpu::Error::Internal { .. } | wgpu::Error::Validation { .. } => {
                ShaderErrorKind::Rejected
            }
        };
        return Some(ShaderError {
            kind,
            message: format!("the GPU rejected Rune's shader: {error}"),
        });
    }
    None
}

/// Runs `build` inside synchronous error scopes (validation, out-of-memory, internal) on the
/// device, returning `Err(ShaderError)` if the device rejects the shader or pipeline.
pub(super) fn checked_sync<T>(
    device: &wgpu::Device,
    build: impl FnOnce() -> T,
) -> Result<T, ShaderError> {
    let (built, errors) = elaris_ui_gpu::health::with_error_scopes(device, build);
    match classify_scope_error(errors.memory, errors.internal, errors.validation) {
        None => Ok(built),
        Some(error) => Err(error),
    }
}

#[cfg(test)]
pub(super) const INVALID_WGSL: &str =
    "@vertex fn vs() -> @builtin(position) vec4<f32> { return missing_symbol; }";

#[cfg(test)]
std::thread_local! {
    static REFUSE_CLASSIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REFUSE_WINDFOIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn refuse_classic() -> bool {
    REFUSE_CLASSIC.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn refuse_windfoil() -> bool {
    REFUSE_WINDFOIL.with(std::cell::Cell::get)
}

/// Tests: makes Classic uber shader creation compile invalid WGSL inside the error scope, so a
/// real GPU rejects it instead of compiling the built-in shader.
#[cfg(test)]
pub(crate) fn with_classic_shader_refused<R>(refuse: bool, f: impl FnOnce() -> R) -> R {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            REFUSE_CLASSIC.with(|c| c.set(self.0));
        }
    }
    let _guard = Guard(REFUSE_CLASSIC.with(|c| c.replace(refuse)));
    f()
}

/// Tests: forces both Windfoil and Classic uber shader creation to fail so `Renderer::try_new`
/// exercises the full fallback-to-Classic and Classic-rejection path on any platform.
#[cfg(test)]
pub(crate) fn with_uber_shaders_refused<R>(refuse: bool, f: impl FnOnce() -> R) -> R {
    struct Guard(bool, bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            REFUSE_WINDFOIL.with(|c| c.set(self.0));
            REFUSE_CLASSIC.with(|c| c.set(self.1));
        }
    }
    let prev_windfoil = REFUSE_WINDFOIL.with(|c| c.replace(refuse));
    let prev_classic = REFUSE_CLASSIC.with(|c| c.replace(refuse));
    let _guard = Guard(prev_windfoil, prev_classic);
    f()
}

#[cfg(test)]
#[path = "shader_check_tests.rs"]
mod tests;
