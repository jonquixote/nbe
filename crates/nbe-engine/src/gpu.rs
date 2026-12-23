//! GPU setup and quality profile probe (Step 1).
//!
//! Probe the adapter once, hold the device/queue for the sibling lifetime,
//! and expose the probed quality profile (capped by the manifest's
//! requested profile, per SPEC §10.1.1).

use crate::decode::{DecodedFrame, Layout};
use nbe_protocol::QualityProfile;
use wgpu::{Adapter, Device, Queue};

/// Which GPU the engine renders on (SPEC v0.4.27 row 1, the operator's
/// approval of 2026-12-05): `NBE_GPU=discrete|integrated|auto`. Discrete is
/// the default until an A/B dress and a soak say integrated is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuSetting {
    Discrete,
    Integrated,
    /// wgpu's own default preference (on the reference machine: the discrete).
    Auto,
}

impl GpuSetting {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discrete => "discrete",
            Self::Integrated => "integrated",
            Self::Auto => "auto",
        }
    }

    fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "discrete" => Some(Self::Discrete),
            "integrated" => Some(Self::Integrated),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    /// The setting and its source, from `NBE_GPU`, else wgpu's
    /// `WGPU_POWER_PREF` (`low` integrated, `high` discrete: R31's
    /// measurement switch, kept), else the default. An unrecognized
    /// `NBE_GPU` is refused loudly and the default used.
    pub fn resolve(nbe_gpu: Option<&str>, wgpu_power_pref: Option<&str>) -> (Self, &'static str) {
        if let Some(v) = nbe_gpu {
            match Self::parse(v) {
                Some(s) => return (s, "NBE_GPU"),
                None => tracing::error!(
                    value = v,
                    "NBE_GPU must be discrete, integrated or auto; using the default (discrete)"
                ),
            }
        } else if let Some(v) = wgpu_power_pref {
            match v.trim().to_ascii_lowercase().as_str() {
                "low" => return (Self::Integrated, "WGPU_POWER_PREF"),
                "high" => return (Self::Discrete, "WGPU_POWER_PREF"),
                _ => {}
            }
        }
        (Self::Discrete, "default")
    }

    pub fn from_env() -> (Self, &'static str) {
        Self::resolve(
            std::env::var("NBE_GPU").ok().as_deref(),
            std::env::var("WGPU_POWER_PREF").ok().as_deref(),
        )
    }

    /// The adapter to use among `kinds` (in wgpu's enumeration order): the
    /// first of the asked-for kind; failing that, the first adapter at all
    /// (reported as what it is). `Auto` returns `None`: wgpu decides.
    pub fn choose(self, kinds: &[wgpu::DeviceType]) -> Option<usize> {
        let want = match self {
            Self::Discrete => wgpu::DeviceType::DiscreteGpu,
            Self::Integrated => wgpu::DeviceType::IntegratedGpu,
            Self::Auto => return None,
        };
        kinds
            .iter()
            .position(|k| *k == want)
            .or(if kinds.is_empty() { None } else { Some(0) })
    }
}

/// A device type as the GPU line says it.
pub fn kind_word(t: wgpu::DeviceType) -> &'static str {
    match t {
        wgpu::DeviceType::DiscreteGpu => "discrete",
        wgpu::DeviceType::IntegratedGpu => "integrated",
        wgpu::DeviceType::VirtualGpu => "virtual",
        wgpu::DeviceType::Cpu => "cpu",
        wgpu::DeviceType::Other => "other",
    }
}

/// One wgpu context: device + queue + probe result.
pub struct Gpu {
    pub device: Device,
    pub queue: Queue,
    pub quality: QualityProfile,
    pub adapter_name: String,
    /// What the engine reports as its GPU (SPEC v0.4.27 row 1).
    pub line: nbe_protocol::GpuLine,
}

