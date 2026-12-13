//! Built with `--features profiler`: every hang or late frame is appended to
//! `target/harbor-profile/hangs.jsonl` with the source locations that caused it,
//! and frame statistics are rewritten to `target/harbor-profile/frames.json`.

use gpui::{
    AnyWindowHandle, App, AppContext, Window,
    profiler::hang::{HangMonitorConfig, SerializedHangIncident},
};
use hdrhistogram::Histogram;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

const OUTPUT_DIRECTORY: &str = "target/harbor-profile";
const HANG_THRESHOLD: Duration = Duration::from_millis(50);
const FRAME_BUDGET: Duration = Duration::from_millis(16);
const HANG_POLL_INTERVAL: Duration = Duration::from_secs(1);
const SUMMARY_INTERVAL: Duration = Duration::from_secs(5);
const MAX_CONTRIBUTORS: usize = 8;

pub fn start(window: AnyWindowHandle, cx: &mut App) {
    let directory = PathBuf::from(OUTPUT_DIRECTORY);
    if let Err(error) = fs::create_dir_all(&directory) {
        tracing::warn!(%error, "failed to create the profile directory");
        return;
    }
    start_hang_log(directory.join("hangs.jsonl"), cx);
    start_frame_summary(window, directory.join("frames.json"), cx);
    tracing::warn!(directory = OUTPUT_DIRECTORY, "profiling enabled");
}

fn start_hang_log(path: PathBuf, cx: &mut App) {
    let mut file = match fs::File::create(&path) {
        Ok(file) => file,
        Err(error) => {
            tracing::warn!(%error, "failed to create the hang log");
            return;
        }
    };
    let startup = Instant::now();
    let config = HangMonitorConfig {
        threshold: HANG_THRESHOLD,
        frame_budget: FRAME_BUDGET,
        interval: HANG_POLL_INTERVAL,
    };
    let result = cx.start_hang_monitor(config, move |poll| {
        for incident in &poll.incidents {
            let incident = SerializedHangIncident::convert(
                startup,
                incident,
                MAX_CONTRIBUTORS,
                poll.first_present_at,
            );
            let written = serde_json::to_string(&incident)
                .map_err(std::io::Error::other)
                .and_then(|line| writeln!(file, "{line}"));
            if let Err(error) = written {
                tracing::warn!(%error, "failed to write a hang incident");
            }
        }
    });
    if let Err(error) = result {
        tracing::warn!(%error, "failed to start the hang monitor");
    }
}

fn start_frame_summary(window: AnyWindowHandle, path: PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(SUMMARY_INTERVAL).await;
            let Ok(summary) = cx.update_window(window, |_, window, _| frame_summary(window)) else {
                break;
            };
            let path = path.clone();
            let written = cx
                .background_spawn(async move {
                    let text =
                        serde_json::to_string_pretty(&summary).map_err(std::io::Error::other)?;
                    fs::write(path, text)
                })
                .await;
            if let Err(error) = written {
                tracing::warn!(%error, "failed to write the frame summary");
            }
        }
    })
    .detach();
}

fn frame_summary(window: &Window) -> Value {
    let frames = window.frame_duration_snapshot();
    let input = window.input_latency_snapshot();
    let by_refresh_interval = frames
        .by_refresh_interval
        .iter()
        .map(|interval| {
            json!({
                "refresh_interval_ms": interval.refresh_interval.map(|duration| duration.as_secs_f64() * 1000.),
                "frames_drawn": interval.frames_drawn,
                "frames_on_time": interval.frames_on_time,
                "frames_late": interval.frames_late,
                "missed_refreshes": interval.missed_refreshes,
                "input_frames_on_time": interval.input_frames_on_time,
                "input_frames_late": interval.input_frames_late,
                "work_ms": percentiles(&interval.work),
                "input_work_ms": percentiles(&interval.input_work),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "draw_ms": percentiles(&frames.draw_duration_histogram),
        "dirty_to_present_ms": percentiles(&frames.dirty_to_present_histogram),
        "animating_present_interval_ms": percentiles(&frames.present_interval_histogram),
        "input_latency_ms": percentiles(&input.latency_histogram),
        "input_events_per_frame": percentiles_raw(&input.events_per_frame_histogram),
        "by_refresh_interval": by_refresh_interval,
    })
}

fn percentiles(histogram: &Histogram<u64>) -> Value {
    let milliseconds = |nanoseconds: u64| nanoseconds as f64 / 1_000_000.;
    json!({
        "count": histogram.len(),
        "p50": milliseconds(histogram.value_at_quantile(0.5)),
        "p90": milliseconds(histogram.value_at_quantile(0.9)),
        "p99": milliseconds(histogram.value_at_quantile(0.99)),
        "max": milliseconds(histogram.max()),
    })
}

fn percentiles_raw(histogram: &Histogram<u64>) -> Value {
    json!({
        "count": histogram.len(),
        "p50": histogram.value_at_quantile(0.5),
        "p99": histogram.value_at_quantile(0.99),
        "max": histogram.max(),
    })
}
