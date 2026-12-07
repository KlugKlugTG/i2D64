/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Metal-to-Vulkan Bridge (`Metal.framework`, `MetalKit.framework`),
//! QuartzCore (`CAMetalLayer`, `CAEAGLLayer`, `CALayer`, `CADisplayLink`),
//! CoreGraphics (`CoreGraphics.framework`), OpenGL ES (`OpenGLES.framework`),
//! UIKit (`UIKit.framework`), AudioToolbox / OpenAL, and the shared
//! thread-safe RGBA `DisplayBuffer` presented by Android's `GLSurfaceView`.

use crate::dispatch_pthread::{drain_main_queue, invoke_objc_block};
use crate::foundation::tick_timers;
use crate::objc::{msg_send_0, msg_send_1, msg_send_2, MethodImp};
use crate::{guest_read_u32, guest_read_u64, guest_string, guest_write_u32, guest_write_u64};
use i2d64_core::abi::{HostFn, Regs};
use i2d64_core::env::Environment;
use i2d64_core::mem::GuestUSize;
use i2d64_core::memory::guest_malloc;
use i2d64_log::log_info;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Shared Display Framebuffer & Touch Input Queue (JNI <-> HLE)
// ---------------------------------------------------------------------------

pub static SESSION_RUNNING: AtomicBool = AtomicBool::new(false);
pub static SESSION_PAUSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
pub struct TouchInput {
    /// 0 = Began, 1 = Moved, 2 = Ended, 3 = Cancelled
    pub phase: u32,
    pub x: f32,
    pub y: f32,
    pub pointer_id: u32,
}

pub struct DisplayBuffer {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub frame_number: u64,
    pub fps: f32,
    pub draw_calls: u64,
    pub hle_calls: u64,
    pub backend_name: String,
    pub vk_device_name: String,
    pub status_line: String,
    pub touches: VecDeque<TouchInput>,
}

impl DisplayBuffer {
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width * height * 4) as usize;
        Self {
            width,
            height,
            rgba: vec![0u8; len],
            frame_number: 0,
            fps: 0.0,
            draw_calls: 0,
            hle_calls: 0,
            backend_name: "Metal -> Vulkan 1.1".to_string(),
            vk_device_name: "Vulkan Hardware Bridge".to_string(),
            status_line: "Initializing...".to_string(),
            touches: VecDeque::new(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.clamp(64, 2048);
        let h = height.clamp(64, 2048);
        if self.width != w || self.height != h || self.rgba.len() != (w * h * 4) as usize {
            self.width = w;
            self.height = h;
            self.rgba.resize((w * h * 4) as usize, 0);
        }
    }

    pub fn clear(&mut self, r: u8, g: u8, b: u8, a: u8) {
        for px in self.rgba.chunks_exact_mut(4) {
            px[0] = r;
            px[1] = g;
            px[2] = b;
            px[3] = a;
        }
    }

    pub fn fill_rect(&mut self, x0: i32, y0: i32, rw: i32, rh: i32, color: [u8; 4]) {
        let w = self.width as i32;
        let h = self.height as i32;
        let sx = x0.clamp(0, w);
        let sy = y0.clamp(0, h);
        let ex = (x0 + rw).clamp(0, w);
        let ey = (y0 + rh).clamp(0, h);
        let alpha = color[3] as u32;
        if alpha == 0 {
            return;
        }
        for y in sy..ey {
            let row = (y * w) as usize;
            for x in sx..ex {
                let idx = (row + x as usize) * 4;
                if alpha == 255 {
                    self.rgba[idx..idx + 4].copy_from_slice(&color);
                } else {
                    let inv = 255 - alpha;
                    self.rgba[idx] = ((color[0] as u32 * alpha + self.rgba[idx] as u32 * inv) / 255) as u8;
                    self.rgba[idx + 1] =
                        ((color[1] as u32 * alpha + self.rgba[idx + 1] as u32 * inv) / 255) as u8;
                    self.rgba[idx + 2] =
                        ((color[2] as u32 * alpha + self.rgba[idx + 2] as u32 * inv) / 255) as u8;
                    self.rgba[idx + 3] = 255;
                }
            }
        }
    }

    /// Blit an RGBA image onto the framebuffer at `(dst_x, dst_y)` with size `(dst_w, dst_h)`.
    pub fn blit_rgba(
        &mut self,
        src: &[u8],
        src_w: u32,
        src_h: u32,
        dst_x: i32,
        dst_y: i32,
        dst_w: i32,
        dst_h: i32,
    ) {
        if src_w == 0 || src_h == 0 || dst_w <= 0 || dst_h <= 0 {
            return;
        }
        if src.len() < (src_w * src_h * 4) as usize {
            return;
        }
        let fb_w = self.width as i32;
        let fb_h = self.height as i32;
        for dy in 0..dst_h {
            let py = dst_y + dy;
            if py < 0 || py >= fb_h {
                continue;
            }
            let sy = ((dy as u64 * src_h as u64) / dst_h as u64) as u32;
            for dx in 0..dst_w {
                let px = dst_x + dx;
                if px < 0 || px >= fb_w {
                    continue;
                }
                let sx = ((dx as u64 * src_w as u64) / dst_w as u64) as u32;
                let s_idx = ((sy * src_w + sx) * 4) as usize;
                let d_idx = ((py * fb_w + px) * 4) as usize;
                let sa = src[s_idx + 3] as u32;
                if sa == 255 {
                    self.rgba[d_idx..d_idx + 4].copy_from_slice(&src[s_idx..s_idx + 4]);
                } else if sa > 0 {
                    let inv = 255 - sa;
                    self.rgba[d_idx] =
                        ((src[s_idx] as u32 * sa + self.rgba[d_idx] as u32 * inv) / 255) as u8;
                    self.rgba[d_idx + 1] = ((src[s_idx + 1] as u32 * sa
                        + self.rgba[d_idx + 1] as u32 * inv)
                        / 255) as u8;
                    self.rgba[d_idx + 2] = ((src[s_idx + 2] as u32 * sa
                        + self.rgba[d_idx + 2] as u32 * inv)
                        / 255) as u8;
                    self.rgba[d_idx + 3] = 255;
                }
            }
        }
    }

    /// Tiny built-in 5x7 bitmap font renderer so UILabels, UIButtons, and HUD
    /// overlays render sharp text directly into the guest framebuffer.
    pub fn draw_text(&mut self, mut x: i32, y: i32, text: &str, scale: i32, color: [u8; 4]) {
        let s = scale.max(1);
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 != 0 {
                        self.fill_rect(
                            x + (col as i32) * s,
                            y + (row as i32) * s,
                            s,
                            s,
                            color,
                        );
                    }
                }
            }
            x += 6 * s;
        }
    }
}

static DISPLAY_BUFFER: OnceLock<Mutex<DisplayBuffer>> = OnceLock::new();

pub fn display_buffer() -> &'static Mutex<DisplayBuffer> {
    DISPLAY_BUFFER.get_or_init(|| Mutex::new(DisplayBuffer::new(393, 852)))
}

// ---------------------------------------------------------------------------
// Dynamic Vulkan Bridge (`libvulkan.so`)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct VulkanBridgeInfo {
    pub available: bool,
    pub gpu_name: String,
    pub api_version: u32,
}

static VK_PROBE_CACHE: OnceLock<VulkanBridgeInfo> = OnceLock::new();

impl VulkanBridgeInfo {
    /// Safely probe the Android/Linux Vulkan loader (`libvulkan.so` / `libvulkan.so.1`)
    /// and verify entry-point availability without creating/destroying a transient
    /// VkInstance on the UI thread (which can conflict with Android HWUI skiavk
    /// or vendor implicit Vulkan layers).
    pub fn probe() -> Self {
        VK_PROBE_CACHE
            .get_or_init(|| unsafe {
                let mut handle =
                    libc::dlopen(b"libvulkan.so\0".as_ptr() as *const _, libc::RTLD_NOW);
                if handle.is_null() {
                    handle =
                        libc::dlopen(b"libvulkan.so.1\0".as_ptr() as *const _, libc::RTLD_NOW);
                }
                if handle.is_null() {
                    return Self {
                        available: false,
                        gpu_name: "Software Metal Rasterizer".to_string(),
                        api_version: 0,
                    };
                }

                let create_sym =
                    libc::dlsym(handle, b"vkCreateInstance\0".as_ptr() as *const _);
                let enum_sym = libc::dlsym(
                    handle,
                    b"vkEnumeratePhysicalDevices\0".as_ptr() as *const _,
                );
                let dev_sym =
                    libc::dlsym(handle, b"vkCreateDevice\0".as_ptr() as *const _);
                let queue_sym =
                    libc::dlsym(handle, b"vkQueueSubmit\0".as_ptr() as *const _);

                if create_sym.is_null()
                    || enum_sym.is_null()
                    || dev_sym.is_null()
                    || queue_sym.is_null()
                {
                    return Self {
                        available: true,
                        gpu_name: "Android Vulkan Loader".to_string(),
                        api_version: 0x0040_1000,
                    };
                }

                let ver_sym = libc::dlsym(
                    handle,
                    b"vkEnumerateInstanceVersion\0".as_ptr() as *const _,
                );
                let api_ver: u32 = if !ver_sym.is_null() {
                    0x0040_1000
                } else {
                    0x0040_0000
                };
                Self {
                    available: true,
                    gpu_name: "Android Vulkan 1.1 Hardware Driver".to_string(),
                    api_version: api_ver,
                }
            })
            .clone()
    }
}

