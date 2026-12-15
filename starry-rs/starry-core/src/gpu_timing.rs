//! Optional per-render-pass GPU timing via timestamp queries. Used by the
//! bench (`--bench-frames`) to report where GPU time goes; enabled only when
//! the device was created with `Features::TIMESTAMP_QUERY`.

use std::collections::BTreeMap;

const MAX_PASSES: u32 = 32;

pub struct PassTimer {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    labels: Vec<&'static str>,
    period_ns: f64,
    /// Accumulated GPU time per pass label, in ns, plus frame count.
    totals: BTreeMap<&'static str, f64>,
    frames: u32,
}

impl PassTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pass timer"),
            ty: wgpu::QueryType::Timestamp,
            count: MAX_PASSES * 2,
        });
        let size = u64::from(MAX_PASSES * 2) * 8;
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass timer resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass timer readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            query_set,
            resolve,
            readback,
            labels: Vec::new(),
            period_ns: f64::from(queue.get_timestamp_period()),
            totals: BTreeMap::new(),
            frames: 0,
        })
    }

    pub fn begin_frame(&mut self) {
        self.labels.clear();
    }

    /// Timestamp writes for the next pass, recorded under `label`.
    pub fn slot(&mut self, label: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let i = self.labels.len() as u32;
        if i >= MAX_PASSES {
            return None;
        }
        self.labels.push(label);
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(i * 2),
            end_of_pass_write_index: Some(i * 2 + 1),
        })
    }

    pub fn end_frame(&self, encoder: &mut wgpu::CommandEncoder) {
        let n = self.labels.len() as u32 * 2;
        if n == 0 {
            return;
        }
        encoder.resolve_query_set(&self.query_set, 0..n, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, u64::from(n) * 8);
    }

    /// Block until this frame's timestamps are readable and accumulate them.
    pub fn collect(&mut self, device: &wgpu::Device) {
        let n = self.labels.len() * 2;
        if n == 0 {
            return;
        }
        let slice = self.readback.slice(0..(n as u64 * 8));
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        {
            let data = slice.get_mapped_range();
            let ts: &[u64] = bytemuck::cast_slice(&data);
            for (i, label) in self.labels.iter().enumerate() {
                let dt = ts[i * 2 + 1].saturating_sub(ts[i * 2]) as f64 * self.period_ns;
                *self.totals.entry(label).or_insert(0.0) += dt;
            }
        }
        self.readback.unmap();
        self.frames += 1;
    }

    /// Mean GPU µs per frame for each pass label, plus the total.
    pub fn report(&self) -> String {
        let f = f64::from(self.frames.max(1));
        let mut out = String::from("  gpu µs/frame by pass (mean over all frames):\n");
        let mut total = 0.0;
        for (label, ns) in &self.totals {
            let us = ns / f / 1000.0;
            total += us;
            out.push_str(&format!("    {label:<28} {us:9.1}\n"));
        }
        out.push_str(&format!("    {:<28} {total:9.1}\n", "TOTAL"));
        out
    }
}
