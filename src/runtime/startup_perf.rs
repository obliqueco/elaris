// SPDX-License-Identifier: GPL-3.0-only

//! Opt-in startup timing. Samples stay in memory until shutdown so measurement does not add
//! filesystem work to the startup path.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Clone)]
struct Sample {
    name: &'static str,
    start_ns: u128,
    duration_ns: Option<u128>,
}

#[derive(Default)]
struct Samples {
    names: HashSet<&'static str>,
    values: Vec<Sample>,
}

struct Recorder {
    started: Instant,
    output: Option<PathBuf>,
    samples: Mutex<Samples>,
}

static RECORDER: OnceLock<Option<Recorder>> = OnceLock::new();

fn recorder() -> Option<&'static Recorder> {
    RECORDER
        .get_or_init(|| {
            std::env::var_os("ELARIS_STARTUP_PERF")
                .filter(|value| value != "0")
                .map(|_| Recorder {
                    started: Instant::now(),
                    output: std::env::var_os("ELARIS_STARTUP_PERF_FILE").map(PathBuf::from),
                    samples: Mutex::default(),
                })
        })
        .as_ref()
}

/// Enables recording before application construction begins.
pub(crate) fn start() {
    mark_once("rust_main");
}

pub(crate) fn mark_once(name: &'static str) {
    let Some(recorder) = recorder() else {
        return;
    };
    let mut samples = recorder
        .samples
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if samples.names.insert(name) {
        samples.values.push(Sample {
            name,
            start_ns: recorder.started.elapsed().as_nanos(),
            duration_ns: None,
        });
    }
}

pub(crate) fn measure_once<T>(name: &'static str, action: impl FnOnce() -> T) -> T {
    let Some(recorder) = recorder() else {
        return action();
    };
    let started = Instant::now();
    let start_ns = recorder.started.elapsed().as_nanos();
    let sample = {
        let mut samples = recorder
            .samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        samples.names.insert(name)
    };
    let result = action();
    if sample {
        recorder
            .samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values
            .push(Sample {
                name,
                start_ns,
                duration_ns: Some(started.elapsed().as_nanos()),
            });
    }
    result
}

/// Writes the completed trace after the startup measurements are over.
pub(crate) fn write_report() {
    let Some(recorder) = recorder() else {
        return;
    };
    let samples = recorder
        .samples
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let values = samples.values.clone();
    drop(samples);

    let result = match &recorder.output {
        Some(path) => write_report_file(path, &values),
        None => {
            let stderr = std::io::stderr();
            write_samples(&mut stderr.lock(), &values)
        }
    };
    if let Err(error) = result {
        elaris_core::log::warn!("storage", "cannot write startup timings: {error}");
    }
}

fn write_report_file(path: &Path, samples: &[Sample]) -> std::io::Result<()> {
    let mut output = fs::File::create(path)?;
    write_samples(&mut output, samples)?;
    output.sync_all()
}

fn write_samples(output: &mut impl Write, samples: &[Sample]) -> std::io::Result<()> {
    writeln!(output, "event,start_ms,duration_ms")?;
    for sample in samples {
        let start_ms = sample.start_ns as f64 / 1_000_000.0;
        match sample.duration_ns {
            Some(duration_ns) => {
                let duration_ms = duration_ns as f64 / 1_000_000.0;
                writeln!(output, "{},{start_ms:.3},{duration_ms:.3}", sample.name)?;
            }
            None => {
                writeln!(output, "{},{start_ms:.3},", sample.name)?;
            }
        }
    }
    output.flush()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{Sample, write_report_file, write_samples};

    static NEXT_TEST_FILE: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn startup_report_writes_phase_marks_and_durations() {
        let samples = [
            Sample {
                name: "rust_main",
                start_ns: 1_250_000,
                duration_ns: None,
            },
            Sample {
                name: "configuration_load",
                start_ns: 2_000_000,
                duration_ns: Some(750_000),
            },
        ];
        let mut output = Vec::new();
        write_samples(&mut output, &samples).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "event,start_ms,duration_ms\nrust_main,1.250,\nconfiguration_load,2.000,0.750\n"
        );
    }

    #[test]
    fn startup_report_file_is_written_before_shutdown_returns() {
        let path = std::env::temp_dir().join(format!(
            "elaris-startup-perf-{}-{}.csv",
            std::process::id(),
            NEXT_TEST_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        write_report_file(
            &path,
            &[Sample {
                name: "first_ui_frame_drawn",
                start_ns: 8_000_000,
                duration_ns: None,
            }],
        )
        .unwrap();

        let report = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_file(path);
        assert_eq!(
            report,
            "event,start_ms,duration_ms\nfirst_ui_frame_drawn,8.000,\n"
        );
    }
}