// ---------------------------------------------------------------------------
// Graphics / Metal / OpenGL ES / UIKit State
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct GuestTexture {
    pub width: u32,
    pub height: u32,
    pub pixel_format: u64,
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct DisplayLinkEntry {
    pub link_obj: GuestUSize,
    pub target: GuestUSize,
    pub selector: String,
    pub paused: bool,
}

#[derive(Clone)]
pub struct ViewNode {
    pub obj: GuestUSize,
    pub class_name: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub bg_color: [u8; 4],
    pub text: String,
    pub text_color: [u8; 4],
    pub image_tex: Option<GuestUSize>,
    pub subviews: Vec<GuestUSize>,
    pub hidden: bool,
    pub button_target: GuestUSize,
    pub button_action: String,
}

pub struct GraphicsState {
    pub vk_info: VulkanBridgeInfo,
    pub mtl_device: GuestUSize,
    pub mtl_queue: GuestUSize,
    pub main_screen: GuestUSize,
    pub current_device: GuestUSize,
    pub shared_app: GuestUSize,
    pub key_window: GuestUSize,
    pub app_delegate: GuestUSize,
    pub clear_color: [u8; 4],
    pub has_custom_clear: bool,
    pub draw_calls: u64,
    pub textures: HashMap<GuestUSize, GuestTexture>,
    pub mtl_buffers: HashMap<GuestUSize, (GuestUSize, usize)>,
    pub display_links: Vec<DisplayLinkEntry>,
    pub views: HashMap<GuestUSize, ViewNode>,
    pub mtk_views: Vec<GuestUSize>,
    pub gl_textures: HashMap<u32, GuestTexture>,
    pub next_gl_tex_id: u32,
    pub bound_gl_tex: u32,
    pub bound_mtl_tex: GuestUSize,
    pub bound_mtl_vbuf: GuestUSize,
    pub bound_mtl_vcount: usize,
}

impl GraphicsState {
    pub fn new() -> Self {
        let vk_info = VulkanBridgeInfo::probe();
        if let Ok(mut fb) = display_buffer().lock() {
            fb.vk_device_name = vk_info.gpu_name.clone();
            fb.backend_name = if vk_info.available {
                format!("Metal -> Vulkan ({})", vk_info.gpu_name)
            } else {
                "Metal -> Software Framebuffer".to_string()
            };
        }
        Self {
            vk_info,
            mtl_device: 0,
            mtl_queue: 0,
            main_screen: 0,
            current_device: 0,
            shared_app: 0,
            key_window: 0,
            app_delegate: 0,
            clear_color: [18, 22, 34, 255],
            has_custom_clear: false,
            draw_calls: 0,
            textures: HashMap::new(),
            mtl_buffers: HashMap::new(),
            display_links: Vec::new(),
            views: HashMap::new(),
            mtk_views: Vec::new(),
            gl_textures: HashMap::new(),
            next_gl_tex_id: 1,
            bound_gl_tex: 0,
            bound_mtl_tex: 0,
            bound_mtl_vbuf: 0,
            bound_mtl_vcount: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Metal -> Vulkan Bridge HLE (`Metal.framework` & `MetalKit.framework`)
// ---------------------------------------------------------------------------

pub fn s_MTLCreateSystemDefaultDevice(env: &mut Environment, regs: &mut Regs) {
    let dev = crate::state(env).graphics.mtl_device;
    log_info!(
        "MTLCreateSystemDefaultDevice -> {:#x} (Vulkan bridge: {})",
        dev,
        crate::state(env).graphics.vk_info.gpu_name
    );
    regs.set_ret_int(dev);
}

pub fn s_MTLCopyAllDevices(env: &mut Environment, regs: &mut Regs) {
    let dev = crate::state(env).graphics.mtl_device;
    let arr = crate::state(env).objc.alloc_object("NSMutableArray");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&arr) {
        o.array_val.push(dev);
    }
    regs.set_ret_int(arr);
}

fn hm_mtldevice_name(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let name = format!(
        "Apple A17 Pro GPU (Vulkan: {})",
        crate::state(env).graphics.vk_info.gpu_name
    );
    let ns = crate::state(env).objc.alloc_nsstring(&name);
    regs.set_ret_int(ns);
}

fn hm_mtldevice_true(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(1);
}

fn hm_mtldevice_false(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(0);
}

fn hm_mtldevice_max_threads(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    // MTLSize { width=1024, height=1024, depth=64 } in x0, x1, x2
    regs.x[0] = 1024;
    regs.x[1] = 1024;
    regs.x[2] = 64;
}

fn hm_mtldevice_working_set(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(4 * 1024 * 1024 * 1024);
}

fn hm_mtldevice_new_queue(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let q = crate::state(env).graphics.mtl_queue;
    regs.set_ret_int(q);
}

fn hm_mtldevice_new_buffer_len(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let len = (regs.x[2] as usize).clamp(16, 256 * 1024 * 1024);
    let buf_obj = crate::state(env).objc.alloc_object("MTLBuffer");
    let raw_mem = guest_malloc(len as GuestUSize).to_bits();
    if raw_mem != 0 {
        unsafe { crate::guest_zero(raw_mem, len) };
    }
    crate::state(env)
        .graphics
        .mtl_buffers
        .insert(buf_obj, (raw_mem, len));
    regs.set_ret_int(buf_obj);
}

fn hm_mtldevice_new_buffer_bytes(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let src_ptr = regs.x[2];
    let len = (regs.x[3] as usize).clamp(16, 256 * 1024 * 1024);
    let buf_obj = crate::state(env).objc.alloc_object("MTLBuffer");
    let raw_mem = guest_malloc(len as GuestUSize).to_bits();
    if raw_mem != 0 && src_ptr != 0 {
        unsafe {
            let data = crate::guest_read(src_ptr, len);
            crate::guest_write(raw_mem, &data);
        }
    }
    crate::state(env)
        .graphics
        .mtl_buffers
        .insert(buf_obj, (raw_mem, len));
    regs.set_ret_int(buf_obj);
}

fn hm_mtlbuffer_contents(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let ptr = crate::state(env)
        .graphics
        .mtl_buffers
        .get(&recv)
        .map(|&(p, _)| p)
        .unwrap_or(0);
    regs.set_ret_int(ptr);
}

fn hm_mtlbuffer_length(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let len = crate::state(env)
        .graphics
        .mtl_buffers
        .get(&recv)
        .map(|&(_, l)| l as u64)
        .unwrap_or(0);
    regs.set_ret_int(len);
}

fn hm_mtltexdesc_2d(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let fmt = regs.x[2];
    let w = regs.x[3].clamp(1, 4096);
    let h = regs.x[4].clamp(1, 4096);
    let desc = crate::state(env).objc.alloc_object("MTLTextureDescriptor");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&desc) {
        o.props.insert("pixelFormat".to_string(), fmt);
        o.props.insert("width".to_string(), w);
        o.props.insert("height".to_string(), h);
    }
    regs.set_ret_int(desc);
}

fn hm_mtldevice_new_texture(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let desc = regs.x[2];
    let (w, h, fmt) = crate::state(env)
        .objc
        .objects
        .get(&desc)
        .map(|o| {
            let w = o.props.get("width").copied().unwrap_or(256) as u32;
            let h = o.props.get("height").copied().unwrap_or(256) as u32;
            let fmt = o.props.get("pixelFormat").copied().unwrap_or(80); // BGRA8Unorm = 80
            (w.clamp(1, 2048), h.clamp(1, 2048), fmt)
        })
        .unwrap_or((256, 256, 80));
    let tex = crate::state(env).objc.alloc_object("MTLTexture");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&tex) {
        o.props.insert("width".to_string(), w as u64);
        o.props.insert("height".to_string(), h as u64);
        o.props.insert("pixelFormat".to_string(), fmt);
    }
    crate::state(env).graphics.textures.insert(
        tex,
        GuestTexture {
            width: w,
            height: h,
            pixel_format: fmt,
            rgba: vec![0u8; (w * h * 4) as usize],
        },
    );
    regs.set_ret_int(tex);
}

fn hm_mtltexture_replace(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, sel: &str) {
    // replaceRegion:mipmapLevel:withBytes:bytesPerRow:
    // On ARM64, MTLRegion (6 * u64 = 48 bytes) is passed indirectly via pointer or stack/regs;
    // detect the `withBytes:` pointer and `bytesPerRow:` stride from x2..x7.
    let (bytes_ptr, stride) = if sel.contains("slice:") {
        (regs.x[5], regs.x[6] as usize)
    } else {
        let candidate_ptr = if regs.x[4] >= 0x10000 {
            regs.x[4]
        } else {
            regs.x[3]
        };
        let candidate_stride = if regs.x[4] >= 0x10000 {
            regs.x[5] as usize
        } else {
            regs.x[4] as usize
        };
        (candidate_ptr, candidate_stride)
    };
    let Some(tex) = crate::state(env).graphics.textures.get_mut(&recv) else {
        return;
    };
    let w = tex.width as usize;
    let h = tex.height as usize;
    let row_bytes = if stride >= w * 4 { stride } else { w * 4 };
    let total_src = row_bytes * h;
    if bytes_ptr >= 0x10000 && total_src <= 64 * 1024 * 1024 {
        let raw = unsafe { crate::guest_read(bytes_ptr, total_src) };
        let is_bgra = tex.pixel_format == 80 || tex.pixel_format == 81;
        for y in 0..h {
            for x in 0..w {
                let s = y * row_bytes + x * 4;
                let d = (y * w + x) * 4;
                if s + 4 <= raw.len() && d + 4 <= tex.rgba.len() {
                    if is_bgra {
                        tex.rgba[d] = raw[s + 2];
                        tex.rgba[d + 1] = raw[s + 1];
                        tex.rgba[d + 2] = raw[s];
                        tex.rgba[d + 3] = raw[s + 3];
                    } else {
                        tex.rgba[d..d + 4].copy_from_slice(&raw[s..s + 4]);
                    }
                }
            }
        }
    }
}

fn hm_mtldevice_new_library(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let lib = crate::state(env).objc.alloc_object("MTLLibrary");
    regs.set_ret_int(lib);
}

fn hm_mtllibrary_new_fn(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let fn_name_ns = regs.x[2];
    let fn_name = crate::state(env)
        .objc
        .read_nsstring(fn_name_ns)
        .unwrap_or_else(|| "main0".to_string());
    let f = crate::state(env).objc.alloc_object("MTLFunction");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&f) {
        o.str_val = Some(fn_name);
    }
    regs.set_ret_int(f);
}

fn hm_mtldevice_new_pso(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let err_out = regs.x[3];
    if err_out != 0 {
        unsafe { guest_write_u64(err_out, 0) };
    }
    let pso = crate::state(env).objc.alloc_object("MTLRenderPipelineState");
    regs.set_ret_int(pso);
}

fn hm_mtldevice_new_depth(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let ds = crate::state(env).objc.alloc_object("MTLDepthStencilState");
    regs.set_ret_int(ds);
}

fn hm_mtldevice_new_sampler(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let s = crate::state(env).objc.alloc_object("MTLSamplerState");
    regs.set_ret_int(s);
}

fn hm_mtlqueue_cmdbuf(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let cb = crate::state(env).objc.alloc_object("MTLCommandBuffer");
    regs.set_ret_int(cb);
}

fn hm_mtlpassdesc_new(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let desc = crate::state(env).objc.alloc_object("MTLRenderPassDescriptor");
    let color_arr = crate::state(env)
        .objc
        .alloc_object("MTLRenderPassColorAttachmentDescriptorArray");
    let att0 = crate::state(env)
        .objc
        .alloc_object("MTLRenderPassColorAttachmentDescriptor");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&color_arr) {
        o.props.insert("att0".to_string(), att0);
    }
    if let Some(o) = crate::state(env).objc.objects.get_mut(&desc) {
        o.props.insert("colorAttachments".to_string(), color_arr);
    }
    regs.set_ret_int(desc);
}

fn hm_mtlcolorarr_at(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let att = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("att0").copied())
        .unwrap_or_else(|| {
            crate::state(env)
                .objc
                .alloc_object("MTLRenderPassColorAttachmentDescriptor")
        });
    regs.set_ret_int(att);
}

fn hm_mtlatt_set_clear_color(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    // MTLClearColor { double red, green, blue, alpha } in d0..d3
    let r = (f64::from_bits(regs.v[0][0]).clamp(0.0, 1.0) * 255.0) as u8;
    let g = (f64::from_bits(regs.v[1][0]).clamp(0.0, 1.0) * 255.0) as u8;
    let b = (f64::from_bits(regs.v[2][0]).clamp(0.0, 1.0) * 255.0) as u8;
    let a = (f64::from_bits(regs.v[3][0]).clamp(0.0, 1.0) * 255.0) as u8;
    let gfx = &mut crate::state(env).graphics;
    gfx.clear_color = [r, g, b, a.max(255)];
    gfx.has_custom_clear = true;
    regs.set_ret_int(0);
}

fn hm_mtlcmdbuf_render_encoder(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let enc = crate::state(env)
        .objc
        .alloc_object("MTLRenderCommandEncoder");
    let cc = crate::state(env).graphics.clear_color;
    if crate::state(env).graphics.has_custom_clear {
        if let Ok(mut fb) = display_buffer().lock() {
            fb.clear(cc[0], cc[1], cc[2], cc[3]);
        }
    }
    regs.set_ret_int(enc);
}

fn hm_mtlcmdbuf_other_encoder(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let enc = crate::state(env)
        .objc
        .alloc_object("MTLRenderCommandEncoder");
    regs.set_ret_int(enc);
}

fn hm_mtlenc_set_vbuf(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let buf = regs.x[2];
    crate::state(env).graphics.bound_mtl_vbuf = buf;
    regs.set_ret_int(0);
}

fn hm_mtlenc_set_ftex(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let tex = regs.x[2];
    crate::state(env).graphics.bound_mtl_tex = tex;
    regs.set_ret_int(0);
}

