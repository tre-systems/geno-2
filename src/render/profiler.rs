//! Non-blocking WebGPU pass timestamp profiler (`wgpu::QuerySet`).
//!
//! Allocated lazily only when the adapter supports `Features::TIMESTAMP_QUERY`
//! and profiling is explicitly enabled (`?profile=1` or `render_set_profiling`).

use crate::render_profile::{
    decode_pass_timings, PassTimingsMs, TIMESTAMP_BUFFER_BYTES, TIMESTAMP_QUERY_COUNT,
};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadbackState {
    Idle,
    Pending,
    Ready,
    Failed,
}

pub(crate) struct GpuProfiler {
    query_set: wgpu::QuerySet,
    resolve_buf: wgpu::Buffer,
    readback_buf: wgpu::Buffer,
    timestamp_period_ns: f32,
    state: Rc<Cell<ReadbackState>>,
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
            size: TIMESTAMP_BUFFER_BYTES,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_timestamps_readback"),
            size: TIMESTAMP_BUFFER_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            query_set,
            resolve_buf,
            readback_buf,
            timestamp_period_ns: queue.get_timestamp_period(),
            state: Rc::new(Cell::new(ReadbackState::Idle)),
            latest: None,
        }
    }

    /// Harvest any completed async readback and return whether this frame is
    /// free to record a new timestamp sample without stalling.
    pub(crate) fn begin_frame(&mut self) -> bool {
        match self.state.get() {
            ReadbackState::Ready => {
                {
                    let view = self.readback_buf.slice(..).get_mapped_range();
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
                self.state.set(ReadbackState::Idle);
                true
            }
            ReadbackState::Failed => {
                self.state.set(ReadbackState::Idle);
                true
            }
            ReadbackState::Idle => true,
            ReadbackState::Pending => false,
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
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                state.set(if res.is_ok() {
                    ReadbackState::Ready
                } else {
                    ReadbackState::Failed
                });
            });
    }

    pub(crate) fn latest(&self) -> Option<PassTimingsMs> {
        self.latest
    }
}
