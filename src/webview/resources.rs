//! What the browser's processes cost, and pictures of tabs.

use std::collections::HashMap;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CapturePreviewCompletedHandler, GetProcessExtendedInfosCompletedHandler};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_core::{Interface, BOOL};
use wry::WebViewExtWindows;

use super::ChildWebView;

/// One engine process and the main frames it draws.
#[derive(Debug, Clone)]
pub struct EngineProcess {
    pub pid: u32,
    pub kind: &'static str,
    pub main_frames: Vec<u32>,
}

/// Private memory in MB and processor time used so far, in milliseconds.
pub fn process_cost(pid: u32) -> Option<(f32, u64)> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = std::mem::size_of_val(&memory) as u32;
        let known = K32GetProcessMemoryInfo(
            process,
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        );
        let mut t = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut t;
        let timed = GetProcessTimes(process, created, exited, kernel, user);
        let _ = CloseHandle(process);
        let ms = |f: &FILETIME| {
            (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) / 10_000
        };
        (known.as_bool() && timed.is_ok())
            .then(|| (memory.PrivateUsage as f32 / 1_048_576.0, ms(&t[2]) + ms(&t[3])))
    }
}

impl ChildWebView {
    /// Identifies this page among the frames in [`EngineProcess`].
    pub fn main_frame(&self) -> Option<u32> {
        let core = self.inner.webview().cast::<ICoreWebView2_20>().ok()?;
        let mut id = 0;
        unsafe { core.FrameId(&mut id) }.ok()?;
        Some(id)
    }

    pub fn list_processes(&self, done: impl FnOnce(Vec<EngineProcess>) + 'static) {
        let Ok(env) = self.inner.environment().cast::<ICoreWebView2Environment13>() else {
            return done(Vec::new());
        };
        let mut done = Some(done);
        let handler =
            GetProcessExtendedInfosCompletedHandler::create(Box::new(move |_, list| {
                let mut out = Vec::new();
                if let Some(list) = list {
                    let mut count = 0;
                    unsafe {
                        list.Count(&mut count)?;
                        for i in 0..count {
                            out.push(read_process(&list.GetValueAtIndex(i)?)?);
                        }
                    }
                }
                if let Some(done) = done.take() {
                    done(out);
                }
                Ok(())
            }));
        let _ = unsafe { env.GetProcessExtendedInfos(&handler) };
    }

    /// Take a JPEG picture of the page. Only a page that is on screen has one.
    pub fn capture(&self, done: impl FnOnce(Vec<u8>) + 'static) {
        self.take_picture(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG, done);
    }

    /// The same as a PNG file, in which every pixel is as on screen.
    pub fn picture(&self, done: impl FnOnce(Vec<u8>) + 'static) {
        self.take_picture(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, done);
    }

    fn take_picture(
        &self,
        format: COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT,
        done: impl FnOnce(Vec<u8>) + 'static,
    ) {
        let Ok(stream) = (unsafe { CreateStreamOnHGlobal(Default::default(), true) }) else {
            return;
        };
        let picture = stream.clone();
        let mut done = Some(done);
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            if let (Ok(()), Some(done)) = (result, done.take()) {
                done(read_stream(&picture)?);
            }
            Ok(())
        }));
        let _ = unsafe {
            self.inner.webview().CapturePreview(format, &stream, &handler)
        };
    }
}

fn read_stream(stream: &IStream) -> windows_core::Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        loop {
            let mut read = 0;
            stream
                .Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut read))
                .ok()?;
            if read == 0 {
                return Ok(data);
            }
            data.extend_from_slice(&chunk[..read as usize]);
        }
    }
}

unsafe fn read_process(
    info: &ICoreWebView2ProcessExtendedInfo,
) -> windows_core::Result<EngineProcess> {
    let process = info.ProcessInfo()?;
    let mut pid = 0;
    process.ProcessId(&mut pid)?;
    let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
    process.Kind(&mut kind)?;
    let mut main_frames = Vec::new();
    if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER {
        // The iterator points into its collection without keeping it alive.
        let collection = info.AssociatedFrameInfos()?;
        let frames = collection.GetIterator()?;
        let mut more = BOOL::default();
        frames.HasCurrent(&mut more)?;
        while more.as_bool() {
            let frame = frames.GetCurrent()?.cast::<ICoreWebView2FrameInfo2>()?;
            let mut place = COREWEBVIEW2_FRAME_KIND::default();
            frame.FrameKind(&mut place)?;
            if place == COREWEBVIEW2_FRAME_KIND_MAIN_FRAME {
                let mut id = 0;
                frame.FrameId(&mut id)?;
                main_frames.push(id);
            }
            frames.MoveNext(&mut more)?;
        }
    }
    Ok(EngineProcess {
        pid: pid.max(0) as u32,
        kind: match kind {
            COREWEBVIEW2_PROCESS_KIND_BROWSER => "Engine",
            COREWEBVIEW2_PROCESS_KIND_RENDERER => "Background pages and extensions",
            COREWEBVIEW2_PROCESS_KIND_GPU => "Graphics",
            _ => "Network, audio and storage",
        },
        main_frames,
    })
}

/// Turns processor time that only ever grows into a share of the whole processor.
#[derive(Debug, Default)]
pub struct CpuMeter {
    last: Option<(std::time::Instant, HashMap<u32, u64>)>,
}

impl CpuMeter {
    /// Percent of all cores used by each process since the previous call.
    pub fn measure(
        &mut self,
        now: std::time::Instant,
        times: HashMap<u32, u64>,
        cores: usize,
    ) -> HashMap<u32, f32> {
        let mut out = HashMap::new();
        if let Some((at, before)) = &self.last {
            let elapsed = now.saturating_duration_since(*at).as_millis() as f32;
            for (pid, time) in &times {
                let used = before.get(pid).map_or(0, |b| time.saturating_sub(*b)) as f32;
                let share = used / elapsed.max(1.0) / cores.max(1) as f32;
                out.insert(*pid, (share * 100.0).min(100.0));
            }
        }
        self.last = Some((now, times));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn processor_use_is_a_share_of_all_cores() {
        let mut meter = CpuMeter::default();
        let start = Instant::now();
        assert!(meter.measure(start, HashMap::from([(1, 100)]), 4).is_empty());
        let later = start + Duration::from_secs(1);
        let used = meter.measure(later, HashMap::from([(1, 500), (2, 50)]), 4);
        assert!((used[&1] - 10.0).abs() < 0.01);
        assert_eq!(used[&2], 0.0, "new processes have no history yet");
    }

    #[test]
    fn own_process_has_a_cost() {
        let (memory, _) = process_cost(std::process::id()).unwrap();
        assert!(memory > 0.0);
    }
}