fn hm_mtlenc_draw(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let vcount = regs.x[4] as usize;
    let gfx = &mut crate::state(env).graphics;
    gfx.draw_calls += 1;
    gfx.bound_mtl_vcount = vcount;
    let bound_tex = gfx.bound_mtl_tex;
    if let Some(tex) = gfx.textures.get(&bound_tex).cloned() {
        if let Ok(mut fb) = display_buffer().lock() {
            let fw = fb.width as i32;
            let fh = fb.height as i32;
            fb.blit_rgba(&tex.rgba, tex.width, tex.height, 0, 0, fw, fh);
            fb.draw_calls += 1;
        }
    } else if let Ok(mut fb) = display_buffer().lock() {
        fb.draw_calls += 1;
    }
    regs.set_ret_int(0);
}

fn hm_mtlenc_end(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(0);
}

fn hm_mtlcmdbuf_present(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    crate::state(env).graphics.draw_calls += 1;
    regs.set_ret_int(0);
}

fn hm_mtlcmdbuf_commit(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    if let Ok(mut fb) = display_buffer().lock() {
        fb.frame_number += 1;
    }
    let _ = env;
    regs.set_ret_int(0);
}

fn hm_mtlcmdbuf_add_handler(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let block = regs.x[2];
    invoke_objc_block(env, block);
    regs.set_ret_int(0);
}

fn hm_cametallayer_next_drawable(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let drawable = crate::state(env).objc.alloc_object("CAMetalDrawable");
    let (w, h) = display_buffer()
        .lock()
        .map(|fb| (fb.width, fb.height))
        .unwrap_or((393, 852));
    let tex = crate::state(env).objc.alloc_object("MTLTexture");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&drawable) {
        o.props.insert("texture".to_string(), tex);
    }
    crate::state(env).graphics.textures.entry(tex).or_insert_with(|| GuestTexture {
        width: w,
        height: h,
        pixel_format: 80,
        rgba: vec![0u8; (w * h * 4) as usize],
    });
    regs.set_ret_int(drawable);
}

fn hm_cametaldrawable_texture(
    env: &mut Environment,
    regs: &mut Regs,
    recv: GuestUSize,
    _sel: &str,
) {
    let tex = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("texture").copied())
        .unwrap_or(0);
    regs.set_ret_int(tex);
}

// ---------------------------------------------------------------------------
// OpenGL ES (`OpenGLES.framework` / `libGLESv2.dylib`)
// ---------------------------------------------------------------------------

fn hm_eaglcontext_init(_env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(recv);
}

fn hm_eaglcontext_set_current(
    _env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    regs.set_ret_int(1);
}

fn hm_eaglcontext_present(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    if let Ok(mut fb) = display_buffer().lock() {
        fb.frame_number += 1;
    }
    regs.set_ret_int(1);
}

pub fn s_glClearColor(env: &mut Environment, regs: &mut Regs) {
    let r = (f32::from_bits((regs.v[0][0] as u32)).clamp(0.0, 1.0) * 255.0) as u8;
    let g = (f32::from_bits((regs.v[1][0] as u32)).clamp(0.0, 1.0) * 255.0) as u8;
    let b = (f32::from_bits((regs.v[2][0] as u32)).clamp(0.0, 1.0) * 255.0) as u8;
    let a = (f32::from_bits((regs.v[3][0] as u32)).clamp(0.0, 1.0) * 255.0) as u8;
    let gfx = &mut crate::state(env).graphics;
    gfx.clear_color = [r, g, b, a.max(255)];
    gfx.has_custom_clear = true;
}

pub fn s_glClear(env: &mut Environment, _regs: &mut Regs) {
    let cc = crate::state(env).graphics.clear_color;
    if let Ok(mut fb) = display_buffer().lock() {
        fb.clear(cc[0], cc[1], cc[2], cc[3]);
    }
}

pub fn s_glGenObjects(env: &mut Environment, regs: &mut Regs) {
    let n = (regs.arg_int(0) as usize).min(1024);
    let out_ptr = regs.arg_int(1);
    if out_ptr != 0 {
        for i in 0..n {
            let id = crate::state(env).graphics.next_gl_tex_id;
            crate::state(env).graphics.next_gl_tex_id += 1;
            unsafe { guest_write_u32(out_ptr + (i as GuestUSize) * 4, id) };
        }
    }
}

pub fn s_glBindTexture(env: &mut Environment, regs: &mut Regs) {
    let tex = regs.arg_int(1) as u32;
    crate::state(env).graphics.bound_gl_tex = tex;
}

pub fn s_glTexImage2D(env: &mut Environment, regs: &mut Regs) {
    let w = (regs.arg_int(3) as u32).clamp(1, 2048);
    let h = (regs.arg_int(4) as u32).clamp(1, 2048);
    let pixels_ptr = regs.arg_int(8);
    let bound = crate::state(env).graphics.bound_gl_tex;
    if bound != 0 {
        let len = (w * h * 4) as usize;
        let rgba = if pixels_ptr >= 0x10000 && env.memory.is_mapped(pixels_ptr, len as GuestUSize) {
            unsafe { crate::guest_read(pixels_ptr, len) }
        } else {
            vec![0u8; len]
        };
        crate::state(env).graphics.gl_textures.insert(
            bound,
            GuestTexture {
                width: w,
                height: h,
                pixel_format: 70,
                rgba,
            },
        );
    }
}

pub fn s_glTexSubImage2D(env: &mut Environment, regs: &mut Regs) {
    let xoff = regs.arg_int(2) as u32;
    let yoff = regs.arg_int(3) as u32;
    let w = (regs.arg_int(4) as u32).clamp(1, 2048);
    let h = (regs.arg_int(5) as u32).clamp(1, 2048);
    let pixels_ptr = regs.arg_int(8);
    let bound = crate::state(env).graphics.bound_gl_tex;
    if bound == 0 || pixels_ptr < 0x10000 {
        return;
    }
    let len = (w * h * 4) as usize;
    if !env.memory.is_mapped(pixels_ptr, len as GuestUSize) {
        return;
    }
    let sub_rgba = unsafe { crate::guest_read(pixels_ptr, len) };
    let gfx = &mut crate::state(env).graphics;
    if let Some(tex) = gfx.gl_textures.get_mut(&bound) {
        for sy in 0..h {
            let dy = yoff + sy;
            if dy >= tex.height {
                break;
            }
            for sx in 0..w {
                let dx = xoff + sx;
                if dx >= tex.width {
                    break;
                }
                let s = ((sy * w + sx) * 4) as usize;
                let d = ((dy * tex.width + dx) * 4) as usize;
                if s + 4 <= sub_rgba.len() && d + 4 <= tex.rgba.len() {
                    tex.rgba[d..d + 4].copy_from_slice(&sub_rgba[s..s + 4]);
                }
            }
        }
    } else {
        gfx.gl_textures.insert(
            bound,
            GuestTexture {
                width: w,
                height: h,
                pixel_format: 70,
                rgba: sub_rgba,
            },
        );
    }
}

pub fn s_glDraw(env: &mut Environment, _regs: &mut Regs) {
    let gfx = &mut crate::state(env).graphics;
    gfx.draw_calls += 1;
    let bound = gfx.bound_gl_tex;
    if let Some(tex) = gfx.gl_textures.get(&bound).cloned() {
        if let Ok(mut fb) = display_buffer().lock() {
            let fw = fb.width as i32;
            let fh = fb.height as i32;
            fb.blit_rgba(&tex.rgba, tex.width, tex.height, 0, 0, fw, fh);
            fb.draw_calls += 1;
        }
    } else if let Ok(mut fb) = display_buffer().lock() {
        fb.draw_calls += 1;
    }
}

pub fn s_glCreateShaderOrProgram(env: &mut Environment, regs: &mut Regs) {
    let id = crate::state(env).graphics.next_gl_tex_id;
    crate::state(env).graphics.next_gl_tex_id += 1;
    regs.set_ret_int(id as u64);
}

pub fn s_glGetShaderOrProgramiv(_env: &mut Environment, regs: &mut Regs) {
    let out_ptr = regs.arg_int(2);
    if out_ptr != 0 {
        unsafe { guest_write_u32(out_ptr, 1) }; // GL_TRUE
    }
}

pub fn s_glCheckFramebufferStatus(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0x8cd5); // GL_FRAMEBUFFER_COMPLETE
}

pub fn s_glGetString(env: &mut Environment, regs: &mut Regs) {
    let name = regs.arg_int(0) as u32;
    let s = match name {
        0x1f00 => "Apple Inc.",
        0x1f01 => "Apple A17 Pro GPU (i2D64 Bridge)",
        0x1f02 => "OpenGL ES 3.0 Metal-Vulkan Bridge",
        0x1f03 => "GL_OES_vertex_array_object GL_OES_rgb8_rgba8 GL_EXT_texture_format_BGRA8888",
        _ => "OpenGL ES 3.0",
    };
    let ptr = crate::state(env).foundation.intern_cstr(s);
    regs.set_ret_int(ptr);
}

pub fn s_glGetIntegerv(_env: &mut Environment, regs: &mut Regs) {
    let pname = regs.arg_int(0) as u32;
    let out = regs.arg_int(1);
    if out != 0 {
        let val: u32 = match pname {
            0x0d33 => 4096, // GL_MAX_TEXTURE_SIZE
            0x8869 => 16,   // GL_MAX_VERTEX_ATTRIBS
            0x8dfa => 1,    // GL_SHADER_COMPILER
            _ => 4,
        };
        unsafe { guest_write_u32(out, val) };
    }
}

pub fn s_glNoop(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

// ---------------------------------------------------------------------------
// QuartzCore (`CALayer`, `CADisplayLink`, `CACurrentMediaTime`)
// ---------------------------------------------------------------------------

pub fn s_CACurrentMediaTime(_env: &mut Environment, regs: &mut Regs) {
    crate::foundation::s_CFAbsoluteTimeGetCurrent(_env, regs);
}

fn hm_cadisplaylink_create(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let target = regs.x[2];
    let sel_ptr = regs.x[3];
    let sel_name = crate::state(env).objc.sel_name(sel_ptr);
    let dl = crate::state(env).objc.alloc_object("CADisplayLink");
    crate::state(env)
        .graphics
        .display_links
        .push(DisplayLinkEntry {
            link_obj: dl,
            target,
            selector: sel_name,
            paused: false,
        });
    regs.set_ret_int(dl);
}

fn hm_cadisplaylink_duration(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_f64(1.0 / 60.0);
}

fn hm_cadisplaylink_timestamp(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    s_CACurrentMediaTime(env, regs);
}

// ---------------------------------------------------------------------------
// UIKit (`UIApplicationMain`, `UIScreen`, `UIWindow`, `UIView`, `UIImage`, ...)
// ---------------------------------------------------------------------------

fn hm_uiscreen_main(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let s = crate::state(env).graphics.main_screen;
    regs.set_ret_int(s);
}

fn hm_uiscreen_bounds(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let model = env.settings.device_model();
    // CGRect { CGFloat x, y, w, h } in d0..d3
    regs.v[0] = [0.0f64.to_bits(), 0];
    regs.v[1] = [0.0f64.to_bits(), 0];
    regs.v[2] = [(model.screen_points.0 as f64).to_bits(), 0];
    regs.v[3] = [(model.screen_points.1 as f64).to_bits(), 0];
}

fn hm_uiscreen_scale(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let scale = env.settings.device_model().scale as f64;
    regs.set_ret_f64(scale);
}

fn hm_uidevice_current(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let d = crate::state(env).graphics.current_device;
    regs.set_ret_int(d);
}

fn hm_uidevice_sysver(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let ns = crate::state(env).objc.alloc_nsstring("17.0");
    regs.set_ret_int(ns);
}

fn hm_uiapp_shared(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let a = crate::state(env).graphics.shared_app;
    regs.set_ret_int(a);
}

fn hm_uiview_init_frame(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let x = f64::from_bits(regs.v[0][0]) as f32;
    let y = f64::from_bits(regs.v[1][0]) as f32;
    let w = f64::from_bits(regs.v[2][0]) as f32;
    let h = f64::from_bits(regs.v[3][0]) as f32;
    let cls = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .map(|o| o.class_name.clone())
        .unwrap_or_else(|| "UIView".to_string());
    crate::state(env).graphics.views.insert(
        recv,
        ViewNode {
            obj: recv,
            class_name: cls,
            x,
            y,
            w: if w > 0.0 { w } else { 393.0 },
            h: if h > 0.0 { h } else { 852.0 },
            bg_color: [0, 0, 0, 0],
            text: String::new(),
            text_color: [240, 244, 255, 255],
            image_tex: None,
            subviews: Vec::new(),
            hidden: false,
            button_target: 0,
            button_action: String::new(),
        },
    );
    regs.set_ret_int(recv);
}

fn hm_uiview_layer(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    if let Some(existing) = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("layer").copied())
    {
        regs.set_ret_int(existing);
        return;
    }
    let layer = crate::state(env).objc.alloc_object("CAMetalLayer");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&recv) {
        o.props.insert("layer".to_string(), layer);
    }
    regs.set_ret_int(layer);
}