impl Gpu {
    /// Probe the adapter and open a device.
    ///
    /// There is no `requested` parameter. One existed, threaded from
    /// `RenderLoop::new`, and was always `None` in production — `main` never
    /// passed one, and the manifest cap is applied where it belongs, in
    /// `EngineState::publish_quality_profile` (which is tested). Deleting the
    /// cap here left the suite green because the real one is elsewhere; the
    /// parameter was dead weight that made `gpu.quality` read as "probed"
    /// when it holds the probed value.
    pub async fn init() -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        // HighPerformance, explicitly. The reference target is a dual-GPU
        // Intel MacBook Pro — Intel UHD 630 (1536 MB dynamic) plus a Radeon
        // Pro 555X (4 GB dedicated), per `docs/hardware-baseline.txt`. wgpu's
        // default preference is not `HighPerformance`, so relying on it means
        // relying on a heuristic that varies with wgpu version, macOS version
        // and whether the machine is on battery. Naming the preference makes
        // adapter choice a decision rather than a default.
        //
        // wgpu's own `WGPU_POWER_PREF` (`low`, `high`) overrides it, for
        // measurement only: R31's falsification runs the probe on both GPUs of
        // the reference machine. Unset, as in production, it is
        // `HighPerformance`; the adapter chosen is logged below either way.
        //
        // v0.4.27: the operator's setting (`GpuSetting`) picks the adapter by
        // its kind from wgpu's list, rather than through a power preference:
        // "integrated" means the integrated GPU, not whatever a heuristic
        // prefers. `auto` keeps wgpu's own choice.
        let (setting, source) = GpuSetting::from_env();
        let adapters = instance.enumerate_adapters(wgpu::Backends::all()).await;
        let kinds: Vec<_> = adapters.iter().map(|a| a.get_info().device_type).collect();
        let adapter = match setting.choose(&kinds) {
            Some(i) => adapters.into_iter().nth(i).expect("chosen from this list"),
            None => instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .map_err(|e| anyhow::anyhow!("no wgpu adapter available: {e}"))?,
        };
        let info = adapter.get_info();
        let name = info.name.clone();

        let probed = probe_quality(&adapter);

        // Logged because on a dual-GPU machine the adapter actually chosen is
        // the evidence, and the dress-rehearsal report quotes it.
        tracing::info!(
            adapter = %name,
            backend = ?info.backend,
            device_type = ?info.device_type,
            setting = setting.as_str(),
            source,
            quality = ?probed,
            "gpu adapter selected"
        );
        let line = nbe_protocol::GpuLine {
            setting: setting.as_str().into(),
            source: source.into(),
            adapter: name.clone(),
            kind: kind_word(info.device_type).into(),
        };

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await?;
        Ok(Self {
            device,
            queue,
            quality: probed,
            adapter_name: name,
            line,
        })
    }

    /// A render target / sampled texture in the engine's working format.
    pub fn make_texture(&self, width: u32, height: u32, label: &str) -> wgpu::Texture {
        make_texture(&self.device, width, height, label)
    }

    /// [`make_frame_texture`], for the load boundary.
    pub fn make_frame_texture(
        &self,
        layout: Layout,
        width: u32,
        height: u32,
        label: &str,
    ) -> wgpu::Texture {
        make_frame_texture(&self.device, layout, width, height, label)
    }

    /// Upload RGBA8 pixels into a texture. Called at load time, never in the
    /// per-frame path (SPEC §7.13): `write_texture` creates a staging buffer
    /// per call, 10.5 ms for one 1080p frame on the reference machine. The
    /// frame path uploads through an [`UploadPool`].
    pub fn upload_rgba(&self, tex: &wgpu::Texture, width: u32, height: u32, rgba: &[u8]) {
        self.write(tex, Block::rgba(width, height), rgba);
    }

    /// Upload a decoded frame into its texture, at load time as
    /// [`Self::upload_rgba`] is.
    pub fn upload_frame(&self, tex: &wgpu::Texture, frame: &DecodedFrame) {
        self.write(tex, Block::of(frame), &frame.pixels);
    }

    fn write(&self, tex: &wgpu::Texture, block: Block, pixels: &[u8]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(block.across),
                rows_per_image: Some(block.down),
            },
            tex.size(),
        );
    }

    /// Copy a 32-bit RGBA texture back to CPU memory, panicking if the copy
    /// cannot be mapped. For tests and tools; the engine's own paths call
    /// [`Gpu::try_readback_rgba`] (SPEC v0.4.44 row 10).
    pub async fn readback_rgba(&self, tex: &wgpu::Texture) -> Vec<u8> {
        self.try_readback_rgba(tex)
            .await
            .expect("readback: the copy was mapped")
    }

    /// Copy a 32-bit RGBA texture back to CPU memory. Each wait is bounded
    /// (5 s); a copy that is still not mapped after them is an error, never a
    /// panic: on the render thread a panic is a black show (SPEC v0.4.44 row
    /// 10; split-brain finding C6).
    pub async fn try_readback_rgba(&self, tex: &wgpu::Texture) -> Result<Vec<u8>, ReadbackError> {
        let width = tex.width();
        let height = tex.height();
        let row_bytes = aligned_bytes_per_row(width * 4);
        let size = (row_bytes as u64) * (height as u64);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let idx = self.queue.submit([enc.finish()]);
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(idx),
            timeout: Some(std::time::Duration::from_secs(5)),
        });
        let slice = buf.slice(..);
        slice.map_async(
            wgpu::MapMode::Read,
            |_: Result<(), wgpu::BufferAsyncError>| {},
        );
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        });
        let data = slice
            .get_mapped_range()
            .map_err(|e| ReadbackError(format!("{e:?}")))?;
        let row_bytes_out = (width * 4) as usize;
        let mut out = Vec::with_capacity(row_bytes_out * height as usize);
        for row in 0..height as usize {
            let off = row * row_bytes as usize;
            out.extend_from_slice(&data[off..off + row_bytes_out]);
        }
        Ok(out)
    }
}

