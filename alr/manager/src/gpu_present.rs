//! Vulkan presenter for the live app window, used when the MangoHud overlay is on.
//!
//! MangoHud draws from a layer hooked into `vkQueuePresentKHR`, so it needs a real swapchain;
//! the default wl_shm path has none. Guest frames are uploaded to an image, blitted (scaled)
//! to the swapchain and presented once each, so MangoHud's FPS is the app's published rate.

use ash::vk;
use std::ffi::c_void;
use std::io::Read;
use std::path::{Path, PathBuf};

const DEFAULT_CONFIG: &str = include_str!("../assets/MangoHud.conf");
const LAYER_NAME: &str = "VK_LAYER_MANGOHUD_overlay";
/// Never block the Wayland loop for long when the compositor withholds images (hidden window).
const ACQUIRE_TIMEOUT_NS: u64 = 100_000_000;
const FENCE_TIMEOUT_NS: u64 = 2_000_000_000;

/// Get the overlay ready for this process, shown from the start or not: F1 can turn it on later. Call before
/// starting threads: it edits the environment. None when MangoHud is not installed or the user keeps it out of
/// every program, else whether it is wanted now (`mangohud = true`).
pub fn prepare_mangohud() -> Option<bool> {
    let wanted = crate::config::on("ALR_MANGOHUD");
    if std::env::var("MANGOHUD").as_deref() == Ok("0") || std::env::var_os("DISABLE_MANGOHUD").is_some() {
        return None;
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let cache = home.join(".cache/alr/mangohud");
    let system = ["/usr/share", "/usr/local/share", "/etc"].iter().any(|d| {
        std::fs::read_dir(Path::new(d).join("vulkan/implicit_layer.d")).is_ok_and(|entries| {
            entries.flatten().any(|e| e.file_name().to_string_lossy().starts_with("MangoHud"))
        })
    });
    if !system {
        let layer = cache.join("layer");
        if !layer.join("MangoHud.x86_64.json").is_file() {
            if wanted { eprintln!("alr: MangoHud overlay unavailable; run scripts/fetch-mangohud.sh"); }
            return None;
        }
        let mut paths = layer.into_os_string();
        if let Some(old) = std::env::var_os("VK_ADD_IMPLICIT_LAYER_PATH").filter(|v| !v.is_empty()) {
            paths.push(":");
            paths.push(old);
        }
        std::env::set_var("VK_ADD_IMPLICIT_LAYER_PATH", paths);
    }
    if std::env::var_os("MANGOHUD_CONFIG").is_none() && std::env::var_os("MANGOHUD_CONFIGFILE").is_none() {
        let user = home.join(".config/alr/MangoHud.conf");
        let config = if user.is_file() { user } else {
            let path = cache.join("MangoHud.conf");
            if let Err(e) = std::fs::create_dir_all(&cache).and_then(|_| std::fs::write(&path, DEFAULT_CONFIG)) {
                eprintln!("alr: write {}: {e}", path.display());
            }
            path
        };
        std::env::set_var("MANGOHUD_CONFIGFILE", config);
    }
    std::env::set_var("MANGOHUD", "1");
    Some(wanted)
}

/// MangoHud would clean up the surface that stays behind when the process ends, and crash then. What is registered
/// last runs first, so this ends the process before, with the same exit code.
fn end_before_mangohud() {
    extern "C" {
        fn on_exit(f: extern "C" fn(libc::c_int, *mut c_void), arg: *mut c_void) -> libc::c_int;
    }
    extern "C" fn end(code: libc::c_int, _: *mut c_void) {
        // SAFETY: flushes what C code has written, then ends the process.
        unsafe { libc::fflush(std::ptr::null_mut()); libc::_exit(code) }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the function is there as long as the process.
    ONCE.call_once(|| unsafe { on_exit(end, std::ptr::null_mut()); });
}

fn vk_err(what: &'static str) -> impl Fn(vk::Result) -> String {
    move |e| format!("{what}: {e}")
}

pub struct GpuPresenter {
    // Keeps libvulkan loaded for as long as the function pointers below are used.
    _entry: ash::Entry,
    instance: ash::Instance,
    surface_fn: ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
    physical: vk::PhysicalDevice,
    device: Option<Device>,
    /// A surface stays behind, and the instance with it.
    kept: bool,
}

struct Device {
    raw: ash::Device,
    swapchain_fn: ash::khr::swapchain::Device,
    queue: vk::Queue,
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    acquired: vk::Semaphore,
    staging: vk::Buffer,
    staging_mem: vk::DeviceMemory,
    staging_ptr: *mut u8,
    frame: vk::Image,
    frame_mem: vk::DeviceMemory,
    frame_size: (u32, u32),
    /// The frame image holds a guest frame (and is in TRANSFER_SRC layout).
    loaded: bool,
    /// New pixels are in the staging buffer, not yet copied to the frame image.
    pending: bool,
    swapchain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    rendered: Vec<vk::Semaphore>,
    extent: vk::Extent2D,
    want: (u32, u32),
    stale: bool,
    #[cfg(test)]
    presented: Vec<u32>,
    #[cfg(test)]
    bgra: bool,
}

impl GpuPresenter {
    /// # Safety
    /// `display` and `surface` must be live libwayland `wl_display`/`wl_surface` pointers that
    /// outlive the presenter, and nothing else may attach buffers to the surface meanwhile.
    /// `keyboard`: the desktop has one.
    pub unsafe fn new(display: *mut c_void, surface: *mut c_void, frame: (i32, i32), window: (i32, i32), keyboard: bool)
        -> Result<Self, String> {
        let entry = ash::Entry::load().map_err(|e| format!("load libvulkan: {e}"))?;
        // Implicit layers are listed too, so this catches a loader that ignored the manifest.
        let layers = entry.enumerate_instance_layer_properties().map_err(vk_err("list Vulkan layers"))?;
        if !layers.iter().any(|l| l.layer_name_as_c_str()
            .is_ok_and(|n| n.to_string_lossy().starts_with(LAYER_NAME))) {
            return Err("the Vulkan loader did not find the MangoHud layer".into());
        }
        let app = vk::ApplicationInfo::default().application_name(c"ALR").engine_name(c"ALR")
            .api_version(vk::API_VERSION_1_1);
        let exts = [ash::khr::surface::NAME.as_ptr(), ash::khr::wayland_surface::NAME.as_ptr()];
        let instance = entry.create_instance(&vk::InstanceCreateInfo::default()
            .application_info(&app).enabled_extension_names(&exts), None).map_err(vk_err("vkCreateInstance"))?;
        let surface_fn = ash::khr::surface::Instance::new(&entry, &instance);
        // From here Drop cleans up whatever was created before a failure.
        let mut this = GpuPresenter { surface_fn, surface: vk::SurfaceKHR::null(),
            physical: vk::PhysicalDevice::null(), device: None, _entry: entry, instance, kept: !keyboard };
        let wayland = ash::khr::wayland_surface::Instance::new(&this._entry, &this.instance);
        let info = vk::WaylandSurfaceCreateInfoKHR::default().display(display.cast()).surface(surface.cast());
        this.surface = wayland.create_wayland_surface(&info, None).map_err(vk_err("vkCreateWaylandSurfaceKHR"))?;
        // With the last surface MangoHud (0.8.4) destroys its keyboard without looking whether it has one, and
        // crashes. On a desktop without a keyboard a second surface, never used nor destroyed, keeps it from that.
        if this.kept {
            wayland.create_wayland_surface(&info, None).map_err(vk_err("vkCreateWaylandSurfaceKHR"))?;
            end_before_mangohud();
        }
        let family = this.pick_device()?;
        let size = |(w, h): (i32, i32)| (w.max(1) as u32, h.max(1) as u32);
        this.create_device(family, size(frame), size(window))?;
        this.recreate_swapchain()?;
        Ok(this)
    }

    /// Prefer a discrete GPU, which is the one games are rendered on.
    unsafe fn pick_device(&mut self) -> Result<u32, String> {
        let mut best: Option<(u32, vk::PhysicalDevice, u32)> = None;
        for pd in self.instance.enumerate_physical_devices().map_err(vk_err("list GPUs"))? {
            let has_swapchain = self.instance.enumerate_device_extension_properties(pd).unwrap_or_default()
                .iter().any(|e| e.extension_name_as_c_str() == Ok(ash::khr::swapchain::NAME));
            if !has_swapchain { continue; }
            let family = self.instance.get_physical_device_queue_family_properties(pd).iter().enumerate()
                .find(|(i, q)| q.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                    && self.surface_fn.get_physical_device_surface_support(pd, *i as u32, self.surface)
                        .unwrap_or(false))
                .map(|(i, _)| i as u32);
            let score = match self.instance.get_physical_device_properties(pd).device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 3,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
                _ => 1,
            };
            if let Some(family) = family {
                if best.is_none_or(|b| score > b.0) { best = Some((score, pd, family)); }
            }
        }
        let (_, pd, family) = best.ok_or("no GPU can present to this Wayland surface")?;
        self.physical = pd;
        Ok(family)
    }

    unsafe fn create_device(&mut self, family: u32, frame: (u32, u32), want: (u32, u32)) -> Result<(), String> {
        let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
        let exts = [ash::khr::swapchain::NAME.as_ptr()];
        let raw = self.instance.create_device(self.physical, &vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues).enabled_extension_names(&exts), None).map_err(vk_err("vkCreateDevice"))?;
        let swapchain_fn = ash::khr::swapchain::Device::new(&self.instance, &raw);
        let queue = raw.get_device_queue(family, 0);
        // Null handles are valid to destroy, so a half-built device is still dropped cleanly.
        let d = self.device.insert(Device {
            raw, swapchain_fn, queue, pool: vk::CommandPool::null(), cmd: vk::CommandBuffer::null(),
            fence: vk::Fence::null(), acquired: vk::Semaphore::null(), staging: vk::Buffer::null(),
            staging_mem: vk::DeviceMemory::null(), staging_ptr: std::ptr::null_mut(),
            frame: vk::Image::null(), frame_mem: vk::DeviceMemory::null(), frame_size: frame,
            loaded: false, pending: false, swapchain: vk::SwapchainKHR::null(), images: vec![],
            rendered: vec![], extent: vk::Extent2D::default(), want, stale: true,
            #[cfg(test)]
            presented: vec![],
            #[cfg(test)]
            bgra: false,
        });
        d.pool = d.raw.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER), None).map_err(vk_err("command pool"))?;
        d.cmd = d.raw.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default()
            .command_pool(d.pool).command_buffer_count(1)).map_err(vk_err("command buffer"))?[0];
        d.fence = d.raw.create_fence(&vk::FenceCreateInfo::default()
            .flags(vk::FenceCreateFlags::SIGNALED), None).map_err(vk_err("fence"))?;
        d.acquired = d.raw.create_semaphore(&Default::default(), None).map_err(vk_err("semaphore"))?;

        let memory = self.instance.get_physical_device_memory_properties(self.physical);
        let find = |req: &vk::MemoryRequirements, flags: vk::MemoryPropertyFlags| {
            (0..memory.memory_type_count).find(|&i| req.memory_type_bits & (1 << i) != 0
                && memory.memory_types[i as usize].property_flags.contains(flags))
                .ok_or("no suitable GPU memory type")
        };
        let bytes = frame.0 as u64 * frame.1 as u64 * 4;
        d.staging = d.raw.create_buffer(&vk::BufferCreateInfo::default().size(bytes)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC), None).map_err(vk_err("staging buffer"))?;
        let req = d.raw.get_buffer_memory_requirements(d.staging);
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        d.staging_mem = d.raw.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size)
            .memory_type_index(find(&req, host)?), None).map_err(vk_err("staging memory"))?;
        d.raw.bind_buffer_memory(d.staging, d.staging_mem, 0).map_err(vk_err("bind staging"))?;
        d.staging_ptr = d.raw.map_memory(d.staging_mem, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
            .map_err(vk_err("map staging"))?.cast();

        d.frame = d.raw.create_image(&vk::ImageCreateInfo::default().image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8G8B8A8_UNORM)
            .extent(vk::Extent3D { width: frame.0, height: frame.1, depth: 1 })
            .mip_levels(1).array_layers(1).samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC), None)
            .map_err(vk_err("frame image"))?;
        let req = d.raw.get_image_memory_requirements(d.frame);
        d.frame_mem = d.raw.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size)
            .memory_type_index(find(&req, vk::MemoryPropertyFlags::DEVICE_LOCAL)?), None)
            .map_err(vk_err("frame memory"))?;
        d.raw.bind_image_memory(d.frame, d.frame_mem, 0).map_err(vk_err("bind frame"))
    }

    unsafe fn recreate_swapchain(&mut self) -> Result<(), String> {
        let (sf, pd, surface) = (&self.surface_fn, self.physical, self.surface);
        let d = self.device.as_mut().ok_or("no device")?;
        let caps = sf.get_physical_device_surface_capabilities(pd, surface).map_err(vk_err("surface caps"))?;
        let formats = sf.get_physical_device_surface_formats(pd, surface).map_err(vk_err("surface formats"))?;
        let modes = sf.get_physical_device_surface_present_modes(pd, surface).map_err(vk_err("present modes"))?;
        // UNORM on both sides: guest pixels are already sRGB-encoded.
        let format = formats.iter()
            .find(|f| matches!(f.format, vk::Format::B8G8R8A8_UNORM | vk::Format::R8G8B8A8_UNORM)
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
            .ok_or("no 8-bit UNORM surface format")?;
        // Mailbox does not stall when the window is hidden; FIFO is the guaranteed fallback.
        let mode = if modes.contains(&vk::PresentModeKHR::MAILBOX) { vk::PresentModeKHR::MAILBOX }
            else { vk::PresentModeKHR::FIFO };
        let mut usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::COLOR_ATTACHMENT;
        if cfg!(test) { usage |= vk::ImageUsageFlags::TRANSFER_SRC; }
        if !caps.supported_usage_flags.contains(usage) { return Err("swapchain images cannot be blitted to".into()); }
        let extent = if caps.current_extent.width != u32::MAX { caps.current_extent } else {
            vk::Extent2D {
                width: d.want.0.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                height: d.want.1.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
            }
        };
        let mut count = caps.min_image_count.max(3);
        if caps.max_image_count > 0 { count = count.min(caps.max_image_count); }
        let alpha = if caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::OPAQUE) {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        } else { vk::CompositeAlphaFlagsKHR::INHERIT };
        d.raw.device_wait_idle().map_err(vk_err("wait idle"))?;
        let old = d.swapchain;
        let new = d.swapchain_fn.create_swapchain(&vk::SwapchainCreateInfoKHR::default().surface(surface)
            .min_image_count(count).image_format(format.format).image_color_space(format.color_space)
            .image_extent(extent).image_array_layers(1).image_usage(usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE).pre_transform(caps.current_transform)
            .composite_alpha(alpha).present_mode(mode).clipped(true).old_swapchain(old), None)
            .map_err(vk_err("vkCreateSwapchainKHR"))?;
        d.destroy_swapchain();
        d.swapchain = new;
        d.images = d.swapchain_fn.get_swapchain_images(new).map_err(vk_err("swapchain images"))?;
        for _ in 0..d.images.len() {
            d.rendered.push(d.raw.create_semaphore(&Default::default(), None).map_err(vk_err("semaphore"))?);
        }
        d.extent = extent;
        #[cfg(test)]
        { d.bgra = format.format == vk::Format::B8G8R8A8_UNORM; }
        d.stale = false;
        Ok(())
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        if let Some(d) = self.device.as_mut() {
            d.want = (w.max(1) as u32, h.max(1) as u32);
            d.stale = true;
        }
    }

    /// Read one published RGBA frame. Ok(false): it was missing or short, keep the previous one.
    pub fn load(&mut self, path: &Path) -> Result<bool, String> {
        let d = self.device.as_mut().ok_or("no device")?;
        let Ok(mut file) = std::fs::File::open(path) else { return Ok(false) };
        let bytes = d.frame_size.0 as usize * d.frame_size.1 as usize * 4;
        // A native buffer shown in place ends on a page boundary.
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if len < bytes as u64 || len - bytes as u64 >= 4096 { return Ok(false); }
        unsafe {
            // The GPU may still be reading the previous upload.
            d.raw.wait_for_fences(&[d.fence], true, FENCE_TIMEOUT_NS).map_err(vk_err("wait for GPU"))?;
            let staging = std::slice::from_raw_parts_mut(d.staging_ptr, bytes);
            if file.read_exact(staging).is_err() { return Ok(false); }
        }
        d.pending = true;
        Ok(true)
    }

    /// Present the latest loaded frame. Ok(false): nothing was shown, try again later.
    pub fn present(&mut self) -> Result<bool, String> {
        unsafe {
            if self.device.as_ref().is_some_and(|d| d.stale) { self.recreate_swapchain()?; }
            let d = self.device.as_mut().ok_or("no device")?;
            if !d.loaded && !d.pending { return Ok(false); }
            d.raw.wait_for_fences(&[d.fence], true, FENCE_TIMEOUT_NS).map_err(vk_err("wait for GPU"))?;
            let index = match d.swapchain_fn.acquire_next_image(
                d.swapchain, ACQUIRE_TIMEOUT_NS, d.acquired, vk::Fence::null()) {
                Ok((index, suboptimal)) => { d.stale |= suboptimal; index }
                Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => return Ok(false),
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => { d.stale = true; return Ok(false); }
                Err(e) => return Err(format!("vkAcquireNextImageKHR: {e}")),
            };
            #[cfg(test)]
            let dump = d.begin_dump(index as usize);
            d.record(d.images[index as usize]).map_err(vk_err("record frame"))?;
            let (wait, done, cmds) = ([d.acquired], [d.rendered[index as usize]], [d.cmd]);
            d.raw.reset_fences(&[d.fence]).map_err(vk_err("reset fence"))?;
            d.raw.queue_submit(d.queue, &[vk::SubmitInfo::default().wait_semaphores(&wait)
                .wait_dst_stage_mask(&[vk::PipelineStageFlags::TRANSFER]).command_buffers(&cmds)
                .signal_semaphores(&done)], d.fence).map_err(vk_err("vkQueueSubmit"))?;
            d.loaded = true;
            d.pending = false;
            #[cfg(test)]
            if dump { d.finish_dump(); }
            match d.swapchain_fn.queue_present(d.queue, &vk::PresentInfoKHR::default().wait_semaphores(&done)
                .swapchains(&[d.swapchain]).image_indices(&[index])) {
                Ok(suboptimal) => { d.stale |= suboptimal; Ok(true) }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => { d.stale = true; Ok(false) }
                Err(e) => Err(format!("vkQueuePresentKHR: {e}")),
            }
        }
    }
}