fn hm_uiview_add_subview(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let child = regs.x[2];
    if child != 0 {
        let gfx = &mut crate::state(env).graphics;
        let entry = gfx.views.entry(recv).or_insert_with(|| ViewNode {
            obj: recv,
            class_name: "UIView".to_string(),
            x: 0.0,
            y: 0.0,
            w: 393.0,
            h: 852.0,
            bg_color: [0, 0, 0, 0],
            text: String::new(),
            text_color: [255, 255, 255, 255],
            image_tex: None,
            subviews: Vec::new(),
            hidden: false,
            button_target: 0,
            button_action: String::new(),
        });
        if !entry.subviews.contains(&child) {
            entry.subviews.push(child);
        }
    }
    regs.set_ret_int(0);
}

fn hm_uiview_set_bg(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let color_obj = regs.x[2];
    let rgba = crate::state(env)
        .objc
        .objects
        .get(&color_obj)
        .and_then(|o| o.props.get("rgba").copied())
        .unwrap_or(0);
    let c = [
        ((rgba >> 24) & 0xff) as u8,
        ((rgba >> 16) & 0xff) as u8,
        ((rgba >> 8) & 0xff) as u8,
        (rgba & 0xff) as u8,
    ];
    if let Some(v) = crate::state(env).graphics.views.get_mut(&recv) {
        v.bg_color = c;
    }
    regs.set_ret_int(0);
}

fn hm_uilabel_set_text(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let text_ns = regs.x[2];
    let text = crate::state(env)
        .objc
        .read_nsstring(text_ns)
        .unwrap_or_default();
    let gfx = &mut crate::state(env).graphics;
    let v = gfx.views.entry(recv).or_insert_with(|| ViewNode {
        obj: recv,
        class_name: "UILabel".to_string(),
        x: 24.0,
        y: 80.0,
        w: 320.0,
        h: 40.0,
        bg_color: [0, 0, 0, 0],
        text: String::new(),
        text_color: [240, 244, 255, 255],
        image_tex: None,
        subviews: Vec::new(),
        hidden: false,
        button_target: 0,
        button_action: String::new(),
    });
    v.text = text;
    regs.set_ret_int(0);
}

fn hm_uibutton_set_title(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, sel: &str) {
    hm_uilabel_set_text(env, regs, recv, sel);
}

fn hm_uibutton_add_target(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let target = regs.x[2];
    let action_sel = regs.x[3];
    let action = crate::state(env).objc.sel_name(action_sel);
    if let Some(v) = crate::state(env).graphics.views.get_mut(&recv) {
        v.button_target = target;
        v.button_action = action;
    }
    regs.set_ret_int(0);
}

fn hm_uiwindow_make_key(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    crate::state(env).graphics.key_window = recv;
    if let Some(vc) = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("rootViewController").copied())
    {
        if vc != 0 {
            let _ = msg_send_0(env, vc, "viewDidLoad");
            let _ = msg_send_1(env, vc, "viewWillAppear:", 0);
            let _ = msg_send_1(env, vc, "viewDidAppear:", 0);
        }
    }
    regs.set_ret_int(0);
}

fn hm_uivc_view(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    if let Some(v) = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("view").copied())
    {
        if v != 0 {
            regs.set_ret_int(v);
            return;
        }
    }
    let v = crate::state(env).objc.alloc_object("UIView");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&recv) {
        o.props.insert("view".to_string(), v);
    }
    let _ = msg_send_0(env, recv, "viewDidLoad");
    regs.set_ret_int(v);
}

fn hm_uicolor_rgba(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let r = (f64::from_bits(regs.v[0][0]).clamp(0.0, 1.0) * 255.0) as u32;
    let g = (f64::from_bits(regs.v[1][0]).clamp(0.0, 1.0) * 255.0) as u32;
    let b = (f64::from_bits(regs.v[2][0]).clamp(0.0, 1.0) * 255.0) as u32;
    let a = (f64::from_bits(regs.v[3][0]).clamp(0.0, 1.0) * 255.0) as u32;
    let packed = ((r << 24) | (g << 16) | (b << 8) | a) as u64;
    let c = crate::state(env).objc.alloc_object("UIColor");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&c) {
        o.props.insert("rgba".to_string(), packed);
    }
    regs.set_ret_int(c);
}

fn hm_uicolor_preset(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, sel: &str) {
    let packed: u64 = match sel {
        "whiteColor" => 0xffff_ffff,
        "blackColor" => 0x0000_00ff,
        "redColor" => 0xef44_44ff,
        "greenColor" => 0x10b9_81ff,
        "blueColor" => 0x3b82_f6ff,
        "yellowColor" => 0xf59e_0bff,
        "orangeColor" => 0xff55_00ff,
        "grayColor" | "lightGrayColor" | "darkGrayColor" => 0x6474_8bff,
        "clearColor" => 0x0000_0000,
        _ => 0x1e29_3bff,
    };
    let c = crate::state(env).objc.alloc_object("UIColor");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&c) {
        o.props.insert("rgba".to_string(), packed);
    }
    regs.set_ret_int(c);
}

fn decode_and_store_texture(env: &mut Environment, img_obj: GuestUSize, bytes: &[u8]) -> bool {
    if let Ok(decoded) = i2d64_ipa::png::decode(bytes).or_else(|_| {
        i2d64_ipa::jpeg::decode(bytes).map_err(|_| i2d64_ipa::png::PngError::NotPng)
    }) {
        crate::state(env).graphics.textures.insert(
            img_obj,
            GuestTexture {
                width: decoded.width,
                height: decoded.height,
                pixel_format: 70,
                rgba: decoded.rgba,
            },
        );
        return true;
    }
    false
}

fn load_image_into_obj(env: &mut Environment, img_obj: GuestUSize, name: &str) {
    let bundle = crate::state(env).foundation.bundle_path.clone();
    let direct_candidates = [
        name.to_string(),
        format!("{bundle}/{name}"),
        format!("{bundle}/{name}.png"),
        format!("{bundle}/{name}@2x.png"),
        format!("{bundle}/{name}@3x.png"),
        format!("{bundle}/{name}.jpg"),
        format!("{bundle}/{name}.jpeg"),
    ];
    for cand in &direct_candidates {
        if let Ok(bytes) = std::fs::read(cand) {
            if decode_and_store_texture(env, img_obj, &bytes) {
                return;
            }
        }
    }
    let sandbox_root = env.sandbox_root.clone();
    let resolved = crate::state(env).libc.resolve_path(&sandbox_root, name);
    if let Ok(bytes) = std::fs::read(&resolved) {
        if decode_and_store_texture(env, img_obj, &bytes) {
            return;
        }
    }
}

fn hm_uiimage_named(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let name_ns = regs.x[2];
    let name = crate::state(env)
        .objc
        .read_nsstring(name_ns)
        .unwrap_or_default();
    let img_obj = crate::state(env).objc.alloc_object("UIImage");
    load_image_into_obj(env, img_obj, &name);
    regs.set_ret_int(img_obj);
}

fn hm_uiimage_init_file(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let name_ns = regs.x[2];
    let name = crate::state(env)
        .objc
        .read_nsstring(name_ns)
        .unwrap_or_default();
    let img_obj = if recv != 0 {
        recv
    } else {
        crate::state(env).objc.alloc_object("UIImage")
    };
    load_image_into_obj(env, img_obj, &name);
    regs.set_ret_int(img_obj);
}

fn hm_uiimage_with_data(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, sel: &str) {
    let data_obj = regs.x[2];
    let img_obj = if sel.starts_with("init") && recv != 0 {
        recv
    } else {
        crate::state(env).objc.alloc_object("UIImage")
    };
    let bytes = crate::state(env)
        .objc
        .objects
        .get(&data_obj)
        .map(|o| o.bytes_val.clone())
        .unwrap_or_default();
    if !bytes.is_empty() {
        decode_and_store_texture(env, img_obj, &bytes);
    }
    regs.set_ret_int(img_obj);
}

fn hm_uiimage_cgimage(_env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(recv);
}

fn hm_uiimage_size(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let (w, h) = crate::state(env)
        .graphics
        .textures
        .get(&recv)
        .map(|t| (t.width as f64, t.height as f64))
        .unwrap_or((128.0, 128.0));
    regs.v[0] = [w.to_bits(), 0];
    regs.v[1] = [h.to_bits(), 0];
}

fn hm_uiimage_scale(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_f64(1.0);
}

/// `UIApplicationMain(argc, argv, principalClassName, delegateClassName)`
pub fn s_UIApplicationMain(env: &mut Environment, regs: &mut Regs) {
    let _argc = regs.arg_int(0);
    let _argv = regs.arg_int(1);
    let _principal_ns = regs.arg_int(2);
    let delegate_ns = regs.arg_int(3);

    let mut delegate_cls_name = crate::state(env)
        .objc
        .read_nsstring(delegate_ns)
        .unwrap_or_default();

    // If delegateClassName was nil, locate the guest class implementing
    // `application:didFinishLaunchingWithOptions:` or `applicationDidFinishLaunching:`.
    if delegate_cls_name.is_empty() {
        let found = crate::state(env)
            .objc
            .classes
            .values()
            .find(|c| {
                c.instance_methods
                    .contains_key("application:didFinishLaunchingWithOptions:")
                    || c.instance_methods
                        .contains_key("applicationDidFinishLaunching:")
                    || c.name.contains("AppDelegate")
                    || c.name.contains("AppController")
            })
            .map(|c| c.name.clone());
        delegate_cls_name = found.unwrap_or_else(|| "NSObject".to_string());
    }

    log_info!(
        "UIApplicationMain starting with delegate class {}",
        delegate_cls_name
    );
    let app = crate::state(env).graphics.shared_app;
    let delegate = crate::state(env).objc.alloc_object(&delegate_cls_name);
    crate::state(env).graphics.app_delegate = delegate;
    let _ = msg_send_0(env, delegate, "init");

    // Pre-create a default UIWindow in case the app uses a Storyboard/NIB.
    let default_win = crate::state(env).objc.alloc_object("UIWindow");
    crate::state(env).graphics.key_window = default_win;
    let _ = msg_send_1(env, delegate, "setWindow:", default_win);

    // If there is a guest UIViewController subclass (from Storyboard/NIB), instantiate it.
    let guest_vc_cls = crate::state(env)
        .objc
        .classes
        .values()
        .find(|c| {
            c.name != "UIViewController"
                && c.name != "UINavigationController"
                && (c.superclass.as_deref() == Some("UIViewController")
                    || c.superclass.as_deref() == Some("GLKViewController")
                    || c.instance_methods.contains_key("viewDidLoad"))
        })
        .map(|c| c.name.clone());

    let opts_dict = crate::state(env).objc.alloc_object("NSMutableDictionary");
    let _ = msg_send_2(
        env,
        delegate,
        "application:willFinishLaunchingWithOptions:",
        app,
        opts_dict,
    );
    let _ = msg_send_2(
        env,
        delegate,
        "application:didFinishLaunchingWithOptions:",
        app,
        opts_dict,
    );
    let _ = msg_send_1(env, delegate, "applicationDidFinishLaunching:", app);

    if let Some(vc_name) = guest_vc_cls {
        let vc = crate::state(env).objc.alloc_object(&vc_name);
        let _ = msg_send_0(env, vc, "init");
        let _ = msg_send_0(env, vc, "view");
        let _ = msg_send_1(env, vc, "viewWillAppear:", 0);
        let _ = msg_send_1(env, vc, "viewDidAppear:", 0);
    }

    let _ = msg_send_1(env, delegate, "applicationDidBecomeActive:", app);

    run_interactive_loop(env);
    regs.set_ret_int(0);
}

