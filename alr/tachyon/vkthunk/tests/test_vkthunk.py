#!/usr/bin/env python3
"""Tests for vkthunk/gen_thunks.py.

Run directly:
    python3 alr/tachyon/vkthunk/tests/test_vkthunk.py

The suite:
  1. Runs the generator on real vk.xml.
  2. Checks the coverage report and generated-source invariants.
  3. Compiles the generated Rust module with rustc together with a tiny dummy
     host function table / harness and executes runtime tests (AAPCS64 argument
     mapping, FP register slots, stack args, pNext filtering/restore, extension
     filtering, trampoline return from vkGetInstanceProcAddr/vkGetDeviceProcAddr,
     hooks, Android fallbacks, host resolution via gipa/gdpa).
  4. If gcc and vulkan_core.h are available, cross-checks the generator's
     struct layout calculator against C sizeof() for a sample of structs.

Only the Python standard library and rustc are required. Skips cleanly if
vk.xml is absent.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
VKTHUNK_DIR = os.path.dirname(HERE)
sys.path.insert(0, VKTHUNK_DIR)

import gen_thunks  # noqa: E402


def find_xml():
    candidates = []
    env = os.environ.get("ALR_VK_XML") or os.environ.get("VK_XML")
    if env:
        candidates.append(env)
    candidates += [
        "/usr/share/vulkan/registry/vk.xml",
        os.path.join(VKTHUNK_DIR, "vk.xml"),
    ]
    for p in candidates:
        if p and os.path.isfile(p):
            return p
    return None


XML = find_xml()


RUST_HARNESS = r'''
#[path = "vkthunks.rs"]
mod vk;

use core::ffi::c_void;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::atomic::{AtomicU64, Ordering};

static REC: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

fn rec(i: usize) -> u64 {
    REC[i].load(Ordering::SeqCst)
}
fn setrec(i: usize, v: u64) {
    REC[i].store(v, Ordering::SeqCst);
}
fn clear_rec() {
    for r in REC.iter() {
        r.store(0, Ordering::SeqCst);
    }
}
fn cs(s: &str) -> *const c_char {
    CString::new(s).unwrap().into_raw()
}
fn check(cond: bool, msg: &str) {
    if !cond {
        eprintln!("FAIL: {}", msg);
        std::process::exit(1);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TestNode {
    stype: u32,
    _pad: u32,
    pnext: *mut TestNode,
}
fn node(stype: u32, pnext: *mut TestNode) -> TestNode {
    TestNode { stype, _pad: 0, pnext }
}

// ---- dummy host functions (the "tiny dummy host fn table") ---------------

unsafe extern "C" fn host_depth_bias(cb: u64, a: f32, b: f32, c: f32) {
    setrec(0, cb);
    setrec(1, a.to_bits() as u64);
    setrec(2, b.to_bits() as u64);
    setrec(3, c.to_bits() as u64);
}

unsafe extern "C" fn host_trace_rays(
    cb: u64, b1: u64, o1: u64, b2: u64, o2: u64, s2: u64, b3: u64, o3: u64, s3: u64,
    b4: u64, o4: u64, s4: u64, w: u32, h: u32, d: u32,
) {
    setrec(0, cb);
    setrec(1, b1); setrec(2, o1); setrec(3, b2); setrec(4, o2); setrec(5, s2);
    setrec(6, b3); setrec(7, o3); setrec(8, s3); setrec(9, b4); setrec(10, o4);
    setrec(11, s4); setrec(12, w as u64); setrec(13, h as u64); setrec(14, d as u64);
}

unsafe extern "C" fn host_create_buffer(
    dev: u64, info: *mut c_void, alloc: *mut c_void, out: *mut c_void,
) -> i32 {
    setrec(0, dev);
    setrec(1, info as usize as u64);
    setrec(2, alloc as usize as u64);
    setrec(3, out as usize as u64);
    if !out.is_null() {
        *(out as *mut u64) = 0xbeef;
    }
    -7
}

struct FeaturesState;
static FEATURES_DONE: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn host_features2(pd: u64, s: *mut c_void) {
    setrec(0, pd);
    setrec(1, s as usize as u64);
    if !s.is_null() {
        let n = s as *mut TestNode;
        setrec(2, (*n).pnext as usize as u64);
        if !(*n).pnext.is_null() {
            setrec(3, (*(*n).pnext).stype as u64);
            setrec(4, (*(*n).pnext).pnext as usize as u64);
        }
    }
    FEATURES_DONE.store(1, Ordering::SeqCst);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BindInfo {
    stype: u32,
    _pad: u32,
    pnext: *mut TestNode,
    buffer: u64,
    memory: u64,
    offset: u64,
}

unsafe extern "C" fn host_bind_memory2(dev: u64, count: u32, infos: *mut c_void) -> i32 {
    setrec(0, dev);
    setrec(1, count as u64);
    setrec(2, infos as usize as u64);
    let arr = infos as *mut BindInfo;
    if count >= 1 && !arr.is_null() {
        setrec(3, (*arr).pnext as usize as u64);
        setrec(4, (*(*arr).pnext).stype as u64);
    }
    if count >= 2 && !arr.is_null() {
        let second = arr.add(1);
        setrec(5, (*second).pnext as usize as u64);
        setrec(6, (*(*second).pnext).stype as u64);
    }
    0
}

fn make_ext(name: &str) -> vk::VkExtensionProperties {
    let mut p = vk::VkExtensionProperties::ZERO;
    let b = name.as_bytes();
    p.extension_name[..b.len()].copy_from_slice(b);
    p.spec_version = 70;
    p
}

unsafe extern "C" fn host_enum_inst(
    layer: *const c_char, count: *mut u32, props: *mut vk::VkExtensionProperties,
) -> i32 {
    let list = [
        make_ext("VK_KHR_swapchain"),
        make_ext("VK_KHR_wayland_surface"),
        make_ext("VK_EXT_descriptor_indexing"),
    ];
    if !layer.is_null() {
        setrec(10, 1);
    }
    if props.is_null() {
        *count = list.len() as u32;
        return 0;
    }
    let cap = *count as usize;
    let n = cap.min(list.len());
    for i in 0..n {
        *props.add(i) = list[i];
    }
    *count = n as u32;
    if n < list.len() { 5 } else { 0 }
}

unsafe extern "C" fn host_enum_dev(
    phys: u64, layer: *const c_char, count: *mut u32, props: *mut vk::VkExtensionProperties,
) -> i32 {
    setrec(11, phys);
    host_enum_inst(layer, count, props)
}

unsafe extern "C" fn host_enum_version(api: *mut c_void) -> i32 {
    if !api.is_null() {
        *(api as *mut u32) = 4206592; // 1.3.0
    }
    0
}

unsafe extern "C" fn host_get_phys_props(phys: u64, props: *mut c_void) {
    setrec(0, phys);
    setrec(1, props as usize as u64);
}

unsafe extern "C" fn host_cmd_set_line_width(cb: u64, w: f32) {
    setrec(0, cb);
    setrec(1, w.to_bits() as u64);
}

unsafe extern "C" fn host_create_fence(
    dev: u64, info: *mut c_void, alloc: *mut c_void, out: *mut c_void,
) -> i32 {
    setrec(0, dev);
    setrec(1, info as usize as u64);
    setrec(2, alloc as usize as u64);
    setrec(3, out as usize as u64);
    0
}

unsafe extern "C" fn host_create_device(
    phys: u64, info: *mut c_void, alloc: *mut c_void, out: *mut c_void,
) -> i32 {
    setrec(0, phys);
    setrec(1, info as usize as u64);
    setrec(2, alloc as usize as u64);
    setrec(3, out as usize as u64);
    let b = info as *mut u8;
    let cnt = *(b.add(vk::VK_DEVICE_CREATE_INFO_EXT_COUNT_OFF) as *const u32);
    setrec(4, cnt as u64);
    let names = *(b.add(vk::VK_DEVICE_CREATE_INFO_EXT_NAMES_OFF) as *const *const *const c_char);
    if cnt >= 1 && !names.is_null() {
        let n0 = CStr::from_ptr(*names).to_str().unwrap_or("");
        setrec(5, if n0 == "VK_KHR_swapchain" { 1 } else { 0 });
    }
    if cnt >= 2 && !names.is_null() {
        let n1 = CStr::from_ptr(*names.add(1)).to_str().unwrap_or("");
        setrec(6, if n1 == "VK_KHR_swapchain" { 1 } else { 0 });
    }
    let pnext = *(b.add(8) as *const *mut TestNode);
    setrec(7, pnext as usize as u64);
    if !pnext.is_null() {
        setrec(8, (*pnext).stype as u64);
    }
    if !out.is_null() {
        *(out as *mut u64) = 0xdeadbeef;
    }
    0
}

unsafe extern "C" fn host_queue_present(queue: u64, info: *mut c_void) -> i32 {
    setrec(0, queue);
    setrec(1, info as usize as u64);
    setrec(2, 0xAAAA);
    0
}

unsafe fn ptr_from_fn_enum_version() -> *mut c_void {
    let p: unsafe extern "C" fn(*mut c_void) -> i32 = host_enum_version;
    p as *mut c_void
}
unsafe fn ptr_from_fn_get_props() -> *mut c_void {
    let p: unsafe extern "C" fn(u64, *mut c_void) = host_get_phys_props;
    p as *mut c_void
}
unsafe fn ptr_from_fn_line_width() -> *mut c_void {
    let p: unsafe extern "C" fn(u64, f32) = host_cmd_set_line_width;
    p as *mut c_void
}

static GIPA_CALLS: AtomicU64 = AtomicU64::new(0);
static GDPA_CALLS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn dummy_gipa(inst: *mut c_void, name: *const c_char) -> *mut c_void {
    GIPA_CALLS.fetch_add(1, Ordering::SeqCst);
    setrec(20, inst as usize as u64);
    let n = CStr::from_ptr(name).to_str().unwrap_or("");
    match n {
        "vkEnumerateInstanceVersion" => ptr_from_fn_enum_version(),
        "vkGetPhysicalDeviceProperties" => ptr_from_fn_get_props(),
        _ => core::ptr::null_mut(),
    }
}

unsafe extern "C" fn dummy_gdpa(dev: *mut c_void, name: *const c_char) -> *mut c_void {
    GDPA_CALLS.fetch_add(1, Ordering::SeqCst);
    setrec(21, dev as usize as u64);
    let n = CStr::from_ptr(name).to_str().unwrap_or("");
    match n {
        "vkCmdSetLineWidth" => ptr_from_fn_line_width(),
        _ => core::ptr::null_mut(),
    }
}

unsafe extern "C" fn hook_present(args: *const u64, ret: *mut u64) {
    setrec(15, *args.add(0));
    setrec(16, *args.add(1));
    setrec(17, 1);
    if !ret.is_null() {
        *ret = 0x1234;
    }
}

fn test_direct_arg_mapping() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let name = cs("vkCmdSetDepthBias");
        check(vk::set_host_fn(name, host_depth_bias as *const () as *mut c_void),
              "set_host_fn depth bias");
        let mut args = [0u64; 24];
        args[0] = 0x1111;
        args[8] = 1.5f32.to_bits() as u64;
        args[9] = 2.5f32.to_bits() as u64;
        args[10] = 3.5f32.to_bits() as u64;
        let mut ret = 0u64;
        vk::vkCmdSetDepthBias_thunk(args.as_ptr(), &mut ret);
        check(rec(0) == 0x1111, "depthBias commandBuffer");
        check(rec(1) == 1.5f32.to_bits() as u64, "depthBias arg float 0");
        check(rec(2) == 2.5f32.to_bits() as u64, "depthBias arg float 1");
        check(rec(3) == 3.5f32.to_bits() as u64, "depthBias arg float 2");
        check(ret == 0, "depthBias ret");
    }
}

fn test_stack_args() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let name = cs("vkCmdTraceRaysNV");
        check(vk::set_host_fn(name, host_trace_rays as *const () as *mut c_void),
              "set_host_fn trace rays");
        let mut args = [0u64; 24];
        for i in 0..8 {
            args[i] = 0x100 + i as u64;
        }
        // args[8..16] are v0..v7, unused here; stack args start at index 16.
        for i in 0..7 {
            args[16 + i] = 0x200 + i as u64;
        }
        let mut ret = 0u64;
        vk::vkCmdTraceRaysNV_thunk(args.as_ptr(), &mut ret);
        for i in 0..8 {
            check(rec(i) == 0x100 + i as u64, "trace ray gp arg");
        }
        for i in 0..7 {
            if i < 4 {
                check(rec(8 + i) == 0x200 + i as u64, "trace ray stack arg");
            } else {
                check(rec(8 + i) == 0x200 + i as u64, "trace ray stack arg u32");
            }
        }
        // indices 12..14 are u32 stack args
        check(rec(12) == 0x204, "trace width");
        check(rec(13) == 0x205, "trace height");
        check(rec(14) == 0x206, "trace depth");
        check(ret == 0, "trace ret");
    }
}

fn test_points_and_result() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let info = node(12, core::ptr::null_mut()); // VkBufferCreateInfo sType
        let out_ptr = 0x4444u64;
        let name = cs("vkCreateBuffer");
        check(vk::set_host_fn(name, host_create_buffer as *const () as *mut c_void),
              "set_host_fn create buffer");
        let mut args = [0u64; 16];
        args[0] = 0x77;
        args[1] = (&info as *const TestNode) as usize as u64;
        args[2] = 0x2000;
        args[3] = (&out_ptr as *const u64) as usize as u64;
        let mut ret = 0u64;
        vk::vkCreateBuffer_thunk(args.as_ptr(), &mut ret);
        check(rec(0) == 0x77, "createBuffer device");
        check(rec(1) == (&info as *const TestNode) as usize as u64, "createBuffer info pointer pass-through");
        check(rec(2) == 0x2000, "createBuffer allocator pointer pass-through");
        check(rec(3) == (&out_ptr as *const u64) as usize as u64, "createBuffer out pointer");
        check((ret as u32) == 0xfffffff9u32, "VkResult -7 stored zero-extended");
    }
}

fn test_pnext_filter_and_restore() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let denied_st = vk::DENIED_STYPES[0];
        let mut tail = Box::new(node(2, core::ptr::null_mut()));
        let tail_ptr: *mut TestNode = &mut *tail;
        let mut denied = Box::new(node(denied_st, tail_ptr));
        let denied_ptr: *mut TestNode = &mut *denied;
        let mut head = Box::new(node(1, denied_ptr));
        let head_ptr: *mut TestNode = &mut *head;

        let name = cs("vkGetPhysicalDeviceFeatures2");
        check(vk::set_host_fn(name, host_features2 as *const () as *mut c_void),
              "set_host_fn features2");
        let mut args = [0u64; 16];
        args[0] = 0x42;
        args[1] = head_ptr as usize as u64;
        let mut ret = 0u64;
        vk::vkGetPhysicalDeviceFeatures2_thunk(args.as_ptr(), &mut ret);
        check(rec(0) == 0x42, "features2 physdev pass-through");
        check(rec(1) == head_ptr as usize as u64, "features2 struct ptr pass-through");
        check(rec(2) == tail_ptr as usize as u64, "denied node unlinked before host call");
        check(rec(3) == 2, "tail stype visible to host");
        check(rec(4) == 0, "tail pnext null");
        // restored after call
        check((*head_ptr).pnext == denied_ptr, "pNext chain restored");
        check((*denied_ptr).pnext == tail_ptr, "denied node link untouched");
        // drop boxes only after raw accesses
        let _ = (&mut tail, &mut denied, &mut head);
    }
}

fn test_array_pnext_filter_and_restore() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let denied_st = vk::DENIED_STYPES[0];
        let mut tail0 = Box::new(node(2, core::ptr::null_mut()));
        let tail0p: *mut TestNode = &mut *tail0;
        let mut d0 = Box::new(node(denied_st, tail0p));
        let d0p: *mut TestNode = &mut *d0;
        let mut tail1 = Box::new(node(3, core::ptr::null_mut()));
        let tail1p: *mut TestNode = &mut *tail1;
        let mut d1 = Box::new(node(denied_st, tail1p));
        let d1p: *mut TestNode = &mut *d1;

        let mut infos = [
            BindInfo { stype: 42, _pad: 0, pnext: d0p, buffer: 1, memory: 2, offset: 3 },
            BindInfo { stype: 42, _pad: 0, pnext: d1p, buffer: 4, memory: 5, offset: 6 },
        ];
        let name = cs("vkBindBufferMemory2");
        check(vk::set_host_fn(name, host_bind_memory2 as *const () as *mut c_void),
              "set_host_fn bind2");
        let mut args = [0u64; 16];
        args[0] = 0x99;
        args[1] = 2;
        args[2] = infos.as_mut_ptr() as usize as u64;
        let mut ret = 0u64;
        vk::vkBindBufferMemory2_thunk(args.as_ptr(), &mut ret);
        check(rec(0) == 0x99, "bind2 device");
        check(rec(1) == 2, "bind2 count");
        check(rec(3) == tail0p as usize as u64, "bind2 info0 chain filtered to tail");
        check(rec(5) == tail1p as usize as u64, "bind2 info1 chain filtered to tail");
        check(rec(4) == 2 && rec(6) == 3, "bind2 tails stype");
        check(infos[0].pnext == d0p, "bind2 info0 restored");
        check(infos[1].pnext == d1p, "bind2 info1 restored");
        check((*d0p).pnext == tail0p && (*d1p).pnext == tail1p, "bind2 denied links intact");
    }
}

fn test_extension_filtering_instance_and_device() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let name = cs("vkEnumerateInstanceExtensionProperties");
        check(vk::set_host_fn(name, host_enum_inst as *const () as *mut c_void),
              "set host enum inst");
        let mut count: u32 = 0;
        let mut args = [0u64; 16];
        args[0] = 0; // no layer
        args[1] = (&mut count as *mut u32) as usize as u64;
        args[2] = 0;
        let mut ret = 0u64;
        vk::vkEnumerateInstanceExtensionProperties_thunk(args.as_ptr(), &mut ret);
        check(ret == 0, "enum count query result");
        check(count == 2, "enum count filtered wayland out");

        let mut props = [vk::VkExtensionProperties::ZERO; 8];
        let mut cap: u32 = 8;
        args[1] = (&mut cap as *mut u32) as usize as u64;
        args[2] = props.as_mut_ptr() as usize as u64;
        vk::vkEnumerateInstanceExtensionProperties_thunk(args.as_ptr(), &mut ret);
        check(ret == 0 && cap == 2, "enum full result");
        let n0 = CStr::from_ptr(props[0].extension_name.as_ptr() as *const c_char).to_str().unwrap();
        let n1 = CStr::from_ptr(props[1].extension_name.as_ptr() as *const c_char).to_str().unwrap();
        check(n0 == "VK_KHR_swapchain", "enum first allowed ext");
        check(n1 == "VK_EXT_descriptor_indexing", "enum second allowed ext");

        let mut cap1: u32 = 1;
        args[1] = (&mut cap1 as *mut u32) as usize as u64;
        args[2] = props.as_mut_ptr() as usize as u64;
        vk::vkEnumerateInstanceExtensionProperties_thunk(args.as_ptr(), &mut ret);
        check((ret as u32) == 5, "enum incomplete");
        check(cap1 == 1, "enum incomplete count");

        // Non-null layer: pass straight through, not filtered.
        let mut cap3: u32 = 3;
        let layer = cs("some_layer");
        args[0] = layer as usize as u64;
        args[1] = (&mut cap3 as *mut u32) as usize as u64;
        args[2] = props.as_mut_ptr() as usize as u64;
        vk::vkEnumerateInstanceExtensionProperties_thunk(args.as_ptr(), &mut ret);
        check(ret == 0 && cap3 == 3, "enum layer passthrough");

        // Device extension enumeration path (4 args).
        let dname = cs("vkEnumerateDeviceExtensionProperties");
        check(vk::set_host_fn(dname, host_enum_dev as *const () as *mut c_void),
              "set host enum dev");
        let mut dcount: u32 = 0;
        let mut dargs = [0u64; 16];
        dargs[0] = 0xabc;
        dargs[1] = 0;
        dargs[2] = (&mut dcount as *mut u32) as usize as u64;
        dargs[3] = 0;
        vk::vkEnumerateDeviceExtensionProperties_thunk(dargs.as_ptr(), &mut ret);
        check(ret == 0 && dcount == 2 && rec(11) == 0xabc,
              "device enum filtered/count");
    }
}

fn test_create_device_filters_and_tracks_handle() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        let name = cs("vkCreateDevice");
        check(vk::set_host_fn(name, host_create_device as *const () as *mut c_void),
              "set host create device");
        let denied_st = vk::DENIED_STYPES[0];
        let mut tail = Box::new(node(2, core::ptr::null_mut()));
        let tail_ptr: *mut TestNode = &mut *tail;
        let mut denied = Box::new(node(denied_st, tail_ptr));
        let denied_ptr: *mut TestNode = &mut *denied;

        let names = [
            cs("VK_KHR_swapchain"),
            cs("VK_KHR_wayland_surface"),
            cs("VK_ANDROID_native_buffer"),
        ];
        let mut info = [0u8; 128];
        let info_ptr = info.as_mut_ptr();
        *(info_ptr.add(8) as *mut *mut TestNode) = denied_ptr;
        *(info_ptr.add(vk::VK_DEVICE_CREATE_INFO_EXT_COUNT_OFF) as *mut u32) = 3;
        *(info_ptr.add(vk::VK_DEVICE_CREATE_INFO_EXT_NAMES_OFF) as *mut *const *const c_char) =
            names.as_ptr();
        let mut out: u64 = 0;
        let mut args = [0u64; 16];
        args[0] = 0x42;
        args[1] = info_ptr as usize as u64;
        args[2] = 0;
        args[3] = (&mut out as *mut u64) as usize as u64;
        let mut ret = 0u64;
        vk::vkCreateDevice_thunk(args.as_ptr(), &mut ret);
        check(ret == 0, "createDevice ret");
        check(rec(4) == 1, "createDevice filtered count (only swapchain kept)");
        check(rec(5) == 1, "createDevice kept allowed ext name");
        check(rec(7) == tail_ptr as usize as u64, "createDevice pNext denied stripped for host");
        check(rec(8) == 2, "createDevice pNext tail visible");
        check(vk::stored_device() == 0xdeadbeef, "createDevice captured device handle");
        // guest struct restored
        check(*(info_ptr.add(vk::VK_DEVICE_CREATE_INFO_EXT_COUNT_OFF) as *const u32) == 3,
              "createDevice count restored");
        check(*(info_ptr.add(vk::VK_DEVICE_CREATE_INFO_EXT_NAMES_OFF) as *const *const *const c_char)
              == names.as_ptr(), "createDevice names ptr restored");
        check(*(info_ptr.add(8) as *const *mut TestNode) == denied_ptr,
              "createDevice pNext restored");
        check(CStr::from_ptr(names[0]).to_str().unwrap() == "VK_KHR_swapchain",
              "createDevice guest names untouched");
        let _ = (&mut tail, &mut denied);
    }
}

fn test_gipa_gdpa_trampolines() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        // vkGetInstanceProcAddr -> thunk trampolines
        let mut args = [0u64; 16];
        let mut ret = 0u64;
        args[0] = 0x1234;
        args[1] = cs("vkCmdSetDepthBias") as usize as u64;
        vk::vkGetInstanceProcAddr_thunk(args.as_ptr(), &mut ret);
        check(ret == vk::vkCmdSetDepthBias_thunk as usize as u64,
              "gipa returns thunk for vkCmdSetDepthBias");
        check(vk::stored_instance() == 0x1234, "gipa updates stored instance");
        args[1] = cs("vkGetDeviceProcAddr") as usize as u64;
        vk::vkGetInstanceProcAddr_thunk(args.as_ptr(), &mut ret);
        check(ret == vk::vkGetDeviceProcAddr_thunk as usize as u64,
              "gipa returns gdpa thunk");
        args[1] = cs("vkGetInstanceProcAddr") as usize as u64;
        vk::vkGetInstanceProcAddr_thunk(args.as_ptr(), &mut ret);
        check(ret == vk::vkGetInstanceProcAddr_thunk as usize as u64,
              "gipa returns gipa thunk");
        args[1] = cs("vkNotACommand") as usize as u64;
        vk::vkGetInstanceProcAddr_thunk(args.as_ptr(), &mut ret);
        check(ret == 0, "gipa unknown name returns null");
        args[1] = cs("vkCreateWaylandSurfaceKHR") as usize as u64;
        vk::vkGetInstanceProcAddr_thunk(args.as_ptr(), &mut ret);
        check(ret == 0, "gipa denied-ext command returns null");

        // vkGetDeviceProcAddr -> device-scope thunks only
        let mut dargs = [0u64; 16];
        dargs[0] = 0x5678;
        dargs[1] = cs("vkCmdSetDepthBias") as usize as u64;
        vk::vkGetDeviceProcAddr_thunk(dargs.as_ptr(), &mut ret);
        check(ret == vk::vkCmdSetDepthBias_thunk as usize as u64,
              "gdpa returns device thunk");
        check(vk::stored_device() == 0x5678, "gdpa updates stored device");
        dargs[1] = cs("vkCreateInstance") as usize as u64;
        vk::vkGetDeviceProcAddr_thunk(dargs.as_ptr(), &mut ret);
        check(ret == 0, "gdpa returns null for global command");
        dargs[1] = cs("vkGetDeviceProcAddr") as usize as u64;
        vk::vkGetDeviceProcAddr_thunk(dargs.as_ptr(), &mut ret);
        check(ret == vk::vkGetDeviceProcAddr_thunk as usize as u64,
              "gdpa returns itself");

        // Hook dispatch on special command
        vk::reset_cache();
        clear_rec();
        let pname = cs("vkQueuePresentKHR");
        check(vk::set_hook(pname, hook_present as *const () as *mut c_void),
              "set present hook");
        let mut present_info = [0u64; 12];
        let mut hargs = [0u64; 16];
        hargs[0] = 0x321;
        hargs[1] = present_info.as_mut_ptr() as usize as u64;
        vk::vkQueuePresentKHR_thunk(hargs.as_ptr(), &mut ret);
        check(rec(17) == 1 && rec(15) == 0x321, "present hook invoked with raw args");
        check(ret == 0x1234, "present hook ret value");
        // remove hook: falls through to host call
        check(vk::set_hook(pname, core::ptr::null_mut()), "clear present hook");
        check(vk::set_host_fn(pname, host_queue_present as *const () as *mut c_void),
              "set present host fn");
        clear_rec();
        vk::vkQueuePresentKHR_thunk(hargs.as_ptr(), &mut ret);
        check(rec(0) == 0x321 && rec(2) == 0xAAAA && ret == 0,
              "present host fallback after hook cleared");
    }
}

fn test_resolution_via_gipa_gdpa() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        vk::set_host_proc_addrs(dummy_gipa as *const () as *mut c_void,
                                dummy_gdpa as *const () as *mut c_void);
        // gipa thunk sets stored instance
        let mut gargs = [0u64; 16];
        let mut ret = 0u64;
        gargs[0] = 0x1234;
        gargs[1] = cs("vkEnumerateInstanceVersion") as usize as u64;
        vk::vkGetInstanceProcAddr_thunk(gargs.as_ptr(), &mut ret);
        check(ret == vk::vkEnumerateInstanceVersion_thunk as usize as u64,
              "gipa trampoline for instance version");
        check(vk::stored_instance() == 0x1234, "stored instance updated");

        // global command resolves via dlsym miss -> dummy gipa(0, name)
        let mut ver: u32 = 0;
        let mut args = [0u64; 16];
        args[0] = (&mut ver as *mut u32) as usize as u64;
        vk::vkEnumerateInstanceVersion_thunk(args.as_ptr(), &mut ret);
        check(ret == 0 && ver == 4206592, "global command resolved via gipa");
        check(rec(20) == 0, "global command asked gipa with null instance");

        // instance-stored physical-device command uses stored instance
        let mut props = [0u8; 64];
        args[0] = 0x5555;
        args[1] = props.as_mut_ptr() as usize as u64;
        vk::vkGetPhysicalDeviceProperties_thunk(args.as_ptr(), &mut ret);
        check(rec(0) == 0x5555, "get phys props got physicalDevice");
        check(rec(1) == props.as_mut_ptr() as usize as u64, "get phys props out ptr");
        check(rec(20) == 0x1234, "instance-stored command used stored instance");

        // device-stored command uses stored device and dummy gdpa
        let mut dargs = [0u64; 16];
        dargs[0] = 0x5678;
        dargs[1] = cs("vkCmdSetLineWidth") as usize as u64;
        vk::vkGetDeviceProcAddr_thunk(dargs.as_ptr(), &mut ret);
        check(vk::stored_device() == 0x5678, "stored device set");
        clear_rec();
        let mut cargs = [0u64; 16];
        cargs[0] = 0x9999;
        cargs[8] = 3.25f32.to_bits() as u64;
        vk::vkCmdSetLineWidth_thunk(cargs.as_ptr(), &mut ret);
        check(rec(0) == 0x9999 && rec(1) == 3.25f32.to_bits() as u64,
              "device command args mapped");
        check(rec(21) == 0x5678, "gdpa called with stored device");
    }
}

fn test_missing_and_fallbacks() {
    unsafe {
        vk::reset_cache();
        clear_rec();
        vk::set_host_proc_addrs(dummy_gipa as *const () as *mut c_void,
                                dummy_gdpa as *const () as *mut c_void);
        let before = vk::missing_call_count();
        let info = node(8, core::ptr::null_mut()); // VkFenceCreateInfo
        let mut out: u64 = 0;
        let mut args = [0u64; 16];
        args[0] = 0x44;
        args[1] = (&info as *const TestNode) as usize as u64;
        args[2] = 0;
        args[3] = (&mut out as *mut u64) as usize as u64;
        let mut ret = 0u64;
        vk::vkCreateFence_thunk(args.as_ptr(), &mut ret);
        check((ret as u32) == 0xfffffff9u32, "missing VkResult fallback -7");
        check(vk::missing_call_count() > before, "missing counter incremented");

        // Gralloc usage fallbacks without host implementation
        let mut usage: i32 = 0;
        let mut gargs = [0u64; 16];
        gargs[0] = 0x1;
        gargs[3] = (&mut usage as *mut i32) as usize as u64;
        vk::vkGetSwapchainGrallocUsageANDROID_thunk(gargs.as_ptr(), &mut ret);
        check(ret == 0 && usage == 0x333, "gralloc usage1 fallback");

        let mut consumer: u64 = 99;
        let mut producer: u64 = 0;
        gargs[4] = (&mut consumer as *mut u64) as usize as u64;
        gargs[5] = (&mut producer as *mut u64) as usize as u64;
        vk::vkGetSwapchainGrallocUsage2ANDROID_thunk(gargs.as_ptr(), &mut ret);
        check(ret == 0 && consumer == 0 && producer == 0x333,
              "gralloc usage2 fallback");

        let mut usage34: u64 = 0;
        let mut a34 = [0u64; 16];
        a34[0] = 1;
        a34[1] = 0;
        a34[2] = (&mut usage34 as *mut u64) as usize as u64;
        vk::vkGetSwapchainGrallocUsage3ANDROID_thunk(a34.as_ptr(), &mut ret);
        check(ret == 0 && usage34 == 0x333, "gralloc usage3 fallback");
        vk::vkGetSwapchainGrallocUsage4ANDROID_thunk(a34.as_ptr(), &mut ret);
        check(ret == 0, "gralloc usage4 fallback callable");

        let mut fencefd: i32 = 7;
        let mut args2 = [0u64; 16];
        args2[4] = (&mut fencefd as *mut i32) as usize as u64;
        vk::vkQueueSignalReleaseImageANDROID_thunk(args2.as_ptr(), &mut ret);
        check(ret == 0 && fencefd == -1, "signal release fallback fd -1");

        let mut aqargs = [0u64; 16];
        aqargs[2] = (-1i32) as i64 as u64;
        vk::vkAcquireImageANDROID_thunk(aqargs.as_ptr(), &mut ret);
        check(ret == 0, "acquire image fallback");
    }
}

fn main() {
    test_direct_arg_mapping();
    test_stack_args();
    test_points_and_result();
    test_pnext_filter_and_restore();
    test_array_pnext_filter_and_restore();
    test_extension_filtering_instance_and_device();
    test_create_device_filters_and_tracks_handle();
    test_gipa_gdpa_trampolines();
    test_resolution_via_gipa_gdpa();
    test_missing_and_fallbacks();
    check(FEATURES_DONE.load(Ordering::SeqCst) == 1, "features2 host called");
    println!("ALL RUST TESTS PASSED");
}
'''


class VkThunkTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if XML is None:
            raise unittest.SkipTest("vk.xml not found")
        cls.gen = gen_thunks.Generator(XML)
        cls.rust = cls.gen.generate_rust()
        cls.cov = cls.gen.coverage()
        cls.tmp = tempfile.mkdtemp(prefix="vkthunk-test-")
        cls.rs_path = os.path.join(cls.tmp, "vkthunks.rs")
        with open(cls.rs_path, "w") as f:
            f.write(cls.rust)

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "tmp", None):
            shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_coverage_report_classes(self):
        c = self.cov
        self.assertGreater(c["total_commands"], 800)
        classes = c["classes"]
        self.assertEqual(sum(classes.values()), c["total_commands"])
        self.assertGreater(classes["passthrough"], 0)
        self.assertGreater(classes["pnext_filter"], 0)
        self.assertGreater(classes["special"], 0)
        self.assertEqual(classes["handle_remap"], 0)
        self.assertGreater(c["allowed_extensions_count"], 100)
        self.assertGreater(len(c["denied_extensions"]), 0)
        self.assertGreater(c["denied_stypes_count"], 0)
        self.assertIn("vkGetInstanceProcAddr", c["special_commands"]["gipa"])
        self.assertIn("vkGetDeviceProcAddr", c["special_commands"]["gdpa"])
        self.assertIn("vkQueuePresentKHR", c["special_commands"]["generic"])
        self.assertIn("vkGetSwapchainGrallocUsageANDROID",
                      c["special_commands"]["gralloc_usage1"])
        self.assertIn("vkGetSwapchainGrallocUsage2ANDROID",
                      c["special_commands"]["gralloc_usage2"])
        self.assertIn("vkGetSwapchainGrallocUsage3ANDROID",
                      c["special_commands"]["gralloc_usage34"])
        self.assertIn("vkGetSwapchainGrallocUsage4ANDROID",
                      c["special_commands"]["gralloc_usage34"])
        self.assertIn("vkGetAndroidHardwareBufferPropertiesANDROID",
                      c["special_commands"]["ahb_props"])
        self.assertIn("vkGetMemoryAndroidHardwareBufferANDROID",
                      c["special_commands"]["ahb_memory"])
        self.assertEqual(c["supplemental_commands"],
                         ["vkGetSwapchainGrallocUsage3ANDROID",
                          "vkGetSwapchainGrallocUsage4ANDROID"])
        self.assertGreater(c["aliases"], 0)
        self.assertEqual(c["max_args_slots"], 16 + c["max_stack_words"])

    def test_source_invariants(self):
        rust = self.rust
        total = self.cov["total_commands"]
        fns = re.findall(
            r'pub unsafe extern "C" fn (\w+)_thunk\(args: \*const u64, ret: \*mut u64\)',
            rust)
        self.assertEqual(len(fns), total)
        # samples of required API / special cases
        for name in ("vkGetInstanceProcAddr", "vkGetDeviceProcAddr",
                     "vkQueuePresentKHR", "vkGetSwapchainGrallocUsageANDROID",
                     "vkGetAndroidHardwareBufferPropertiesANDROID"):
            self.assertIn(name, fns)
        self.assertIn("pub static EXTENSION_ALLOW", rust)
        self.assertIn("pub static EXTENSION_DENY", rust)
        self.assertIn("pub static DENIED_STYPES", rust)
        self.assertIn("pub unsafe extern \"C\" fn vkCreateDevice_thunk", rust)
        # Argument slot layout for float args must use v-register image slots 8..15
        m = re.search(r'fn vkCmdSetDepthBias_thunk.*?\n\}', rust, re.S)
        self.assertIsNotNone(m)
        self.assertIn("*args.add(8)", m.group(0))
        self.assertIn("*args.add(9)", m.group(0))
        self.assertIn("*args.add(10)", m.group(0))
        # Stack args must begin at index 16 (after v0..v7 image)
        m = re.search(r'fn vkCmdTraceRaysNV_thunk.*?\n\}', rust, re.S)
        self.assertIsNotNone(m)
        self.assertIn("*args.add(16)", m.group(0))
        self.assertIn("*args.add(22)", m.group(0))
        # No direct allocation in the generic call path (Vec only in enum helpers)
        self.assertIn("HOST_FNS[IDX].load(Ordering::Relaxed)", rust)
        self.assertNotIn("dyn ", rust)

    def test_compiles_with_rustc(self):
        rlib = os.path.join(self.tmp, "libvkthunks.rlib")
        proc = subprocess.run(
            ["rustc", "--edition=2021", "--crate-type", "lib", "-O",
             self.rs_path, "-o", rlib],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.assertEqual(proc.returncode, 0,
                         "rustc lib compile failed:\n" + proc.stderr[:8000])

    def test_runtime_harness(self):
        if shutil.which("rustc") is None:
            self.skipTest("rustc not available")
        main_rs = os.path.join(self.tmp, "main.rs")
        with open(main_rs, "w") as f:
            f.write(RUST_HARNESS)
        exe = os.path.join(self.tmp, "vkthunk-tests")
        proc = subprocess.run(
            ["rustc", "--edition=2021", "-O", main_rs, "-o", exe],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.assertEqual(proc.returncode, 0,
                         "rustc harness compile failed:\n" + proc.stderr[:8000])
        run = subprocess.run([exe], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             text=True, timeout=30)
        self.assertEqual(run.returncode, 0,
                         "harness failed:\nstdout=%s\nstderr=%s" %
                         (run.stdout, run.stderr))
        self.assertIn("ALL RUST TESTS PASSED", run.stdout)

    def test_struct_sizes_match_c_header_sample(self):
        if shutil.which("gcc") is None:
            self.skipTest("gcc not available")
        if not os.path.isfile("/usr/include/vulkan/vulkan_core.h"):
            self.skipTest("vulkan_core.h not available")
        names = [
            "VkInstanceCreateInfo", "VkDeviceCreateInfo", "VkSubmitInfo",
            "VkSubmitInfo2", "VkBindBufferMemoryInfo", "VkBindImageMemoryInfo",
            "VkPhysicalDeviceProperties", "VkPhysicalDeviceProperties2",
            "VkPhysicalDeviceFeatures2", "VkQueueFamilyProperties2",
            "VkExtensionProperties", "VkSwapchainCreateInfoKHR",
            "VkPresentInfoKHR", "VkGraphicsPipelineCreateInfo",
            "VkComputePipelineCreateInfo", "VkWriteDescriptorSet",
            "VkCopyDescriptorSet", "VkMemoryBarrier", "VkImageMemoryBarrier",
            "VkBufferMemoryBarrier", "VkDeviceQueueCreateInfo",
            "VkCommandBufferAllocateInfo", "VkDescriptorSetAllocateInfo",
            "VkBufferCreateInfo", "VkImageCreateInfo", "VkImageViewCreateInfo",
            "VkSamplerCreateInfo", "VkFramebufferCreateInfo",
            "VkRenderPassCreateInfo", "VkShaderModuleCreateInfo",
            "VkPipelineLayoutCreateInfo", "VkDescriptorSetLayoutCreateInfo",
            "VkDescriptorPoolCreateInfo", "VkCommandPoolCreateInfo",
            "VkFenceCreateInfo", "VkSemaphoreCreateInfo", "VkEventCreateInfo",
            "VkQueryPoolCreateInfo", "VkBufferViewCreateInfo",
            "VkPipelineCacheCreateInfo", "VkRayTracingPipelineCreateInfoKHR",
            "VkAccelerationStructureBuildGeometryInfoKHR",
            "VkShaderCreateInfoEXT", "VkPipelineExecutablePropertiesKHR",
            "VkVideoSessionMemoryRequirementsKHR",
            "VkBindVideoSessionMemoryInfoKHR",
            "VkDescriptorBufferBindingInfoEXT", "VkMicromapBuildInfoEXT",
            "VkShaderInstrumentationMetricDescriptionARM",
            "VkDataGraphPipelinePropertyQueryResultARM",
        ]
        src = ["#include <stdio.h>", "#include <vulkan/vulkan_core.h>", "int main(){"]
        for n in names:
            src.append('printf("%s %%zu\\n", sizeof(%s));' % (n, n))
        src.append("return 0;}")
        cpath = os.path.join(self.tmp, "sizes.c")
        bpath = os.path.join(self.tmp, "sizes")
        with open(cpath, "w") as f:
            f.write("\n".join(src))
        cp = subprocess.run(["gcc", "-O0", cpath, "-o", bpath],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if cp.returncode != 0:
            self.skipTest("vulkan_core.h version mismatch: " + cp.stderr[:500])
        out = subprocess.check_output([bpath], text=True)
        for line in out.strip().splitlines():
            n, sz = line.split()
            self.assertEqual(self.gen.layout.size_align(n)[0], int(sz),
                             "layout mismatch for " + n)


if __name__ == "__main__":
    unittest.main(verbosity=2)