impl Device {
    unsafe fn record(&self, target: vk::Image) -> Result<(), vk::Result> {
        use vk::{AccessFlags as A, ImageLayout as L, PipelineStageFlags as S};
        let barrier = |image, src, dst, from, to, src_stage, dst_stage| {
            let b = vk::ImageMemoryBarrier::default().image(image).src_access_mask(src).dst_access_mask(dst)
                .old_layout(from).new_layout(to)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED).dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 });
            self.raw.cmd_pipeline_barrier(self.cmd, src_stage, dst_stage, vk::DependencyFlags::empty(), &[], &[], &[b]);
        };
        let layers = vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0, base_array_layer: 0, layer_count: 1 };
        let (fw, fh) = self.frame_size;
        self.raw.begin_command_buffer(self.cmd, &vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT))?;
        #[cfg(test)]
        if !self.pending && self.presented.is_empty() && std::env::var_os("ALR_TEST_OVERLAY_DUMP").is_some() {
            // The image still holds its last presented pixels, overlay included.
            barrier(target, A::empty(), A::TRANSFER_READ, L::PRESENT_SRC_KHR, L::TRANSFER_SRC_OPTIMAL,
                S::TRANSFER, S::TRANSFER);
            self.raw.cmd_copy_image_to_buffer(self.cmd, target, L::TRANSFER_SRC_OPTIMAL, self.staging,
                &[vk::BufferImageCopy::default().image_subresource(layers).image_extent(self.extent.into())]);
        }
        if self.pending {
            // UNDEFINED discards the old contents, all of which are overwritten.
            barrier(self.frame, A::TRANSFER_READ, A::TRANSFER_WRITE, L::UNDEFINED, L::TRANSFER_DST_OPTIMAL,
                S::TRANSFER, S::TRANSFER);
            self.raw.cmd_copy_buffer_to_image(self.cmd, self.staging, self.frame, L::TRANSFER_DST_OPTIMAL,
                &[vk::BufferImageCopy::default().image_subresource(layers)
                    .image_extent(vk::Extent3D { width: fw, height: fh, depth: 1 })]);
            barrier(self.frame, A::TRANSFER_WRITE, A::TRANSFER_READ, L::TRANSFER_DST_OPTIMAL,
                L::TRANSFER_SRC_OPTIMAL, S::TRANSFER, S::TRANSFER);
        }
        barrier(target, A::empty(), A::TRANSFER_WRITE, L::UNDEFINED, L::TRANSFER_DST_OPTIMAL, S::TRANSFER, S::TRANSFER);
        let corner = |w: u32, h: u32| [vk::Offset3D::default(), vk::Offset3D { x: w as i32, y: h as i32, z: 1 }];
        self.raw.cmd_blit_image(self.cmd, self.frame, L::TRANSFER_SRC_OPTIMAL, target, L::TRANSFER_DST_OPTIMAL,
            &[vk::ImageBlit { src_subresource: layers, src_offsets: corner(fw, fh),
                dst_subresource: layers, dst_offsets: corner(self.extent.width, self.extent.height) }],
            vk::Filter::LINEAR);
        barrier(target, A::TRANSFER_WRITE, A::empty(), L::TRANSFER_DST_OPTIMAL, L::PRESENT_SRC_KHR,
            S::TRANSFER, S::BOTTOM_OF_PIPE);
        self.raw.end_command_buffer(self.cmd)
    }

    /// Test only: read back what an earlier present left in this image, once, on an idle redraw
    /// (the staging buffer is free then). An empty `presented` list tells `record` to copy.
    #[cfg(test)]
    fn begin_dump(&mut self, index: usize) -> bool {
        if std::env::var_os("ALR_TEST_OVERLAY_DUMP").is_none() { return false; }
        if self.presented.len() != self.images.len() { self.presented = vec![0; self.images.len()]; }
        self.presented[index] += 1;
        let fits = self.extent.width * self.extent.height <= self.frame_size.0 * self.frame_size.1;
        let dump = !self.pending && fits && self.presented[index] > 1;
        if dump { self.presented.clear(); }
        dump
    }

    #[cfg(test)]
    unsafe fn finish_dump(&mut self) {
        let _ = self.raw.wait_for_fences(&[self.fence], true, FENCE_TIMEOUT_NS);
        let (w, h) = (self.extent.width, self.extent.height);
        let px = std::slice::from_raw_parts(self.staging_ptr, (w * h * 4) as usize);
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for p in px.chunks_exact(4) {
            out.extend(if self.bgra { [p[2], p[1], p[0]] } else { [p[0], p[1], p[2]] });
        }
        std::fs::write(std::env::var_os("ALR_TEST_OVERLAY_DUMP").unwrap(), out).unwrap();
    }

    unsafe fn destroy_swapchain(&mut self) {
        for s in self.rendered.drain(..) { self.raw.destroy_semaphore(s, None); }
        self.images.clear();
        if self.swapchain != vk::SwapchainKHR::null() {
            self.swapchain_fn.destroy_swapchain(self.swapchain, None);
            self.swapchain = vk::SwapchainKHR::null();
        }
    }
}

impl Drop for GpuPresenter {
    fn drop(&mut self) {
        unsafe {
            if let Some(mut d) = self.device.take() {
                let _ = d.raw.device_wait_idle();
                d.destroy_swapchain();
                d.raw.destroy_semaphore(d.acquired, None);
                d.raw.destroy_fence(d.fence, None);
                d.raw.destroy_command_pool(d.pool, None);
                d.raw.destroy_buffer(d.staging, None);
                d.raw.free_memory(d.staging_mem, None);
                d.raw.destroy_image(d.frame, None);
                d.raw.free_memory(d.frame_mem, None);
                d.raw.destroy_device(None);
            }
            self.surface_fn.destroy_surface(self.surface, None);
            if !self.kept { self.instance.destroy_instance(None); }
        }
    }
}