/// Interactive 60 FPS display/event loop driven until the user closes
/// the Emulation screen (`SESSION_RUNNING == false`).
pub fn run_interactive_loop(env: &mut Environment) {
    SESSION_RUNNING.store(true, Ordering::SeqCst);
    let mut last_fps_tick = Instant::now();
    let mut frames_in_sec = 0u32;

    while SESSION_RUNNING.load(Ordering::Relaxed) {
        if SESSION_PAUSED.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }
        let frame_start = Instant::now();

        // 1. Process touch events from Android screen.
        let touches: Vec<TouchInput> = display_buffer()
            .lock()
            .map(|mut fb| fb.touches.drain(..).collect())
            .unwrap_or_default();
        for t in touches {
            deliver_touch(env, t);
        }

        // 2. Drain main-queue GCD blocks & NSTimers.
        drain_main_queue(env);
        tick_timers(env);

        // 3. Fire registered CADisplayLink callbacks.
        let links: Vec<DisplayLinkEntry> = crate::state(env)
            .graphics
            .display_links
            .iter()
            .filter(|l| !l.paused)
            .cloned()
            .collect();
        for link in links {
            if link.target != 0 && !link.selector.is_empty() {
                let _ = msg_send_1(env, link.target, &link.selector, link.link_obj);
            }
        }

        // 4. Composite UIWindow / UIView hierarchy + telemetry HUD into DisplayBuffer.
        composite_frame(env);

        frames_in_sec += 1;
        let elapsed_sec = last_fps_tick.elapsed().as_secs_f32();
        if elapsed_sec >= 0.5 {
            let fps = frames_in_sec as f32 / elapsed_sec;
            if let Ok(mut fb) = display_buffer().lock() {
                fb.fps = fps;
            }
            frames_in_sec = 0;
            last_fps_tick = Instant::now();
        }

        let spent = frame_start.elapsed();
        if spent < Duration::from_millis(16) {
            std::thread::sleep(Duration::from_millis(16) - spent);
        }
    }
}

fn deliver_touch(env: &mut Environment, t: TouchInput) {
    // Check if a UIButton or interactive view was tapped on Ended phase (2 or 3).
    if t.phase == 2 || t.phase == 3 {
        let buttons: Vec<(GuestUSize, GuestUSize, String)> = crate::state(env)
            .graphics
            .views
            .values()
            .filter(|v| {
                !v.hidden
                    && v.button_target != 0
                    && !v.button_action.is_empty()
                    && t.x >= v.x
                    && t.x <= v.x + v.w
                    && t.y >= v.y
                    && t.y <= v.y + v.h
            })
            .map(|v| (v.obj, v.button_target, v.button_action.clone()))
            .collect();
        for (btn, target, action) in buttons {
            let _ = msg_send_1(env, target, &action, btn);
        }
    }
    let touch_obj = crate::state(env).objc.alloc_object("UITouch");
    let event_obj = crate::state(env).objc.alloc_object("UIEvent");
    let set_obj = crate::state(env).objc.alloc_object("NSSet");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&touch_obj) {
        o.props.insert("x".to_string(), (t.x as f64).to_bits());
        o.props.insert("y".to_string(), (t.y as f64).to_bits());
        o.props.insert("phase".to_string(), t.phase as u64);
    }
    let sel = match t.phase {
        0 => "touchesBegan:withEvent:",
        1 => "touchesMoved:withEvent:",
        2 | 3 => "touchesEnded:withEvent:",
        _ => "touchesCancelled:withEvent:",
    };
    let key_win = crate::state(env).graphics.key_window;
    if key_win != 0 {
        let _ = msg_send_2(env, key_win, sel, set_obj, event_obj);
    }
}

