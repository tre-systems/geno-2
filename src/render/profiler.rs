//! Non-blocking WebGPU pass timestamp profiler (`wgpu::QuerySet`).
//!
//! Allocated lazily only when the adapter supports `Features::TIMESTAMP_QUERY`
//! and profiling is explicitly enabled (`?profile=1` or `render_set_profiling`).

use crate::render_profile::{
    decode_pass_timings, PassTimingsMs, TIMESTAMP_BUFFER_BYTES, TIMESTAMP_QUERY_COUNT,
};
use std::cell::Cell;
use std::rc::Rc;

const QUERY_BUFFER_ALLOC_BYTES: u64 = 256;
const MAX_READBACK_FAILURES: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadbackState {
    Idle,
    Pending,
    Ready,
    Failed,
    Disabled,
}

pub(crate) struct GpuProfiler {
    query_set: wgpu::QuerySet,
    resolve_buf: wgpu::Buffer,
    readback_buf: wgpu::Buffer,
    timestamp_period_ns: f32,
    state: Rc<Cell<ReadbackState>>,
    consecutive_failures: u32,
    latest: Option<PassTimingsMs>,
}

impl GpuProfiler {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("gpu_pass_timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: TIMESTAMP_QUERY_COUNT,
        });
        let resolve_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_timestamps_resolve"),
            size: QUERY_BUFFER_ALLOC_BYTES,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_timestamps_readback"),
            size: QUERY_BUFFER_ALLOC_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            query_set,
            resolve_buf,
            readback_buf,
            timestamp_period_ns: queue.get_timestamp_period(),
            state: Rc::new(Cell::new(ReadbackState::Idle)),
            consecutive_failures: 0,
            latest: None,
        }
    }

    /// Harvest any completed async readback and return whether this frame is
    /// free to record a new timestamp sample without stalling.
    pub(crate) fn begin_frame(&mut self) -> bool {
        match self.state.get() {
            ReadbackState::Ready => {
                {
                    let view = self
                        .readback_buf
                        .slice(0..TIMESTAMP_BUFFER_BYTES)
                        .get_mapped_range();
                    if view.len() >= TIMESTAMP_BUFFER_BYTES as usize {
                        let mut ticks = [0u64; 10];
                        let (chunks, _) = view.as_chunks::<8>();
                        for (slot, chunk) in ticks.iter_mut().zip(chunks) {
                            *slot = u64::from_le_bytes(*chunk);
                        }
                        self.latest = Some(decode_pass_timings(&ticks, self.timestamp_period_ns));
                    }
                }
                self.readback_buf.unmap();
                self.consecutive_failures = 0;
                self.state.set(ReadbackState::Idle);
                true
            }
            ReadbackState::Failed => {
                // Always unmap so wgpu resets its internal MapContext even when
                // the underlying mapAsync promise rejected.
                self.readback_buf.unmap();
                self.consecutive_failures += 1;
                if self.consecutive_failures >= MAX_READBACK_FAILURES {
                    log::warn!(
                        "[profiler] GPU timestamp readback failed {} times; disabling profiler",
                        self.consecutive_failures
                    );
                    self.state.set(ReadbackState::Disabled);
                    false
                } else {
                    log::warn!(
                        "[profiler] GPU timestamp readback failed (attempt {}); retrying",
                        self.consecutive_failures
                    );
                    self.state.set(ReadbackState::Idle);
                    true
                }
            }
            ReadbackState::Idle => true,
            ReadbackState::Pending | ReadbackState::Disabled => false,
        }
    }

    pub(crate) fn pass_writes(&self, pass_index: u32) -> wgpu::RenderPassTimestampWrites<'_> {
        let base = pass_index * 2;
        wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(base),
            end_of_pass_write_index: Some(base + 1),
        }
    }

    pub(crate) fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(
            &self.query_set,
            0..TIMESTAMP_QUERY_COUNT,
            &self.resolve_buf,
            0,
        );
        encoder.copy_buffer_to_buffer(
            &self.resolve_buf,
            0,
            &self.readback_buf,
            0,
            TIMESTAMP_BUFFER_BYTES,
        );
    }

    pub(crate) fn start_readback(&self) {
        self.state.set(ReadbackState::Pending);
        let state = self.state.clone();
        self.readback_buf
            .slice(0..TIMESTAMP_BUFFER_BYTES)
            .map_async(wgpu::MapMode::Read, move |res| {
                state.set(if res.is_ok() {
                    ReadbackState::Ready
                } else {
                    ReadbackState::Failed
                });
            });
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.state.get() == ReadbackState::Disabled
    }

    pub(crate) fn latest(&self) -> Option<PassTimingsMs> {
        self.latest
    }
}
