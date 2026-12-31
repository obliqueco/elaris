//! Circuit breakers for the pipelines a renderer builds the first time a frame needs them: an
//! isolated layer's (its `Rgba16Float` target's and the composites), `Blend::PlusLighter`'s, and
//! the layer blur's. A pipeline the device refused poisons the command encoder that sets it,
//! and with it the whole frame, so each is built inside error scopes and used only once the
//! device has taken it. One it refused is dropped and not built again, and frames draw without
//! it: an isolated group straight into its parent, a dissolve as source-over, a blur unblurred.
//!
//! The device answers at once.

use crate::machine::Effects;
use super::{Blend, Renderer, layer_blur, layers::FORMAT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Feature {
    /// Isolated layers: the uber pipeline for their `Rgba16Float` targets and the composites.
    Isolation,
    /// `Blend::PlusLighter` layers' pipelines.
    PlusLighter,
    /// The layer blur's pipelines.
    LayerBlur,
}

#[derive(Default)]
pub(super) enum Health {
    /// Not built.
    #[default]
    Untried,
    /// The device took it.
    Working,
    /// The device refused it: dropped, and not built again for this shader.
    Broken,
}

pub(super) enum Event {
    /// A frame needs it.
    Wanted,
    /// It was built, with the error the device's scopes caught, or none.
    Built(Option<String>),
    /// The uber shader changed (`variant::Uber`); what was built from the old one goes.
    ShaderChanged,
}

#[derive(Debug, PartialEq)]
pub(super) enum Effect {
    /// Build it in error scopes and send `Built`.
    Build,
    /// Drop what was built.
    Drop,
    /// Say once that it can't draw here, and why.
    Report(String),
}

impl Health {
    pub(super) fn step(&mut self, event: Event) -> Effects<Effect> {
        match (&*self, event) {
            (Health::Untried, Event::Wanted) => Effects::one(Effect::Build),
            (Health::Untried, Event::Built(error)) => self.settle(error),
            (Health::Untried, Event::ShaderChanged) => Effects::none(),
            (_, Event::ShaderChanged) => {
                *self = Health::Untried;
                Effects::one(Effect::Drop)
            }
            _ => Effects::none(),
        }
    }

    fn settle(&mut self, error: Option<String>) -> Effects<Effect> {
        match error {
            None => { *self = Health::Working; Effects::none() }
            Some(why) => { *self = Health::Broken; Effects::two(Effect::Drop, Effect::Report(why)) }
        }
    }

    pub(super) fn working(&self) -> bool { matches!(self, Health::Working) }
}

/// The renderer's breakers, one per lazily built feature.
#[derive(Default)]
pub(super) struct Breakers {
    isolation: Health,
    plus_lighter: Health,
    layer_blur: Health,
    /// Tests: build this feature's pipelines broken, as a device that refuses them would.
    #[cfg(test)]
    pub refuse: Option<Feature>,
}

impl Breakers {
    pub(super) fn health(&self, feature: Feature) -> &Health {
        match feature {
            Feature::Isolation => &self.isolation,
            Feature::PlusLighter => &self.plus_lighter,
            Feature::LayerBlur => &self.layer_blur,
        }
    }

    fn step(&mut self, feature: Feature, event: Event) -> Effects<Effect> {
        let health = match feature {
            Feature::Isolation => &mut self.isolation,
            Feature::PlusLighter => &mut self.plus_lighter,
            Feature::LayerBlur => &mut self.layer_blur,
        };
        health.step(event)
    }
}

const FEATURES: [Feature; 3] = [Feature::Isolation, Feature::PlusLighter, Feature::LayerBlur];

impl Renderer {
    /// Builds and checks what `wanted` needs.
    pub(super) fn check_features(&mut self, device: &wgpu::Device, wanted: impl Fn(Feature) -> bool) {
        for feature in FEATURES {
            if wanted(feature) { self.run_breaker(device, feature, Event::Wanted); }
        }
    }

    /// The uber shader changed: the features built from it are built again, and checked again,
    /// when a frame next needs them.
    pub(super) fn shader_changed(&mut self, device: &wgpu::Device) {
        self.effect_warm.shader_changed();
        for feature in [Feature::Isolation, Feature::PlusLighter] { self.run_breaker(device, feature, Event::ShaderChanged); }
    }

    /// Steps `feature`'s breaker on `event` and carries out what it asks, until nothing is left.
    fn run_breaker(&mut self, device: &wgpu::Device, feature: Feature, event: Event) {
        let mut queue: std::collections::VecDeque<Effect> = self.breakers.step(feature, event).into_iter().collect();
        while let Some(effect) = queue.pop_front() {
            match effect {
                Effect::Build => {
                    let error = self.harvest_warmed_feature(device, feature)
                        .unwrap_or_else(|| {
                            checked(device, || self.build_feature(device, feature))
                        });
                    queue.extend(self.breakers.step(feature, Event::Built(error)));
                }
                Effect::Drop => self.drop_feature(feature),
                Effect::Report(why) => report(device, feature, &why),
            }
        }
    }

    fn build_feature(&mut self, device: &wgpu::Device, feature: Feature) {
        // `Rgba8Snorm` never allows `RENDER_ATTACHMENT`, so every pipeline fails validation
        // regardless of blend state or passthrough bytecode.
        #[cfg(test)]
        let format = if self.breakers.refuse == Some(feature) { wgpu::TextureFormat::Rgba8Snorm } else { FORMAT };
        #[cfg(not(test))]
        let format = FORMAT;
        match feature {
            Feature::Isolation => {
                if !self.extra.iter().any(|(f, _)| *f == FORMAT) {
                    let pipeline = Self::pipeline(device, &self.layout, &self.shader, format, self.vertex_entry, Blend::SourceOver);
                    self.extra.push((FORMAT, pipeline));
                }
                let formats: Vec<_> = [self.format].into_iter().chain(self.extra.iter().map(|(f, _)| *f)).collect();
                for format in formats { self.add_layer_format(device, format); }
            }
            Feature::PlusLighter => {
                let primary = Self::pipeline(device, &self.layout, &self.shader, format, self.vertex_entry, Blend::PlusLighter);
                let composite = if self.vertex_entry == "vs" {
                    primary.clone()
                } else {
                    Self::pipeline(device, &self.layout, &self.shader, format, "vs", Blend::PlusLighter)
                };
                self.layers.additive = Some((primary, composite));
            }
            Feature::LayerBlur => self.layers.blur = Some(layer_blur::Pipeline::new(device, format)),
        }
    }

    fn drop_feature(&mut self, feature: Feature) {
        match feature {
            Feature::Isolation => {
                self.extra.retain(|(f, _)| *f != FORMAT);
                let broken = matches!(self.breakers.isolation, Health::Broken);
                self.drop_layer_pipelines(broken);
            }
            Feature::PlusLighter => self.layers.additive = None,
            Feature::LayerBlur => self.drop_layer_blur(),
        }
    }
}

/// Runs `build` inside error scopes for validation, out-of-memory and internal errors, and
/// returns the error they caught, if any.
fn checked(device: &wgpu::Device, build: impl FnOnce()) -> Option<String> {
    let ((), errors) = elaris_ui_gpu::health::with_error_scopes(device, build);
    errors.internal.or(errors.memory).or(errors.validation).map(|e| e.to_string())
}

fn report(device: &wgpu::Device, feature: Feature, why: &str) {
    let fallback = match feature {
        Feature::Isolation => "isolated layers draw straight into their parent, without their opacity, blur, clip or turn",
        Feature::PlusLighter => "plus-lighter layers draw source-over",
        Feature::LayerBlur => "layers draw unblurred",
    };
    {
        let _ = device;
        eprintln!("rune: a pipeline the GPU refused ({why}); {fallback}");
    }
}

#[cfg(test)]
#[path = "breaker_tests.rs"]
mod tests;