/// A readback whose copy was not mapped within its bounded waits: the GPU
/// was stalled, or the device was lost (SPEC v0.4.44 row 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadbackError(pub String);

impl std::fmt::Display for ReadbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the readback's copy was not mapped: {}", self.0)
    }
}

impl std::error::Error for ReadbackError {}

/// Read-ahead stage (a3), log-only: where one stage's time went. `create`
/// is the staging buffer's creation when the pool grows (0 otherwise),
/// `map` the mapped range, `copy` the memcpy into it, `unmap` the unmap,
/// `record` the recorded copy_buffer_to_texture.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageSplit {
    pub create: std::time::Duration,
    pub map: std::time::Duration,
    pub copy: std::time::Duration,
    pub unmap: std::time::Duration,
    pub record: std::time::Duration,
    pub created: bool,
}

impl StageSplit {
    /// The parts summed: what the split accounts for of the stage.
    pub fn total(&self) -> std::time::Duration {
        self.create + self.map + self.copy + self.unmap + self.record
    }
}

/// A picture as the bytes a copy moves: how many across, and how many rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub across: u32,
    pub down: u32,
}

impl Block {
    /// A 32-bit picture's.
    pub fn rgba(width: u32, height: u32) -> Self {
        Self {
            across: width * 4,
            down: height,
        }
    }

    pub fn of(frame: &DecodedFrame) -> Self {
        Self {
            across: frame.layout.row_bytes(frame.width),
            down: frame.layout.rows(frame.height),
        }
    }
}

/// A texture to draw from and into, RGBA8.
pub fn make_texture(device: &wgpu::Device, width: u32, height: u32, label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// A texture for a `width` x `height` decoded frame in its own layout. A 4:2:0
/// frame lies in one single-byte texture as it lies in memory, the chroma
/// under the luma, and its format is what tells the shader so
/// ([`luma_size`]).
pub fn make_frame_texture(
    device: &wgpu::Device,
    layout: Layout,
    width: u32,
    height: u32,
    label: &str,
) -> wgpu::Texture {
    match layout {
        Layout::Rgba8 => make_texture(device, width, height, label),
        Layout::Nv12 => device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height: layout.rows(height),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: NV12_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }),
    }
}

/// What a 4:2:0 frame's texture is made in, and nothing else is.
const NV12_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Whether `frame` has the shape `tex` was made for. A file replaced while the
/// show has it may decode to another.
pub fn fits(tex: &wgpu::Texture, frame: &DecodedFrame) -> bool {
    let nv12 = tex.format() == NV12_FORMAT;
    nv12 == (frame.layout == Layout::Nv12)
        && (tex.width(), tex.height()) == (frame.width, frame.layout.rows(frame.height))
}

/// The size of the picture in a 4:2:0 frame's texture; `None` for a texture
/// whose texels are the picture's own.
pub fn luma_size(tex: &wgpu::Texture) -> Option<(u32, u32)> {
    (tex.format() == NV12_FORMAT).then(|| (tex.width(), tex.height() / 3 * 2))
}

