// SPDX-License-Identifier: GPL-3.0-only

//! The DRM device the Wayland compositor presents on, as it names it in its default dmabuf
//! feedback (`UI/Qt/WaylandGpu.cpp` in Ladybird). Ladybird's Compositor paints there too, so the
//! desktop's compositor can show its frames without a copy from another GPU, and a hybrid laptop's
//! other GPU can sleep.

use std::fs::File;
use std::os::unix::fs::FileExt;

use wayland_client::globals::GlobalListContents;
#[cfg(feature = "ladybird-bridge")]
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{
    self, ZwpLinuxDmabufFeedbackV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;

/// The compositor's main device and the layouts it accepts for Ladybird's page frames.
pub(crate) struct Presentation {
    pub(crate) device: u64,
    pub(crate) modifiers: Vec<u64>,
}

/// Query default feedback on a separate connection. A handed-off socket cannot be opened twice.
#[cfg(feature = "ladybird-bridge")]
pub(crate) fn presentation() -> Option<&'static Presentation> {
    static PRESENTATION: std::sync::OnceLock<Option<Presentation>> = std::sync::OnceLock::new();
    PRESENTATION.get_or_init(query_presentation).as_ref()
}

#[cfg(feature = "ladybird-bridge")]
fn query_presentation() -> Option<Presentation> {
    if std::env::var_os("WAYLAND_SOCKET").is_some() {
        return None;
    }
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Query>(&conn).ok()?;
    let dmabuf = globals
        .bind::<ZwpLinuxDmabufV1, _, _>(&queue.handle(), 4..=4, ())
        .ok()?;
    let feedback = dmabuf.get_default_feedback(&queue.handle(), ());
    let mut query = Query::default();
    // The compositor sends the whole feedback as soon as it is asked for.
    queue.roundtrip(&mut query).ok()?;
    feedback.destroy();
    dmabuf.destroy();
    let _ = conn.flush();
    query.presentation()
}

// The native page surface, like Ladybird's Qt viewer, imports these buffers as opaque.
pub(super) const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
const IMPLICIT_MODIFIER: u64 = (1 << 56) - 1;

pub(super) fn import_modifier(modifier: u64, advertised: &[u64]) -> u64 {
    if modifier == 0 && !advertised.contains(&0) && advertised.contains(&IMPLICIT_MODIFIER) {
        return IMPLICIT_MODIFIER;
    }
    modifier
}

const ENTRY_SIZE: usize = 16;
const MAX_TABLE_BYTES: usize = ENTRY_SIZE * ((u16::MAX as usize) + 1);

#[derive(Default)]
struct Query {
    main_device: Option<u64>,
    table: Vec<u8>,
    tranche_device: Option<u64>,
    tranche_modifiers: Vec<u64>,
    modifiers: Vec<u64>,
    done: bool,
}

impl Query {
    fn presentation(self) -> Option<Presentation> {
        self.done.then_some(Presentation {
            device: self.main_device?,
            modifiers: self.modifiers,
        })
    }

    fn finish_tranche(&mut self) {
        if self.tranche_device.is_some() && self.tranche_device == self.main_device {
            self.modifiers.append(&mut self.tranche_modifiers);
        }
        self.tranche_device = None;
        self.tranche_modifiers.clear();
    }

    fn finish(&mut self) {
        self.modifiers.sort_unstable();
        self.modifiers.dedup();
        self.done = true;
    }
}

fn device_id(bytes: Vec<u8>) -> Option<u64> {
    bytes.try_into().ok().map(u64::from_ne_bytes)
}

fn page_modifiers(table: &[u8], indices: &[u8]) -> impl Iterator<Item = u64> {
    indices.as_chunks::<2>().0.iter().filter_map(move |index| {
        let offset = usize::from(u16::from_ne_bytes(*index)) * ENTRY_SIZE;
        let row = table.get(offset..offset + ENTRY_SIZE)?;
        let format = u32::from_ne_bytes(row[..4].try_into().ok()?);
        let modifier = u64::from_ne_bytes(row[8..].try_into().ok()?);
        (format == XRGB8888).then_some(modifier)
    })
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for Query {
    fn event(
        query: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_linux_dmabuf_feedback_v1::Event;
        match event {
            Event::FormatTable { fd, size } => {
                let size = size as usize;
                query.table.clear();
                if size <= MAX_TABLE_BYTES && size & (ENTRY_SIZE - 1) == 0 {
                    query.table.resize(size, 0);
                    if File::from(fd).read_exact_at(&mut query.table, 0).is_err() {
                        query.table.clear();
                    }
                }
            }
            Event::MainDevice { device } => {
                query.main_device = device_id(device);
                query.modifiers.clear();
                query.done = false;
            }
            Event::TrancheTargetDevice { device } => {
                query.tranche_device = device_id(device);
            }
            Event::TrancheFormats { indices } => {
                query
                    .tranche_modifiers
                    .extend(page_modifiers(&query.table, &indices));
            }
            Event::TrancheDone => query.finish_tranche(),
            Event::Done => query.finish(),
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxDmabufV1, ()> for Query {
    fn event(
        _: &mut Self,
        _: &ZwpLinuxDmabufV1,
        _: <ZwpLinuxDmabufV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Query {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_valid_xrgb_layouts() {
        let entry = |format: u32, modifier: u64| {
            [
                format.to_ne_bytes().as_slice(),
                &[0; 4],
                &modifier.to_ne_bytes(),
            ]
            .concat()
        };
        let table = [
            entry(XRGB8888, 0),
            entry(u32::from_le_bytes(*b"AR24"), 8),
            entry(XRGB8888, 9),
        ]
        .concat();
        let indices = [2_u16, 0, 1, 3, u16::MAX].map(u16::to_ne_bytes).concat();
        assert_eq!(page_modifiers(&table, &indices).collect::<Vec<_>>(), [9, 0]);
    }

    #[test]
    fn implicit_import_does_not_relabel_tiled_buffers() {
        assert_eq!(import_modifier(0, &[IMPLICIT_MODIFIER]), IMPLICIT_MODIFIER);
        assert_eq!(import_modifier(0, &[0, IMPLICIT_MODIFIER]), 0);
        assert_eq!(import_modifier(0, &[]), 0);
        assert_eq!(import_modifier(9, &[IMPLICIT_MODIFIER]), 9);
    }

    #[test]
    fn keeps_only_main_device_tranches_after_done() {
        let mut query = Query {
            main_device: Some(1),
            ..Query::default()
        };
        query.tranche_device = Some(2);
        query.tranche_modifiers = vec![7];
        query.finish_tranche();
        query.tranche_device = Some(1);
        query.tranche_modifiers = vec![9, 0, 9];
        query.finish_tranche();
        query.finish();
        let presentation = query.presentation().unwrap();
        assert_eq!(presentation.device, 1);
        assert_eq!(presentation.modifiers, [0, 9]);
        assert!(
            Query {
                main_device: Some(1),
                ..Query::default()
            }
            .presentation()
            .is_none()
        );
    }
}