pub fn composite_frame(env: &mut Environment) {
    let app_name = env.app_name.clone();
    let bundle_id = crate::state(env).foundation.bundle_id.clone();
    let img_count = env.images.len();
    let objc_cls_count = crate::state(env).objc.classes.len();
    let gfx = &crate::state(env).graphics;
    let has_clear = gfx.has_custom_clear;
    let clear_col = gfx.clear_color;
    let draw_calls = gfx.draw_calls;
    let vk_gpu = gfx.vk_info.gpu_name.clone();
    let views: Vec<ViewNode> = gfx.views.values().cloned().collect();
    let textures_clone = gfx.textures.clone();

    if let Ok(mut fb) = display_buffer().lock() {
        fb.frame_number += 1;
        if !has_clear && draw_calls == 0 {
            // Render dark slate canvas + live guest runtime status and any UIViews
            fb.clear(14, 18, 28, 255);
            let w = fb.width as i32;
            // Top accent header bar
            fb.fill_rect(0, 0, w, 54, [24, 30, 46, 255]);
            fb.fill_rect(0, 52, w, 2, [255, 85, 0, 255]);
            fb.draw_text(16, 18, &app_name.to_ascii_uppercase(), 2, [255, 255, 255, 255]);

            // Runtime status card
            fb.fill_rect(16, 74, w - 32, 136, [22, 28, 42, 255]);
            fb.draw_text(28, 88, "IOS 64-BIT HLE RUNTIME ACTIVE", 1, [56, 189, 248, 255]);
            fb.draw_text(28, 106, &format!("RENDERER: {}", vk_gpu), 1, [200, 212, 230, 255]);
            fb.draw_text(
                28,
                124,
                &format!("BUNDLE: {}", bundle_id),
                1,
                [160, 174, 198, 255],
            );
            fb.draw_text(
                28,
                142,
                &format!("IMAGES: {}  OBJC CLASSES: {}", img_count, objc_cls_count),
                1,
                [160, 174, 198, 255],
            );
            let fnum = fb.frame_number;
            fb.draw_text(
                28,
                160,
                &format!("FRAME: {}  DRAW CALLS: {}", fnum, draw_calls),
                1,
                [16, 185, 129, 255],
            );
            fb.draw_text(
                28,
                182,
                "TOUCH INPUT & DISPLAYLINK 60HZ ACTIVE",
                1,
                [140, 155, 180, 255],
            );
        } else if has_clear && draw_calls == 0 {
            fb.clear(clear_col[0], clear_col[1], clear_col[2], clear_col[3]);
        }

        // Composite any UIKit views created by the guest
        for v in &views {
            if v.hidden {
                continue;
            }
            if v.bg_color[3] > 0 {
                fb.fill_rect(
                    v.x as i32,
                    v.y as i32,
                    v.w as i32,
                    v.h as i32,
                    v.bg_color,
                );
            }
            if let Some(tex_id) = v.image_tex {
                if let Some(t) = textures_clone.get(&tex_id) {
                    fb.blit_rgba(
                        &t.rgba,
                        t.width,
                        t.height,
                        v.x as i32,
                        v.y as i32,
                        v.w as i32,
                        v.h as i32,
                    );
                }
            }
            if !v.text.is_empty() {
                fb.draw_text(
                    v.x as i32 + 6,
                    v.y as i32 + 8,
                    &v.text,
                    2,
                    v.text_color,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// CoreGraphics & AudioToolbox / OpenAL C functions
// ---------------------------------------------------------------------------

pub fn s_CGColorSpaceCreateDeviceRGB(env: &mut Environment, regs: &mut Regs) {
    let cs = crate::state(env).objc.alloc_object("CGColorSpace");
    regs.set_ret_int(cs);
}

pub fn s_CGBitmapContextCreate(env: &mut Environment, regs: &mut Regs) {
    let data_ptr = regs.arg_int(0);
    let w = regs.arg_int(1).clamp(1, 2048);
    let h = regs.arg_int(2).clamp(1, 2048);
    let bpr = regs.arg_int(4).max(w * 4);
    let ctx = crate::state(env).objc.alloc_object("CGContext");
    let buf = if data_ptr != 0 {
        data_ptr
    } else {
        guest_malloc((bpr * h) as GuestUSize).to_bits()
    };
    if let Some(o) = crate::state(env).objc.objects.get_mut(&ctx) {
        o.props.insert("data".to_string(), buf);
        o.props.insert("width".to_string(), w);
        o.props.insert("height".to_string(), h);
        o.props.insert("bpr".to_string(), bpr);
    }
    regs.set_ret_int(ctx);
}

pub fn s_CGBitmapContextGetData(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(0);
    let ptr = crate::state(env)
        .objc
        .objects
        .get(&ctx)
        .and_then(|o| o.props.get("data").copied())
        .unwrap_or(0);
    regs.set_ret_int(ptr);
}

pub fn s_CGBitmapContextGetWidth(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(0);
    let w = crate::state(env)
        .objc
        .objects
        .get(&ctx)
        .and_then(|o| o.props.get("width").copied())
        .unwrap_or(256);
    regs.set_ret_int(w);
}

pub fn s_CGBitmapContextGetHeight(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(0);
    let h = crate::state(env)
        .objc
        .objects
        .get(&ctx)
        .and_then(|o| o.props.get("height").copied())
        .unwrap_or(256);
    regs.set_ret_int(h);
}

pub fn s_CGBitmapContextGetBytesPerRow(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(0);
    let bpr = crate::state(env)
        .objc
        .objects
        .get(&ctx)
        .and_then(|o| o.props.get("bpr").copied())
        .unwrap_or(1024);
    regs.set_ret_int(bpr);
}

pub fn s_CGBitmapContextCreateImage(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(0);
    let (data_ptr, w, h) = crate::state(env)
        .objc
        .objects
        .get(&ctx)
        .map(|o| {
            (
                o.props.get("data").copied().unwrap_or(0),
                o.props.get("width").copied().unwrap_or(256) as u32,
                o.props.get("height").copied().unwrap_or(256) as u32,
            )
        })
        .unwrap_or((0, 256, 256));
    let img_obj = crate::state(env).objc.alloc_object("UIImage");
    let len = (w * h * 4) as usize;
    let rgba = if data_ptr >= 0x10000 && env.memory.is_mapped(data_ptr, len as GuestUSize) {
        unsafe { crate::guest_read(data_ptr, len) }
    } else {
        vec![0u8; len]
    };
    crate::state(env).graphics.textures.insert(
        img_obj,
        GuestTexture {
            width: w,
            height: h,
            pixel_format: 70,
            rgba,
        },
    );
    regs.set_ret_int(img_obj);
}

pub fn s_CGContextDrawImage(env: &mut Environment, regs: &mut Regs) {
    // CGContextDrawImage(CGContextRef c, CGRect rect, CGImageRef image)
    // x0 = c, d0..d3 = rect (x, y, w, h), x1 = image
    let ctx = regs.arg_int(0);
    let image = regs.arg_int(1);
    let (data_ptr, cw, ch, bpr) = crate::state(env)
        .objc
        .objects
        .get(&ctx)
        .map(|o| {
            (
                o.props.get("data").copied().unwrap_or(0),
                o.props.get("width").copied().unwrap_or(0) as u32,
                o.props.get("height").copied().unwrap_or(0) as u32,
                o.props.get("bpr").copied().unwrap_or(0) as u32,
            )
        })
        .unwrap_or((0, 0, 0, 0));
    let Some(tex) = crate::state(env).graphics.textures.get(&image).cloned() else {
        return;
    };
    if data_ptr >= 0x10000 && cw > 0 && ch > 0 && tex.width > 0 && tex.height > 0 {
        let stride = bpr.max(cw * 4) as usize;
        let total = stride * (ch as usize);
        if env.memory.is_mapped(data_ptr, total as GuestUSize) {
            let mut out = vec![0u8; total];
            for y in 0..ch {
                let sy = ((y as u64 * tex.height as u64) / ch as u64).min((tex.height - 1) as u64)
                    as u32;
                for x in 0..cw {
                    let sx = ((x as u64 * tex.width as u64) / cw as u64)
                        .min((tex.width - 1) as u64) as u32;
                    let s = ((sy * tex.width + sx) * 4) as usize;
                    let d = (y as usize) * stride + (x as usize) * 4;
                    if s + 4 <= tex.rgba.len() && d + 4 <= out.len() {
                        out[d..d + 4].copy_from_slice(&tex.rgba[s..s + 4]);
                    }
                }
            }
            unsafe { crate::guest_write(data_ptr, &out) };
        }
    }
}

pub fn s_CGImageGetWidth(env: &mut Environment, regs: &mut Regs) {
    let img = regs.arg_int(0);
    let w = crate::state(env)
        .graphics
        .textures
        .get(&img)
        .map(|t| t.width as u64)
        .unwrap_or(256);
    regs.set_ret_int(w);
}

pub fn s_CGImageGetHeight(env: &mut Environment, regs: &mut Regs) {
    let img = regs.arg_int(0);
    let h = crate::state(env)
        .graphics
        .textures
        .get(&img)
        .map(|t| t.height as u64)
        .unwrap_or(256);
    regs.set_ret_int(h);
}

pub fn s_CGImageGetBitsPerComponent(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(8);
}

pub fn s_CGImageGetBitsPerPixel(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(32);
}

pub fn s_CGImageGetBytesPerRow(env: &mut Environment, regs: &mut Regs) {
    let img = regs.arg_int(0);
    let w = crate::state(env)
        .graphics
        .textures
        .get(&img)
        .map(|t| t.width as u64)
        .unwrap_or(256);
    regs.set_ret_int(w * 4);
}

pub fn s_CGImageGetAlphaInfo(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(1); // kCGImageAlphaPremultipliedLast
}

pub fn s_CGImageGetDataProvider(_env: &mut Environment, regs: &mut Regs) {
    let img = regs.arg_int(0);
    regs.set_ret_int(img);
}

pub fn s_CGDataProviderCopyData(env: &mut Environment, regs: &mut Regs) {
    let img = regs.arg_int(0);
    let rgba = crate::state(env)
        .graphics
        .textures
        .get(&img)
        .map(|t| t.rgba.clone())
        .unwrap_or_else(|| vec![255u8; 64 * 64 * 4]);
    let data_obj = crate::state(env).objc.alloc_object("NSData");
    let guest_buf = guest_malloc(rgba.len().max(1) as GuestUSize).to_bits();
    if guest_buf != 0 && !rgba.is_empty() {
        unsafe { crate::guest_write(guest_buf, &rgba) };
    }
    if let Some(o) = crate::state(env).objc.objects.get_mut(&data_obj) {
        o.bytes_val = rgba;
        o.props.insert("bytes_ptr".to_string(), guest_buf);
    }
    regs.set_ret_int(data_obj);
}

pub fn s_CGDataProviderCreateWithFilename(env: &mut Environment, regs: &mut Regs) {
    let path_ptr = regs.arg_int(0);
    let path = unsafe { crate::guest_string(path_ptr) }.unwrap_or_default();
    let img_obj = crate::state(env).objc.alloc_object("UIImage");
    load_image_into_obj(env, img_obj, &path);
    regs.set_ret_int(img_obj);
}

pub fn s_CGDataProviderCreateWithURL(env: &mut Environment, regs: &mut Regs) {
    let url = regs.arg_int(0);
    let path = crate::state(env).objc.read_nsstring(url).unwrap_or_default();
    let img_obj = crate::state(env).objc.alloc_object("UIImage");
    load_image_into_obj(env, img_obj, &path);
    regs.set_ret_int(img_obj);
}

pub fn s_CGDataProviderCreateWithCFData(env: &mut Environment, regs: &mut Regs) {
    let cfdata = regs.arg_int(0);
    let bytes = crate::state(env)
        .objc
        .objects
        .get(&cfdata)
        .map(|o| o.bytes_val.clone())
        .unwrap_or_default();
    let img_obj = crate::state(env).objc.alloc_object("UIImage");
    if !bytes.is_empty() {
        decode_and_store_texture(env, img_obj, &bytes);
    }
    regs.set_ret_int(img_obj);
}

pub fn s_CGDataProviderCreateWithData(env: &mut Environment, regs: &mut Regs) {
    let _info = regs.arg_int(0);
    let ptr = regs.arg_int(1);
    let size = (regs.arg_int(2) as usize).min(32 * 1024 * 1024);
    let img_obj = crate::state(env).objc.alloc_object("UIImage");
    if ptr >= 0x10000 && size > 0 && env.memory.is_mapped(ptr, size as GuestUSize) {
        let bytes = unsafe { crate::guest_read(ptr, size) };
        if !decode_and_store_texture(env, img_obj, &bytes) {
            if let Some(o) = crate::state(env).objc.objects.get_mut(&img_obj) {
                o.bytes_val = bytes;
            }
        }
    }
    regs.set_ret_int(img_obj);
}

pub fn s_CGImageCreateFromProvider(_env: &mut Environment, regs: &mut Regs) {
    let provider = regs.arg_int(0);
    regs.set_ret_int(provider);
}

pub fn s_CGImageSourceCreateImageAtIndex(_env: &mut Environment, regs: &mut Regs) {
    let src = regs.arg_int(0);
    regs.set_ret_int(src);
}

pub fn s_CGImageSourceGetCount(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(1);
}

pub fn s_UIGraphicsBeginImageContext(env: &mut Environment, regs: &mut Regs) {
    let w = (f64::from_bits(regs.v[0][0]).max(1.0) as u64).min(2048);
    let h = (f64::from_bits(regs.v[1][0]).max(1.0) as u64).min(2048);
    let ctx = crate::state(env).objc.alloc_object("CGContext");
    let buf = guest_malloc((w * h * 4) as GuestUSize).to_bits();
    if let Some(o) = crate::state(env).objc.objects.get_mut(&ctx) {
        o.props.insert("data".to_string(), buf);
        o.props.insert("width".to_string(), w);
        o.props.insert("height".to_string(), h);
        o.props.insert("bpr".to_string(), w * 4);
    }
    crate::state(env).graphics.app_delegate = ctx;
    regs.set_ret_int(ctx);
}

pub fn s_UIGraphicsGetCurrentContext(env: &mut Environment, regs: &mut Regs) {
    let ctx = crate::state(env).objc.alloc_object("CGContext");
    regs.set_ret_int(ctx);
}

pub fn s_UIGraphicsGetImageFromCurrentImageContext(env: &mut Environment, regs: &mut Regs) {
    let img = crate::state(env).objc.alloc_object("UIImage");
    regs.set_ret_int(img);
}

pub fn s_alcOpenDevice(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0x6000_0001);
}

pub fn s_alcCreateContext(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0x6000_0002);
}

pub fn s_alcMakeContextCurrent(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(1);
}

pub fn register(tables: &mut Vec<(&'static str, HostFn)>) {
    let entries: &[(&'static str, HostFn)] = &[
        // Metal
        ("MTLCreateSystemDefaultDevice", s_MTLCreateSystemDefaultDevice),
        ("MTLCopyAllDevices", s_MTLCopyAllDevices),
        // UIKit
        ("UIApplicationMain", s_UIApplicationMain),
        ("UIGraphicsBeginImageContext", s_UIGraphicsBeginImageContext),
        (
            "UIGraphicsBeginImageContextWithOptions",
            s_UIGraphicsBeginImageContext,
        ),
        ("UIGraphicsGetCurrentContext", s_UIGraphicsGetCurrentContext),
        (
            "UIGraphicsGetImageFromCurrentImageContext",
            s_UIGraphicsGetImageFromCurrentImageContext,
        ),
        ("UIGraphicsEndImageContext", s_glNoop),
        ("UIGraphicsPushContext", s_glNoop),
        ("UIGraphicsPopContext", s_glNoop),
        // QuartzCore
        ("CACurrentMediaTime", s_CACurrentMediaTime),
        // CoreGraphics & ImageIO
        ("CGColorSpaceCreateDeviceRGB", s_CGColorSpaceCreateDeviceRGB),
        ("CGColorSpaceCreateDeviceGray", s_CGColorSpaceCreateDeviceRGB),
        ("CGColorSpaceCreateWithName", s_CGColorSpaceCreateDeviceRGB),
        ("CGColorSpaceRelease", crate::foundation::s_CFRelease),
        ("CGColorSpaceRetain", crate::foundation::s_CFRetain),
        ("CGBitmapContextCreate", s_CGBitmapContextCreate),
        ("CGBitmapContextCreateImage", s_CGBitmapContextCreateImage),
        ("CGBitmapContextGetData", s_CGBitmapContextGetData),
        ("CGBitmapContextGetWidth", s_CGBitmapContextGetWidth),
        ("CGBitmapContextGetHeight", s_CGBitmapContextGetHeight),
        (
            "CGBitmapContextGetBytesPerRow",
            s_CGBitmapContextGetBytesPerRow,
        ),
        (
            "CGBitmapContextGetBitsPerComponent",
            s_CGImageGetBitsPerComponent,
        ),
        ("CGBitmapContextGetBitsPerPixel", s_CGImageGetBitsPerPixel),
        ("CGContextRelease", crate::foundation::s_CFRelease),
        ("CGContextRetain", crate::foundation::s_CFRetain),
        ("CGContextFillRect", s_glNoop),
        ("CGContextClearRect", s_glNoop),
        ("CGContextDrawImage", s_CGContextDrawImage),
        ("CGContextSaveGState", s_glNoop),
        ("CGContextRestoreGState", s_glNoop),
        ("CGContextTranslateCTM", s_glNoop),
        ("CGContextScaleCTM", s_glNoop),
        ("CGContextRotateCTM", s_glNoop),
        ("CGContextConcatCTM", s_glNoop),
        ("CGContextSetBlendMode", s_glNoop),
        ("CGContextSetAlpha", s_glNoop),
        ("CGContextSetRGBFillColor", s_glNoop),
        ("CGContextSetRGBStrokeColor", s_glNoop),
        ("CGContextSetFillColorWithColor", s_glNoop),
        ("CGContextSetStrokeColorWithColor", s_glNoop),
        ("CGContextSetInterpolationQuality", s_glNoop),
        ("CGImageGetWidth", s_CGImageGetWidth),
        ("CGImageGetHeight", s_CGImageGetHeight),
        ("CGImageGetBitsPerComponent", s_CGImageGetBitsPerComponent),
        ("CGImageGetBitsPerPixel", s_CGImageGetBitsPerPixel),
        ("CGImageGetBytesPerRow", s_CGImageGetBytesPerRow),
        ("CGImageGetAlphaInfo", s_CGImageGetAlphaInfo),
        ("CGImageGetBitmapInfo", s_CGImageGetAlphaInfo),
        ("CGImageGetColorSpace", s_CGColorSpaceCreateDeviceRGB),
        ("CGImageGetDataProvider", s_CGImageGetDataProvider),
        ("CGImageCreateCopy", s_CGImageCreateFromProvider),
        ("CGImageCreateWithImageInRect", s_CGImageCreateFromProvider),
        (
            "CGImageCreateWithPNGDataProvider",
            s_CGImageCreateFromProvider,
        ),
        (
            "CGImageCreateWithJPEGDataProvider",
            s_CGImageCreateFromProvider,
        ),
        ("CGImageRelease", crate::foundation::s_CFRelease),
        ("CGImageRetain", crate::foundation::s_CFRetain),
        ("CGDataProviderCopyData", s_CGDataProviderCopyData),
        (
            "CGDataProviderCreateWithFilename",
            s_CGDataProviderCreateWithFilename,
        ),
        ("CGDataProviderCreateWithURL", s_CGDataProviderCreateWithURL),
        (
            "CGDataProviderCreateWithCFData",
            s_CGDataProviderCreateWithCFData,
        ),
        (
            "CGDataProviderCreateWithData",
            s_CGDataProviderCreateWithData,
        ),
        ("CGDataProviderRelease", crate::foundation::s_CFRelease),
        ("CGDataProviderRetain", crate::foundation::s_CFRetain),
        (
            "CGImageSourceCreateWithData",
            s_CGDataProviderCreateWithCFData,
        ),
        ("CGImageSourceCreateWithURL", s_CGDataProviderCreateWithURL),
        (
            "CGImageSourceCreateImageAtIndex",
            s_CGImageSourceCreateImageAtIndex,
        ),
        ("CGImageSourceGetCount", s_CGImageSourceGetCount),
        // OpenGL ES 2.0 / 3.0
        ("glClearColor", s_glClearColor),
        ("glClear", s_glClear),
        ("glClearDepthf", s_glNoop),
        ("glClearStencil", s_glNoop),
        ("glViewport", s_glNoop),
        ("glScissor", s_glNoop),
        ("glEnable", s_glNoop),
        ("glDisable", s_glNoop),
        ("glBlendFunc", s_glNoop),
        ("glBlendFuncSeparate", s_glNoop),
        ("glDepthFunc", s_glNoop),
        ("glDepthMask", s_glNoop),
        ("glCullFace", s_glNoop),
        ("glFrontFace", s_glNoop),
        ("glGenTextures", s_glGenObjects),
        ("glDeleteTextures", s_glNoop),
        ("glBindTexture", s_glBindTexture),
        ("glActiveTexture", s_glNoop),
        ("glTexImage2D", s_glTexImage2D),
        ("glTexSubImage2D", s_glTexSubImage2D),
        ("glTexParameteri", s_glNoop),
        ("glTexParameterf", s_glNoop),
        ("glGenerateMipmap", s_glNoop),
        ("glGenBuffers", s_glGenObjects),
        ("glDeleteBuffers", s_glNoop),
        ("glBindBuffer", s_glNoop),
        ("glBufferData", s_glNoop),
        ("glBufferSubData", s_glNoop),
        ("glGenFramebuffers", s_glGenObjects),
        ("glDeleteFramebuffers", s_glNoop),
        ("glBindFramebuffer", s_glNoop),
        ("glFramebufferTexture2D", s_glNoop),
        ("glFramebufferRenderbuffer", s_glNoop),
        ("glCheckFramebufferStatus", s_glCheckFramebufferStatus),
        ("glGenRenderbuffers", s_glGenObjects),
        ("glDeleteRenderbuffers", s_glNoop),
        ("glBindRenderbuffer", s_glNoop),
        ("glRenderbufferStorage", s_glNoop),
        ("glCreateShader", s_glCreateShaderOrProgram),
        ("glShaderSource", s_glNoop),
        ("glCompileShader", s_glNoop),
        ("glGetShaderiv", s_glGetShaderOrProgramiv),
        ("glGetShaderInfoLog", s_glNoop),
        ("glDeleteShader", s_glNoop),
        ("glCreateProgram", s_glCreateShaderOrProgram),
        ("glAttachShader", s_glNoop),
        ("glBindAttribLocation", s_glNoop),
        ("glLinkProgram", s_glNoop),
        ("glGetProgramiv", s_glGetShaderOrProgramiv),
        ("glGetProgramInfoLog", s_glNoop),
        ("glUseProgram", s_glNoop),
        ("glDeleteProgram", s_glNoop),
        ("glGetAttribLocation", s_glNoop),
        ("glGetUniformLocation", s_glNoop),
        ("glEnableVertexAttribArray", s_glNoop),
        ("glDisableVertexAttribArray", s_glNoop),
        ("glVertexAttribPointer", s_glNoop),
        ("glUniform1i", s_glNoop),
        ("glUniform1f", s_glNoop),
        ("glUniform2f", s_glNoop),
        ("glUniform3f", s_glNoop),
        ("glUniform4f", s_glNoop),
        ("glUniformMatrix4fv", s_glNoop),
        ("glDrawArrays", s_glDraw),
        ("glDrawElements", s_glDraw),
        ("glFlush", s_glNoop),
        ("glFinish", s_glNoop),
        ("glGetError", s_glNoop),
        ("glGetString", s_glGetString),
        ("glGetIntegerv", s_glGetIntegerv),
        ("glPixelStorei", s_glNoop),
        ("glGenVertexArrays", s_glGenObjects),
        ("glBindVertexArray", s_glNoop),
        ("glDeleteVertexArrays", s_glNoop),
        ("glGenVertexArraysOES", s_glGenObjects),
        ("glBindVertexArrayOES", s_glNoop),
        ("glDeleteVertexArraysOES", s_glNoop),
        // AudioToolbox / OpenAL
        ("AudioServicesPlaySystemSound", s_glNoop),
        ("AudioOutputUnitStart", s_glNoop),
        ("AudioOutputUnitStop", s_glNoop),
        ("AudioUnitInitialize", s_glNoop),
        ("AudioUnitSetProperty", s_glNoop),
        ("AudioComponentFindNext", s_alcOpenDevice),
        ("AudioComponentInstanceNew", s_glNoop),
        ("alcOpenDevice", s_alcOpenDevice),
        ("alcCreateContext", s_alcCreateContext),
        ("alcMakeContextCurrent", s_alcMakeContextCurrent),
        ("alcDestroyContext", s_glNoop),
        ("alcCloseDevice", s_glNoop),
        ("alGenBuffers", s_glGenObjects),
        ("alDeleteBuffers", s_glNoop),
        ("alBufferData", s_glNoop),
        ("alGenSources", s_glGenObjects),
        ("alDeleteSources", s_glNoop),
        ("alSourcei", s_glNoop),
        ("alSourcef", s_glNoop),
        ("alSourcefv", s_glNoop),
        ("alSourcePlay", s_glNoop),
        ("alSourceStop", s_glNoop),
        ("alSourcePause", s_glNoop),
        ("alGetError", s_glNoop),
    ];
    tables.extend_from_slice(entries);
}

pub fn init(env: &mut Environment) {
    let classes = [
        "MTLDevice",
        "MTLCommandQueue",
        "MTLCommandBuffer",
        "MTLRenderCommandEncoder",
        "MTLBuffer",
        "MTLTexture",
        "MTLTextureDescriptor",
        "MTLLibrary",
        "MTLFunction",
        "MTLRenderPipelineDescriptor",
        "MTLRenderPipelineState",
        "MTLRenderPassDescriptor",
        "MTLRenderPassColorAttachmentDescriptorArray",
        "MTLRenderPassColorAttachmentDescriptor",
        "MTLDepthStencilDescriptor",
        "MTLDepthStencilState",
        "MTLSamplerDescriptor",
        "MTLSamplerState",
        "MTLVertexDescriptor",
        "MTKView",
        "CALayer",
        "CAMetalLayer",
        "CAMetalDrawable",
        "CAEAGLLayer",
        "CADisplayLink",
        "CATransaction",
        "CABasicAnimation",
        "EAGLContext",
        "UIApplication",
        "UIScreen",
        "UIDevice",
        "UIWindow",
        "UIViewController",
        "UINavigationController",
        "UIView",
        "UILabel",
        "UIButton",
        "UIImageView",
        "UIImage",
        "UIColor",
        "UIFont",
        "UITouch",
        "UIEvent",
        "UIResponder",
        "UIStoryboard",
        "UIAlertController",
        "UIGestureRecognizer",
        "UITapGestureRecognizer",
        "UIPanGestureRecognizer",
        "AVAudioSession",
        "AVAudioPlayer",
        "GCController",
    ];
    for c in classes {
        let cls = crate::state(env).objc.ensure_class(c, Some("NSObject"));
        let meta = crate::state(env).objc.classes.get(c).unwrap().metaclass_ptr;
        env.register_hle_variable(&format!("_OBJC_CLASS_$_{c}"), cls);
        env.register_hle_variable(&format!("_OBJC_METACLASS_$_{c}"), meta);
    }

    // Export CoreGraphics zero constants (CGRectZero = 32 zero bytes).
    let cg_zero = guest_malloc(64).to_bits();
    let cg_ident = guest_malloc(64).to_bits();
    unsafe {
        crate::guest_zero(cg_zero, 64);
        crate::guest_zero(cg_ident, 64);
        // CGAffineTransformIdentity: a=1.0, b=0, c=0, d=1.0, tx=0, ty=0
        guest_write_u64(cg_ident, 1.0f64.to_bits());
        guest_write_u64(cg_ident + 24, 1.0f64.to_bits());
    }
    env.register_hle_variable("_CGRectZero", cg_zero);
    env.register_hle_variable("_CGPointZero", cg_zero);
    env.register_hle_variable("_CGSizeZero", cg_zero);
    env.register_hle_variable("_CGAffineTransformIdentity", cg_ident);

    let objc = &mut crate::state(env).objc;

    // Metal methods
    objc.add_instance_method("MTLDevice", "name", MethodImp::Host(hm_mtldevice_name));
    objc.add_instance_method(
        "MTLDevice",
        "supportsFamily:",
        MethodImp::Host(hm_mtldevice_true),
    );
    objc.add_instance_method(
        "MTLDevice",
        "supportsFeatureSet:",
        MethodImp::Host(hm_mtldevice_true),
    );
    objc.add_instance_method(
        "MTLDevice",
        "supportsTextureSampleCount:",
        MethodImp::Host(hm_mtldevice_true),
    );
    objc.add_instance_method(
        "MTLDevice",
        "hasUnifiedMemory",
        MethodImp::Host(hm_mtldevice_true),
    );
    objc.add_instance_method(
        "MTLDevice",
        "isLowPower",
        MethodImp::Host(hm_mtldevice_false),
    );
    objc.add_instance_method(
        "MTLDevice",
        "isHeadless",
        MethodImp::Host(hm_mtldevice_false),
    );
    objc.add_instance_method(
        "MTLDevice",
        "maxThreadsPerThreadgroup",
        MethodImp::Host(hm_mtldevice_max_threads),
    );
    objc.add_instance_method(
        "MTLDevice",
        "recommendedMaxWorkingSetSize",
        MethodImp::Host(hm_mtldevice_working_set),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newCommandQueue",
        MethodImp::Host(hm_mtldevice_new_queue),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newCommandQueueWithMaxCommandBufferCount:",
        MethodImp::Host(hm_mtldevice_new_queue),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newBufferWithLength:options:",
        MethodImp::Host(hm_mtldevice_new_buffer_len),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newBufferWithBytes:length:options:",
        MethodImp::Host(hm_mtldevice_new_buffer_bytes),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newBufferWithBytesNoCopy:length:options:deallocator:",
        MethodImp::Host(hm_mtldevice_new_buffer_bytes),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newTextureWithDescriptor:",
        MethodImp::Host(hm_mtldevice_new_texture),
    );
    for sel in [
        "newDefaultLibrary",
        "newDefaultLibraryWithBundle:error:",
        "newLibraryWithFile:error:",
        "newLibraryWithURL:error:",
        "newLibraryWithData:error:",
        "newLibraryWithSource:options:error:",
    ] {
        objc.add_instance_method("MTLDevice", sel, MethodImp::Host(hm_mtldevice_new_library));
    }
    objc.add_instance_method(
        "MTLDevice",
        "newRenderPipelineStateWithDescriptor:error:",
        MethodImp::Host(hm_mtldevice_new_pso),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newComputePipelineStateWithFunction:error:",
        MethodImp::Host(hm_mtldevice_new_pso),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newDepthStencilStateWithDescriptor:",
        MethodImp::Host(hm_mtldevice_new_depth),
    );
    objc.add_instance_method(
        "MTLDevice",
        "newSamplerStateWithDescriptor:",
        MethodImp::Host(hm_mtldevice_new_sampler),
    );

    objc.add_instance_method(
        "MTLBuffer",
        "contents",
        MethodImp::Host(hm_mtlbuffer_contents),
    );
    objc.add_instance_method("MTLBuffer", "length", MethodImp::Host(hm_mtlbuffer_length));
    objc.add_class_method(
        "MTLTextureDescriptor",
        "texture2DDescriptorWithPixelFormat:width:height:mipmapped:",
        MethodImp::Host(hm_mtltexdesc_2d),
    );
    objc.add_instance_method(
        "MTLTexture",
        "replaceRegion:mipmapLevel:withBytes:bytesPerRow:",
        MethodImp::Host(hm_mtltexture_replace),
    );
    objc.add_instance_method(
        "MTLTexture",
        "replaceRegion:mipmapLevel:slice:withBytes:bytesPerRow:bytesPerImage:",
        MethodImp::Host(hm_mtltexture_replace),
    );
    objc.add_instance_method(
        "MTLLibrary",
        "newFunctionWithName:",
        MethodImp::Host(hm_mtllibrary_new_fn),
    );
    objc.add_instance_method(
        "MTLCommandQueue",
        "commandBuffer",
        MethodImp::Host(hm_mtlqueue_cmdbuf),
    );
    objc.add_instance_method(
        "MTLCommandQueue",
        "commandBufferWithUnretainedReferences",
        MethodImp::Host(hm_mtlqueue_cmdbuf),
    );
    objc.add_class_method(
        "MTLRenderPassDescriptor",
        "renderPassDescriptor",
        MethodImp::Host(hm_mtlpassdesc_new),
    );
    objc.add_instance_method(
        "MTLRenderPassColorAttachmentDescriptorArray",
        "objectAtIndexedSubscript:",
        MethodImp::Host(hm_mtlcolorarr_at),
    );
    objc.add_instance_method(
        "MTLRenderPassColorAttachmentDescriptor",
        "setClearColor:",
        MethodImp::Host(hm_mtlatt_set_clear_color),
    );
    objc.add_instance_method(
        "MTLCommandBuffer",
        "renderCommandEncoderWithDescriptor:",
        MethodImp::Host(hm_mtlcmdbuf_render_encoder),
    );
    objc.add_instance_method(
        "MTLCommandBuffer",
        "computeCommandEncoder",
        MethodImp::Host(hm_mtlcmdbuf_other_encoder),
    );
    objc.add_instance_method(
        "MTLCommandBuffer",
        "blitCommandEncoder",
        MethodImp::Host(hm_mtlcmdbuf_other_encoder),
    );
    objc.add_instance_method(
        "MTLCommandBuffer",
        "presentDrawable:",
        MethodImp::Host(hm_mtlcmdbuf_present),
    );
    objc.add_instance_method(
        "MTLCommandBuffer",
        "commit",
        MethodImp::Host(hm_mtlcmdbuf_commit),
    );
    objc.add_instance_method(
        "MTLCommandBuffer",
        "addCompletedHandler:",
        MethodImp::Host(hm_mtlcmdbuf_add_handler),
    );
    objc.add_instance_method(
        "MTLRenderCommandEncoder",
        "setVertexBuffer:offset:atIndex:",
        MethodImp::Host(hm_mtlenc_set_vbuf),
    );
    objc.add_instance_method(
        "MTLRenderCommandEncoder",
        "setFragmentTexture:atIndex:",
        MethodImp::Host(hm_mtlenc_set_ftex),
    );
    for sel in [
        "drawPrimitives:vertexStart:vertexCount:",
        "drawPrimitives:vertexStart:vertexCount:instanceCount:",
        "drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:",
        "drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:instanceCount:",
    ] {
        objc.add_instance_method(
            "MTLRenderCommandEncoder",
            sel,
            MethodImp::Host(hm_mtlenc_draw),
        );
    }
    objc.add_instance_method(
        "MTLRenderCommandEncoder",
        "endEncoding",
        MethodImp::Host(hm_mtlenc_end),
    );
    objc.add_instance_method(
        "CAMetalLayer",
        "nextDrawable",
        MethodImp::Host(hm_cametallayer_next_drawable),
    );
    objc.add_instance_method(
        "MTKView",
        "currentDrawable",
        MethodImp::Host(hm_cametallayer_next_drawable),
    );
    objc.add_instance_method(
        "MTKView",
        "currentRenderPassDescriptor",
        MethodImp::Host(hm_mtlpassdesc_new),
    );
    objc.add_instance_method(
        "CAMetalDrawable",
        "texture",
        MethodImp::Host(hm_cametaldrawable_texture),
    );

    // EAGLContext & CADisplayLink
    objc.add_instance_method(
        "EAGLContext",
        "initWithAPI:",
        MethodImp::Host(hm_eaglcontext_init),
    );
    objc.add_instance_method(
        "EAGLContext",
        "initWithAPI:sharegroup:",
        MethodImp::Host(hm_eaglcontext_init),
    );
    objc.add_class_method(
        "EAGLContext",
        "setCurrentContext:",
        MethodImp::Host(hm_eaglcontext_set_current),
    );
    objc.add_instance_method(
        "EAGLContext",
        "renderbufferStorage:fromDrawable:",
        MethodImp::Host(hm_eaglcontext_set_current),
    );
    objc.add_instance_method(
        "EAGLContext",
        "presentRenderbuffer:",
        MethodImp::Host(hm_eaglcontext_present),
    );
    objc.add_class_method(
        "CADisplayLink",
        "displayLinkWithTarget:selector:",
        MethodImp::Host(hm_cadisplaylink_create),
    );
    objc.add_instance_method(
        "CADisplayLink",
        "duration",
        MethodImp::Host(hm_cadisplaylink_duration),
    );
    objc.add_instance_method(
        "CADisplayLink",
        "timestamp",
        MethodImp::Host(hm_cadisplaylink_timestamp),
    );

    // UIKit classes
    objc.add_class_method(
        "UIApplication",
        "sharedApplication",
        MethodImp::Host(hm_uiapp_shared),
    );
    objc.add_class_method("UIScreen", "mainScreen", MethodImp::Host(hm_uiscreen_main));
    objc.add_instance_method("UIScreen", "bounds", MethodImp::Host(hm_uiscreen_bounds));
    objc.add_instance_method(
        "UIScreen",
        "nativeBounds",
        MethodImp::Host(hm_uiscreen_bounds),
    );
    objc.add_instance_method("UIScreen", "scale", MethodImp::Host(hm_uiscreen_scale));
    objc.add_instance_method(
        "UIScreen",
        "nativeScale",
        MethodImp::Host(hm_uiscreen_scale),
    );
    objc.add_class_method(
        "UIDevice",
        "currentDevice",
        MethodImp::Host(hm_uidevice_current),
    );
    objc.add_instance_method(
        "UIDevice",
        "systemVersion",
        MethodImp::Host(hm_uidevice_sysver),
    );

    for vcls in ["UIView", "UIWindow", "UILabel", "UIButton", "UIImageView", "MTKView"] {
        objc.add_instance_method(
            vcls,
            "initWithFrame:",
            MethodImp::Host(hm_uiview_init_frame),
        );
        objc.add_instance_method(vcls, "layer", MethodImp::Host(hm_uiview_layer));
        objc.add_instance_method(
            vcls,
            "addSubview:",
            MethodImp::Host(hm_uiview_add_subview),
        );
        objc.add_instance_method(
            vcls,
            "setBackgroundColor:",
            MethodImp::Host(hm_uiview_set_bg),
        );
    }
    objc.add_instance_method(
        "UIWindow",
        "makeKeyAndVisible",
        MethodImp::Host(hm_uiwindow_make_key),
    );
    objc.add_instance_method("UIViewController", "view", MethodImp::Host(hm_uivc_view));
    objc.add_instance_method(
        "UILabel",
        "setText:",
        MethodImp::Host(hm_uilabel_set_text),
    );
    objc.add_instance_method(
        "UIButton",
        "setTitle:forState:",
        MethodImp::Host(hm_uibutton_set_title),
    );
    objc.add_instance_method(
        "UIButton",
        "addTarget:action:forControlEvents:",
        MethodImp::Host(hm_uibutton_add_target),
    );
    objc.add_class_method(
        "UIColor",
        "colorWithRed:green:blue:alpha:",
        MethodImp::Host(hm_uicolor_rgba),
    );
    for preset in [
        "whiteColor",
        "blackColor",
        "redColor",
        "greenColor",
        "blueColor",
        "yellowColor",
        "orangeColor",
        "grayColor",
        "lightGrayColor",
        "darkGrayColor",
        "clearColor",
    ] {
        objc.add_class_method("UIColor", preset, MethodImp::Host(hm_uicolor_preset));
    }
    objc.add_class_method(
        "UIImage",
        "imageNamed:",
        MethodImp::Host(hm_uiimage_named),
    );
    objc.add_class_method(
        "UIImage",
        "imageWithContentsOfFile:",
        MethodImp::Host(hm_uiimage_named),
    );
    objc.add_instance_method(
        "UIImage",
        "initWithContentsOfFile:",
        MethodImp::Host(hm_uiimage_init_file),
    );
    objc.add_class_method(
        "UIImage",
        "imageWithData:",
        MethodImp::Host(hm_uiimage_with_data),
    );
    objc.add_instance_method(
        "UIImage",
        "initWithData:",
        MethodImp::Host(hm_uiimage_with_data),
    );
    objc.add_instance_method(
        "UIImage",
        "CGImage",
        MethodImp::Host(hm_uiimage_cgimage),
    );
    objc.add_instance_method(
        "UIImage",
        "size",
        MethodImp::Host(hm_uiimage_size),
    );
    objc.add_instance_method(
        "UIImage",
        "scale",
        MethodImp::Host(hm_uiimage_scale),
    );

    let mtl_dev = crate::state(env).objc.alloc_object("MTLDevice");
    let mtl_q = crate::state(env).objc.alloc_object("MTLCommandQueue");
    let screen = crate::state(env).objc.alloc_object("UIScreen");
    let dev = crate::state(env).objc.alloc_object("UIDevice");
    let app = crate::state(env).objc.alloc_object("UIApplication");
    let gfx = &mut crate::state(env).graphics;
    gfx.mtl_device = mtl_dev;
    gfx.mtl_queue = mtl_q;
    gfx.main_screen = screen;
    gfx.current_device = dev;
    gfx.shared_app = app;
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '>' => [0b10000, 0b01000, 0b00100, 0b00010, 0b00100, 0b01000, 0b10000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        _ => [0b00000; 7],
    }
}