/// One frame's staging buffer, taken from the pool and mapped.
pub struct Staging {
    pub buffer: wgpu::Buffer,
    pub view: wgpu::BufferViewMut,
    pub stride: u32,
    /// Its create and map times (stage (a3)).
    pub split: StageSplit,
}

/// Test seam: a delay added to every staging copy ([`copy_rows`]), wherever
/// it runs, in microseconds (0: none). Production never sets it.
static FORCED_COPY_DELAY_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Test seam: make every staging copy take at least this much longer (`None`
/// restores it). Stands in for a copy that stalls (CI's VM: one took 55.6 ms).
#[doc(hidden)]
pub fn force_copy_delay(delay: Option<std::time::Duration>) {
    FORCED_COPY_DELAY_US.store(
        delay.map_or(0, |d| d.as_micros() as u64),
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// Copy one tightly packed frame into a mapped staging view whose rows are
/// `stride` bytes apart.
pub fn copy_rows(view: &mut wgpu::BufferViewMut, pixels: &[u8], block: Block, stride: u32) {
    let delay = FORCED_COPY_DELAY_US.load(std::sync::atomic::Ordering::SeqCst);
    if delay > 0 {
        std::thread::sleep(std::time::Duration::from_micros(delay));
    }
    copy_rows_apart(view, pixels, block.across, block, stride);
}

/// Copy one picture whose rows start `apart` bytes from each other into a
/// mapped staging view whose rows are `stride` bytes apart.
pub fn copy_rows_apart(
    view: &mut wgpu::BufferViewMut,
    pixels: &[u8],
    apart: u32,
    block: Block,
    stride: u32,
) {
    let (row, height) = (block.across as usize, block.down as usize);
    if stride == apart {
        let whole = stride as usize * (height - 1) + row;
        view.slice(..whole).copy_from_slice(&pixels[..whole]);
    } else {
        let rows = pixels.chunks(apart as usize).take(height);
        for (y, src) in rows.enumerate() {
            let at = y * stride as usize;
            view.slice(at..at + row).copy_from_slice(&src[..row]);
        }
    }
}

/// [`copy_rows_apart`] for four-byte pixels, each row from its other end: the
/// picture as a mirror shows it.
pub fn copy_rows_mirrored(
    view: &mut wgpu::BufferViewMut,
    pixels: &[u8],
    apart: u32,
    block: Block,
    stride: u32,
) {
    let (row, height) = (block.across as usize, block.down as usize);
    // Turned in ordinary memory first: the staging buffer's own may only be
    // written, and in order.
    let mut turned = vec![0u8; row];
    let rows = pixels.chunks(apart as usize).take(height);
    for (y, src) in rows.enumerate() {
        let from = src[..row].as_chunks::<4>().0.iter().rev();
        for (to, from) in turned.as_chunks_mut::<4>().0.iter_mut().zip(from) {
            *to = *from;
        }
        let at = y * stride as usize;
        view.slice(at..at + row).copy_from_slice(&turned);
    }
}

/// Staging buffers for uploads in the frame path (SPEC §12.8.1's read-ahead),
/// bounded and reused.
///
/// [`Gpu::upload_rgba`] is `queue.write_texture`, which creates a staging
/// buffer for every call: 10.5 ms for one 1080p RGBA frame on the reference
/// machine, against 0.9 ms to copy the same bytes into a buffer that already
/// exists and record the copy (measured on R20's branch). At the read-ahead's
/// four uploads a frame that was 42 ms against a 33 ms deadline, and every
/// recorded frame was skipped.
///
/// The pool holds at most `cap` buffers, creates them as it first needs them,
/// and takes each back once the GPU has consumed it. It never waits: with
/// every buffer in flight, [`stage`](Self::stage) refuses and the caller
/// uploads that frame on a later tick.
pub struct UploadPool {
    cap: usize,
    /// Buffers created and not lost (a failed re-map loses one).
    live: usize,
    /// Mapped, ready to write.
    free: Vec<wgpu::Buffer>,
    /// Written and unmapped, waiting for their encoder's submission.
    staged: Vec<wgpu::Buffer>,
    back_tx: std::sync::mpsc::Sender<Option<wgpu::Buffer>>,
    back_rx: std::sync::mpsc::Receiver<Option<wgpu::Buffer>>,
}

impl UploadPool {
    pub fn new(cap: usize) -> Self {
        let (back_tx, back_rx) = std::sync::mpsc::channel();
        Self {
            cap,
            live: 0,
            free: Vec::new(),
            staged: Vec::new(),
            back_tx,
            back_rx,
        }
    }

    /// Take back every buffer the GPU has finished with. Never waits, and
    /// does not poll the device with nothing in flight.
    pub fn reclaim(&mut self, gpu: &Gpu) {
        if self.live == self.free.len() + self.staged.len() {
            return;
        }
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        self.take_returned();
    }

    /// Wait for the GPU, then take back what it finished with. The load
    /// boundary only: the frame path never calls this.
    pub fn reclaim_waiting(&mut self, gpu: &Gpu) {
        let _ = gpu.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        });
        self.take_returned();
    }

    /// Take back every buffer already handed back by a submission or a poll of
    /// any thread's. Touches neither the device nor its lock.
    pub fn take_returned(&mut self) {
        while let Ok(back) = self.back_rx.try_recv() {
            match back {
                Some(b) => self.free.push(b),
                None => self.live -= 1,
            }
        }
    }

    /// Take a free mapped buffer for one frame, with its mapped view (the copy may happen on another thread: the view is
    /// `Send`). `None` when every buffer is in flight. The caller copies the
    /// frame into the view ([`copy_rows`]), drops the view, then calls
    /// [`finish`](Self::finish), or [`recycle`](Self::recycle) to abandon it.
    pub fn begin(&mut self, device: &wgpu::Device, block: Block) -> Option<Staging> {
        let mut split = StageSplit::default();
        let stride = aligned_bytes_per_row(block.across);
        let size = u64::from(stride) * u64::from(block.down);
        let buffer = match self.free.iter().position(|b| b.size() >= size) {
            Some(i) => self.free.swap_remove(i),
            None => {
                // Every free buffer is too small for this frame: give one up,
                // so a mixed-size package cannot wedge a full pool.
                if self.live >= self.cap && self.free.pop().is_some() {
                    self.live -= 1;
                }
                if self.live >= self.cap {
                    return None;
                }
                self.live += 1;
                let created = std::time::Instant::now();
                let b = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("upload staging"),
                    size,
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                });
                split.create = created.elapsed();
                split.created = true;
                b
            }
        };
        let mapped = std::time::Instant::now();
        let view = buffer
            .slice(..size)
            .get_mapped_range_mut()
            .expect("a free staging buffer is mapped");
        split.map = mapped.elapsed();
        Some(Staging {
            buffer,
            view,
            stride,
            split,
        })
    }

    /// The frame is in the buffer and its view dropped: unmap it and record
    /// its copy into `tex` on `enc`. The copy lands when `enc` is submitted;
    /// call [`submitted`](Self::submitted) after that. Returns the unmap and
    /// record times.
    pub fn finish(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        buffer: wgpu::Buffer,
        tex: &wgpu::Texture,
        stride: u32,
    ) -> (std::time::Duration, std::time::Duration) {
        let unmapped = std::time::Instant::now();
        buffer.unmap();
        let unmap = unmapped.elapsed();
        let recorded = std::time::Instant::now();
        enc.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(tex.height()),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            tex.size(),
        );
        let record = recorded.elapsed();
        self.staged.push(buffer);
        (unmap, record)
    }

    /// A buffer whose copy was abandoned (its frame no longer wanted): its
    /// view dropped, it goes back through the next submission like any staged
    /// buffer, and is mapped again for reuse.
    pub fn recycle(&mut self, buffer: wgpu::Buffer) {
        buffer.unmap();
        self.staged.push(buffer);
    }

    /// Record an upload of `frame` into `tex` on `enc`, through a free buffer,
    /// on the calling thread (the load boundary's prime). `None`, with nothing
    /// recorded, when every buffer is in flight; else where the stage's time
    /// went (read-ahead stage (a3), log-only).
    pub fn stage(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        tex: &wgpu::Texture,
        frame: &DecodedFrame,
    ) -> Option<StageSplit> {
        let block = Block::of(frame);
        let Staging {
            buffer,
            mut view,
            stride,
            mut split,
        } = self.begin(device, block)?;
        let copied = std::time::Instant::now();
        copy_rows(&mut view, &frame.pixels, block, stride);
        split.copy = copied.elapsed();
        drop(view);
        let (unmap, record) = self.finish(enc, buffer, tex, stride);
        split.unmap = unmap;
        split.record = record;
        Some(split)
    }

    /// Whether anything is staged and waiting for a submission.
    pub fn has_staged(&self) -> bool {
        !self.staged.is_empty()
    }

    /// After the encoder holding the staged copies is submitted: map each
    /// buffer again. It comes back through `reclaim` once the GPU has
    /// consumed it, or is counted lost if the map fails.
    pub fn submitted(&mut self) {
        for buffer in self.staged.drain(..) {
            let back = self.back_tx.clone();
            let returned = buffer.clone();
            buffer.slice(..).map_async(wgpu::MapMode::Write, move |r| {
                let _ = back.send(r.is_ok().then_some(returned));
            });
        }
    }
}

/// A probe heuristic: this engine does not claim to know the exact GPU class
/// — it answers from what the adapter reports.
fn probe_quality(adapter: &Adapter) -> QualityProfile {
    let info = adapter.get_info();
    match info.device_type {
        wgpu::DeviceType::Cpu => QualityProfile::Potato,
        _ => QualityProfile::Consumer,
    }
}

/// Align a row's byte count to wgpu.row-stride requirements.
pub fn aligned_bytes_per_row(bytes: u32) -> u32 {
    bytes.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

#[cfg(test)]
mod setting_tests {
    //! SPEC v0.4.27 row 1: the GPU setting and the adapter it picks.
    use super::GpuSetting;
    use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};

    #[test]
    fn the_setting_comes_from_nbe_gpu_then_wgpu_power_pref_then_the_default() {
        assert_eq!(
            GpuSetting::resolve(None, None),
            (GpuSetting::Discrete, "default")
        );
        assert_eq!(
            GpuSetting::resolve(Some("integrated"), None),
            (GpuSetting::Integrated, "NBE_GPU")
        );
        assert_eq!(
            GpuSetting::resolve(Some(" Auto "), Some("low")),
            (GpuSetting::Auto, "NBE_GPU"),
            "NBE_GPU wins"
        );
        assert_eq!(
            GpuSetting::resolve(None, Some("low")),
            (GpuSetting::Integrated, "WGPU_POWER_PREF")
        );
        assert_eq!(
            GpuSetting::resolve(None, Some("high")),
            (GpuSetting::Discrete, "WGPU_POWER_PREF")
        );
        assert_eq!(
            GpuSetting::resolve(Some("radeon"), Some("low")),
            (GpuSetting::Discrete, "default"),
            "an unknown NBE_GPU is refused, not passed to WGPU_POWER_PREF"
        );
        assert_eq!(
            GpuSetting::resolve(None, Some("none")),
            (GpuSetting::Discrete, "default")
        );
    }

    #[test]
    fn the_adapter_is_picked_by_its_kind_not_by_its_order() {
        // The reference machine lists the discrete GPU first; the order is wgpu's.
        assert_eq!(
            GpuSetting::Discrete.choose(&[DiscreteGpu, IntegratedGpu]),
            Some(0)
        );
        assert_eq!(
            GpuSetting::Integrated.choose(&[DiscreteGpu, IntegratedGpu]),
            Some(1)
        );
        assert_eq!(
            GpuSetting::Integrated.choose(&[IntegratedGpu, DiscreteGpu]),
            Some(0)
        );
        assert_eq!(
            GpuSetting::Discrete.choose(&[IntegratedGpu, DiscreteGpu]),
            Some(1)
        );
        // The asked-for kind is absent (a CI VM): the first adapter, reported as what it is.
        assert_eq!(GpuSetting::Discrete.choose(&[Cpu]), Some(0));
        assert_eq!(GpuSetting::Integrated.choose(&[]), None);
        // Auto: wgpu decides.
        assert_eq!(GpuSetting::Auto.choose(&[DiscreteGpu, IntegratedGpu]), None);
    }
}
