#!/usr/bin/env python3
"""Generate direct host-side Vulkan thunks from Khronos vk.xml.

The generated Rust module exposes one thunk per Vulkan entry point:

    pub unsafe extern "C" fn vkFoo_thunk(args: *const u64, ret: *mut u64)

`args` is an AAPCS64 register+stack image:
    args[0..8]   x0..x7 (integer/pointer argument registers)
    args[8..16]  v0..v7 raw 64-bit FP/SIMD register images (float in low 32 bits)
    args[16..]   stack argument words at guest SP + 8*i (one u64 per slot)

Because guest and host share one 64-bit little-endian address space, pointers and
Vulkan struct layouts pass straight through.  The thunk unpacks the guest call
state, calls the real host function (resolved via vkGetInstanceProcAddr /
vkGetDeviceProcAddr / dlsym), and writes the integer/pointer result to *ret.

The module also exposes extension allow/deny policy, extension-list filtering,
pNext-chain filtering for denied extension structs, thunk trampolines for
vkGetInstanceProcAddr/vkGetDeviceProcAddr, and optional hooks for the WSI /
Android / frame-export special cases.

Usage:
    python3 gen_thunks.py [vk.xml] [-o vkthunks.rs] [--coverage cov.json]

Only the Python standard library is used.  The emitted Rust uses std only.
"""

import argparse
import hashlib
import json
import os
import re
import sys
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from typing import Dict, List, Optional, Set, Tuple

# ---------------------------------------------------------------------------
# Optional dependencies / policy

CLASS_PASSTHROUGH = 0
CLASS_PNEXT_FILTER = 1
CLASS_HANDLE_REMAP = 2
CLASS_SPECIAL = 3

CLASS_LABELS = {
    CLASS_PASSTHROUGH: "passthrough",
    CLASS_PNEXT_FILTER: "pnext_filter",
    CLASS_HANDLE_REMAP: "handle_remap",
    CLASS_SPECIAL: "special",
}

SCOPE_GLOBAL = 0
SCOPE_INSTANCE_ARG0 = 1
SCOPE_INSTANCE_STORED = 2
SCOPE_DEVICE_ARG0 = 3
SCOPE_DEVICE_STORED = 4

SCOPE_LABELS = {
    SCOPE_GLOBAL: "global",
    SCOPE_INSTANCE_ARG0: "instance_arg0",
    SCOPE_INSTANCE_STORED: "instance_stored",
    SCOPE_DEVICE_ARG0: "device_arg0",
    SCOPE_DEVICE_STORED: "device_stored",
}

# Extensions from window systems / platforms that do not exist in the Android
# guest WSI path.  They are hidden from enumeration and their structs are
# stripped from pNext chains.  This list can be edited without touching the
# generator logic.
DENY_PLATFORMS = {
    "win32", "xlib", "xcb", "wayland", "metal", "ios", "macos", "ggp",
    "fuchsia", "qnx", "ohos", "directfb", "ubm", "vi", "screen", "xlib_xrandr",
}
EXPLICIT_DENY_EXTENSIONS = {
    "VK_KHR_mir_surface",
    "VK_MVK_moltenvk",
    "VK_KHR_portability_subset",
    "VK_RFIVE_view_surface",
    "VK_RENKU_surface",
    "VK_ANDROID_extension_738",
}

# VK_ANDROID_native_buffer is supported="disabled" in vk.xml: it is the
# internal Android loader<->ICD WSI extension.  The Android loader / frame
# export path needs it, so keep it in the allow list and expose its commands.
MANUAL_ALLOW_EXTENSIONS = ["VK_ANDROID_native_buffer"]

# Extension names stripped from VkInstanceCreateInfo/VkDeviceCreateInfo enabled
# lists when forwarding to a desktop host Vulkan loader.  The Android loader's
# internal extension name is not understood by ordinary ICDs.
STRIP_CREATE_EXTENSIONS = ["VK_ANDROID_native_buffer"]

# Non-standard Android entry points present in AOSP headers/loaders but not in
# the public vk.xml.  Signatures match alr/platform/bootstrap/vulkan_alr.c.
SUPPLEMENTAL_COMMANDS = [
    {
        "name": "vkGetSwapchainGrallocUsage3ANDROID",
        "return": "VkResult",
        "params": [
            {"type": "VkDevice", "name": "device", "pointer": False},
            {"type": "void", "name": "info", "pointer": True},
            {"type": "uint64_t", "name": "pUsage", "pointer": True},
        ],
        "extensions": ["VK_ANDROID_native_buffer"],
        "special_kind": "gralloc_usage34",
    },
    {
        "name": "vkGetSwapchainGrallocUsage4ANDROID",
        "return": "VkResult",
        "params": [
            {"type": "VkDevice", "name": "device", "pointer": False},
            {"type": "void", "name": "info", "pointer": True},
            {"type": "uint64_t", "name": "pUsage", "pointer": True},
        ],
        "extensions": ["VK_ANDROID_native_buffer"],
        "special_kind": "gralloc_usage34",
    },
]

# Commands with special thunk bodies / optional hooks.
SPECIAL_COMMANDS = {
    "vkGetInstanceProcAddr": "gipa",
    "vkGetDeviceProcAddr": "gdpa",
    "vkEnumerateInstanceExtensionProperties": "enum_instance_ext",
    "vkEnumerateDeviceExtensionProperties": "enum_device_ext",
    "vkCreateInstance": "create_instance",
    "vkCreateDevice": "create_device",
    "vkGetSwapchainGrallocUsageANDROID": "gralloc_usage1",
    "vkGetSwapchainGrallocUsage2ANDROID": "gralloc_usage2",
    "vkGetSwapchainGrallocUsage3ANDROID": "gralloc_usage34",
    "vkGetSwapchainGrallocUsage4ANDROID": "gralloc_usage34",
    "vkAcquireImageANDROID": "acquire_image_android",
    "vkQueueSignalReleaseImageANDROID": "signal_release_android",
    "vkGetAndroidHardwareBufferPropertiesANDROID": "ahb_props",
    "vkGetMemoryAndroidHardwareBufferANDROID": "ahb_memory",
    # Optional hooks for the existing frame-export / presentation path.
    "vkQueuePresentKHR": "generic",
    "vkQueueSubmit": "generic",
    "vkQueueSubmit2": "generic",
    "vkWaitForFences": "generic",
    # vulkan_alr.c's shim wraps these to intercept VkNativeBufferANDROID and
    # back swapchain images with ordinary device memory.
    "vkCreateImage": "generic",
    "vkDestroyImage": "generic",
    "vkBindImageMemory2": "generic",
}

# Extensions whose commands are all special-cased (hooks / Android WSI).
SPECIAL_EXTENSIONS = {
    "VK_KHR_surface",
    "VK_KHR_swapchain",
    "VK_KHR_android_surface",
    "VK_KHR_shared_presentable_image",
    "VK_KHR_get_surface_capabilities2",
    "VK_KHR_surface_maintenance1",
    "VK_KHR_surface_protected_capabilities",
    "VK_EXT_surface_maintenance1",
    "VK_EXT_swapchain_maintenance1",
    "VK_ANDROID_native_buffer",
    "VK_ANDROID_external_memory_android_hardware_buffer",
}
SURFACE_HANDLE_TYPES = {"VkSurfaceKHR", "VkSwapchainKHR"}

# Producer usage matching alr/platform/bootstrap/vulkan_alr.c's shim.
SWAPCHAIN_PRODUCER_USAGE = 0x333  # GPU_FB(1<<9)|GPU_SAMPLED(1<<8)|CPU_READ(3)|CPU_WRITE(3<<4)

PATCH_MAX = 32
MAX_CREATE_EXT_NAMES = 128
MAX_EXT_PROPS_STACK = 0  # enumeration uses Vec only on cold path

# ---------------------------------------------------------------------------
# XML helpers

def supports_vulkan(el: ET.Element) -> bool:
    api = el.get("api", "vulkan")
    return "vulkan" in api.split(",")


def decl_applies(el: ET.Element) -> bool:
    api = el.get("api")
    return api is None or "vulkan" in api.split(",")


def type_name(t: ET.Element) -> Optional[str]:
    n = t.get("name")
    if n:
        return n
    pn = t.findtext("proto/name")
    if pn:
        return pn
    return t.findtext("name")


def join_text(el: ET.Element) -> str:
    return "".join(_iter_text_no_comment(el))


def _iter_text_no_comment(el: ET.Element):
    if el.tag == "comment":
        return
    if el.text:
        yield el.text
    for ch in el:
        if ch.tag == "comment":
            if ch.tail:
                yield ch.tail
            continue
        yield from _iter_text_no_comment(ch)
        if ch.tail:
            yield ch.tail


def strip_comments(el: ET.Element) -> str:
    s = ET.tostring(el, encoding="unicode")
    s = re.sub(r"<comment>.*?</comment>", "", s, flags=re.S)
    return s


@dataclass
class Extension:
    name: str
    number: int
    platform: str
    supported: str
    types: List[str] = field(default_factory=list)
    commands: List[str] = field(default_factory=list)


@dataclass
class Param:
    name: str
    xml_type: str
    resolved_type: str
    is_pointer: bool
    abi_rust: str          # 'ptr' or Rust scalar type
    xml_len: str = ""
    slot: int = 0


@dataclass
class FilterSpec:
    param_idx: int
    kind: str              # 'single', 'array_val', 'array_ptr'
    count_idx: Optional[int]
    count_rust: str        # scalar rust type of count (for array_ptr deref / array_val)
    stride: int


@dataclass
class Command:
    name: str
    params: List[Param]
    ret_type: str
    ret_kind: str          # 'void', 'i32', 'u32', 'u64', 'ptr'
    ret_rust: str
    alias_of: Optional[str] = None
    scope: int = SCOPE_GLOBAL
    cls: int = CLASS_PASSTHROUGH
    special_kind: str = ""
    filter_params: List[FilterSpec] = field(default_factory=list)
    allowed: bool = True
    stack_words: int = 0
    max_slot: int = 0
    source: str = "vk.xml"


# ---------------------------------------------------------------------------
# Generator

class Generator:
    def __init__(self, xml_path: str):
        self.xml_path = xml_path
        with open(xml_path, "rb") as fh:
            self.xml_bytes = fh.read()
        self.root = ET.fromstring(self.xml_bytes)
        self.parent: Dict[ET.Element, ET.Element] = {}
        for p in self.root.iter():
            for c in p:
                self.parent[c] = p
        self.types: Dict[str, ET.Element] = {}
        for t in self.root.findall("types/type"):
            n = type_name(t)
            if n:
                self.types[n] = t
        self.consts: Dict[str, int] = {}
        self.enum_alias: Dict[str, str] = {}
        self._parse_consts()
        self.layout = Layout(self)
        self._parse_features_and_extensions()
        self._build_extension_policy()
        self._build_commands()
        self._validate()

    # -- constants / enum values ------------------------------------------
    def _parse_consts(self):
        # #define constants
        for t in self.root.findall("types/type"):
            if t.get("category") == "define":
                txt = join_text(t)
                m = re.search(r"#define\s+(\w+)\s+([^\s/]+)", txt)
                if m:
                    try:
                        self.consts[m.group(1)] = int(m.group(2).strip(), 0)
                    except ValueError:
                        pass
        # every <enum> anywhere
        for e in self.root.iter("enum"):
            n = e.get("name")
            if not n:
                continue
            v = e.get("value")
            if v is not None:
                try:
                    self.consts[n] = int(v.strip(), 0)
                except ValueError:
                    pass
            a = e.get("alias")
            if a:
                self.enum_alias[n] = a
            off = e.get("offset")
            if off is not None:
                extnum = e.get("extnumber")
                if extnum is None:
                    p = self.parent.get(e)
                    while p is not None and p.tag != "extension":
                        p = self.parent.get(p)
                    if p is not None:
                        extnum = p.get("number")
                if extnum is not None:
                    try:
                        val = 1000000000 + (int(extnum) - 1) * 1000 + int(off)
                        if e.get("dir") == "-":
                            val = -val
                        self.consts[n] = val
                    except ValueError:
                        pass

    def enum_value(self, name: str) -> Optional[int]:
        seen = 0
        cur = name
        while cur is not None and seen < 16:
            if cur in self.consts:
                return self.consts[cur]
            if cur in self.enum_alias:
                cur = self.enum_alias[cur]
                seen += 1
                continue
            return None
        return None

    # -- features / extensions --------------------------------------------
    def _parse_features_and_extensions(self):
        self.core_commands: Set[str] = set()
        self.core_types: Set[str] = set()
        for feat in self.root.findall("feature"):
            if not supports_vulkan(feat):
                continue
            for req in feat.findall("require"):
                for c in req.findall("command"):
                    if not decl_applies(c):
                        continue
                    n = c.get("name")
                    if n:
                        self.core_commands.add(n)
                for t in req.findall("type"):
                    if not decl_applies(t):
                        continue
                    n = t.get("name")
                    if n:
                        self.core_types.add(n)

        self.extensions: List[Extension] = []
        self.ext_by_name: Dict[str, Extension] = {}
        for ext in self.root.findall("extensions/extension"):
            name = ext.get("name")
            if not name:
                continue
            try:
                num = int(ext.get("number", "0"))
            except ValueError:
                num = 0
            e = Extension(name, num, ext.get("platform", ""),
                          ext.get("supported", ""))
            for req in ext.findall("require"):
                for t in req.findall("type"):
                    if not decl_applies(t):
                        continue
                    n = t.get("name")
                    if n:
                        e.types.append(n)
                for c in req.findall("command"):
                    if not decl_applies(c):
                        continue
                    n = c.get("name")
                    if n:
                        e.commands.append(n)
            self.extensions.append(e)
            self.ext_by_name[name] = e

        # canonical command elements and their extension memberships
        self.command_elems: Dict[str, ET.Element] = {}
        self.command_exts: Dict[str, Set[str]] = {}
        for c in self.root.findall("commands/command"):
            if not supports_vulkan(c):
                continue
            n = c.get("name") or c.findtext("proto/name")
            if not n:
                continue
            self.command_elems[n] = c
            self.command_exts.setdefault(n, set())
        for e in self.extensions:
            for cname in e.commands:
                self.command_exts.setdefault(cname, set()).add(e.name)

        self.supported_vulkan_exts = {
            e.name for e in self.extensions
            if "vulkan" in e.supported.split(",")
        } | set(MANUAL_ALLOW_EXTENSIONS)

    def _build_extension_policy(self):
        deny: Set[str] = set()
        for e in self.extensions:
            is_avail = "vulkan" in e.supported.split(",") or e.name in MANUAL_ALLOW_EXTENSIONS
            if not is_avail:
                continue
            if e.platform in DENY_PLATFORMS or e.name in EXPLICIT_DENY_EXTENSIONS:
                deny.add(e.name)
        self.deny_extensions = sorted(deny)
        self.allow_extensions = sorted(self.supported_vulkan_exts - deny)

        # types/commands belonging to each allowed extension
        allowed_ext_types: Set[str] = set()
        allowed_ext_cmds: Set[str] = set()
        denied_ext_types: Set[str] = set()
        for e in self.extensions:
            if e.name in self.allow_extensions:
                allowed_ext_types.update(e.types)
                allowed_ext_cmds.update(e.commands)
            elif e.name in deny:
                denied_ext_types.update(e.types)
        for spec in SUPPLEMENTAL_COMMANDS:
            allowed_ext_cmds.add(spec["name"])

        self.allowed_commands = set(self.core_commands) | allowed_ext_cmds
        self.allowed_types = set(self.core_types) | allowed_ext_types

        # denied sType values: structs required only by denied extensions
        denied_stypes: Set[int] = set()
        for tn in denied_ext_types:
            r = self.resolve_type(tn)
            if r in self.allowed_types:
                continue
            t = self.types.get(r)
            if t is None or t.get("category") != "struct":
                continue
            vn = self.struct_stype_enum(r)
            if not vn:
                continue
            val = self.enum_value(vn)
            if val is not None:
                denied_stypes.add(val)
        self.denied_stypes = sorted(denied_stypes)

    # -- type helpers ------------------------------------------------------
    def resolve_type(self, name: str) -> str:
        seen = 0
        cur = name
        while cur in self.types and self.types[cur].get("alias") and seen < 16:
            cur = self.types[cur].get("alias")
            seen += 1
        return cur

    def is_struct(self, name: str) -> bool:
        r = self.resolve_type(name)
        t = self.types.get(r)
        return t is not None and t.get("category") == "struct"

    def struct_members(self, name: str) -> List[ET.Element]:
        r = self.resolve_type(name)
        t = self.types.get(r)
        if t is None:
            return []
        return [m for m in t.findall("member") if decl_applies(m)]

    def has_pnext(self, name: str) -> bool:
        if not self.is_struct(name):
            return False
        return any((m.findtext("name") == "pNext") for m in self.struct_members(name))

    def struct_stype_enum(self, name: str) -> Optional[str]:
        for m in self.struct_members(name):
            if m.findtext("name") == "sType":
                return m.get("values")
        return None

    # -- commands ----------------------------------------------------------
    def _parse_param(self, p: ET.Element) -> Param:
        raw = join_text(p)
        # Comments are excluded by default in ET parsing, but strip anyway.
        raw_nc = re.sub(r"//.*", "", raw)
        is_ptr = ("*" in raw_nc) or ("[" in raw_nc)
        xml_type = p.findtext("type") or "void"
        resolved = self.resolve_type(xml_type)
        if is_ptr:
            abi = "ptr"
        else:
            abi = self.rust_scalar_type(resolved)
        return Param(
            name=p.findtext("name") or "",
            xml_type=xml_type,
            resolved_type=resolved,
            is_pointer=is_ptr,
            abi_rust=abi,
            xml_len=p.get("len", ""),
        )

    def rust_scalar_type(self, name: str) -> str:
        r = self.resolve_type(name)
        base = {
            "uint32_t": "u32", "int32_t": "i32",
            "uint64_t": "u64", "int64_t": "i64",
            "uint16_t": "u16", "int16_t": "i16",
            "uint8_t": "u8", "int8_t": "i8",
            "int": "i32", "float": "f32", "double": "f64",
            "size_t": "usize", "char": "u8",
            "VkFlags": "u32", "VkFlags64": "u64",
            "VkBool32": "u32", "VkSampleMask": "u32",
            "VkDeviceSize": "u64", "VkDeviceAddress": "u64",
        }
        if r in base:
            return base[r]
        opaque = {
            "VisualID": "u64", "RROutput": "u64",
            "xcb_visualid_t": "u32", "xcb_window_t": "u32",
            "zx_handle_t": "u32",
            "HANDLE": "u64", "HINSTANCE": "u64", "HMONITOR": "u64",
            "HWND": "u64", "LPCWSTR": "u64", "Window": "u64",
            "DWORD": "u32",
            "GgpFrameToken": "u32", "GgpStreamDescriptor": "u32",
            "NvSciBufObj": "u64", "NvSciBufAttrList": "u64",
            "NvSciSyncAttrList": "u64", "NvSciSyncObj": "u64",
        }
        if r in opaque:
            return opaque[r]
        if r.startswith("StdVideo"):
            return "u32"
        t = self.types.get(r)
        if t is None:
            if r.startswith("PFN_"):
                return "u64"
            return "u64"
        cat = t.get("category")
        if cat == "enum":
            return "u32"
        if cat == "handle":
            return "u64"
        if cat == "funcpointer":
            return "u64"
        if cat in ("basetype", "bitmask"):
            txt = join_text(t)
            m = re.search(r"typedef\s+([A-Za-z_]\w*)\s+", txt)
            if m and m.group(1) != r:
                return self.rust_scalar_type(m.group(1))
            if "*" in txt:
                return "u64"
            return "u32" if cat == "bitmask" else "u64"
        if cat in ("struct", "union"):
            # never expected by value in a command parameter
            return "u64"
        return "u64"

    def map_return(self, ret: str) -> Tuple[str, str]:
        """Return (kind, rust_type) for a command return type."""
        if ret == "void":
            return "void", "()"
        r = self.resolve_type(ret)
        if r == "VkResult":
            return "i32", "i32"
        if r == "PFN_vkVoidFunction":
            return "ptr", "*mut c_void"
        rr = self.rust_scalar_type(r)
        if rr == "u32":
            return "u32", "u32"
        if rr == "i32":
            return "i32", "i32"
        if rr == "u64" or rr == "usize":
            return "u64", rr
        if rr == "i64":
            return "u64", "i64"
        return "u32", rr

    def _command_scope(self, params: List[Param]) -> int:
        if not params:
            return SCOPE_GLOBAL
        if params[0].is_pointer:
            return SCOPE_GLOBAL
        t = params[0].resolved_type
        if t == "VkInstance":
            return SCOPE_INSTANCE_ARG0
        if t == "VkPhysicalDevice":
            return SCOPE_INSTANCE_STORED
        if t == "VkDevice":
            return SCOPE_DEVICE_ARG0
        if t in ("VkQueue", "VkCommandBuffer", "VkExternalComputeQueueNV"):
            return SCOPE_DEVICE_STORED
        return SCOPE_GLOBAL

    def _assign_slots(self, params: List[Param]):
        gp = 0
        fp = 0
        stack = 16
        for p in params:
            if p.abi_rust in ("f32", "f64"):
                if fp < 8:
                    p.slot = 8 + fp
                    fp += 1
                else:
                    p.slot = stack
                    stack += 1
            else:
                if gp < 8:
                    p.slot = gp
                    gp += 1
                else:
                    p.slot = stack
                    stack += 1

    def _special_kind(self, name: str, params: List[Param],
                      extensions: Set[str]) -> str:
        if name in SPECIAL_COMMANDS:
            return SPECIAL_COMMANDS[name]
        if any(p.resolved_type in SURFACE_HANDLE_TYPES for p in params):
            return "generic"
        if extensions & SPECIAL_EXTENSIONS:
            return "generic"
        return ""

    def _compute_filter_specs(self, cmd: Command) -> List[FilterSpec]:
        specs: List[FilterSpec] = []
        param_by_name = {p.name: i for i, p in enumerate(cmd.params)}
        for i, p in enumerate(cmd.params):
            if not p.is_pointer:
                continue
            r = p.resolved_type
            if not self.has_pnext(r):
                continue
            stride = self.layout.size_align(r)[0]
            ln = p.xml_len or ""
            if ln in ("", "1", "null-terminated"):
                specs.append(FilterSpec(i, "single", None, "", stride))
                continue
            count_name = ln.split(",")[0].strip()
            ci = param_by_name.get(count_name)
            if ci is None:
                specs.append(FilterSpec(i, "single", None, "", stride))
                continue
            cp = cmd.params[ci]
            count_rust = self.rust_scalar_type(cp.resolved_type)
            if cp.is_pointer:
                specs.append(FilterSpec(i, "array_ptr", ci, count_rust, stride))
            else:
                specs.append(FilterSpec(i, "array_val", ci, count_rust, stride))
        return specs

    def _build_commands(self):
        # parse canonical commands from vk.xml
        specs: Dict[str, Command] = {}
        for name, el in self.command_elems.items():
            if el.get("alias"):
                continue
            params = [self._parse_param(p) for p in el.findall("param") if decl_applies(p)]
            ret = el.findtext("proto/type") or "void"
            rkind, rrust = self.map_return(ret)
            self._assign_slots(params)
            cmd = Command(
                name=name,
                params=params,
                ret_type=ret,
                ret_kind=rkind,
                ret_rust=rrust,
                allowed=name in self.allowed_commands,
                scope=self._command_scope(params),
                source="vk.xml",
            )
            specs[name] = cmd

        # supplemental commands (Android loader private entry points)
        for sp in SUPPLEMENTAL_COMMANDS:
            params = []
            for p in sp["params"]:
                rt = self.resolve_type(p["type"])
                is_ptr = bool(p.get("pointer"))
                abi = "ptr" if is_ptr else self.rust_scalar_type(rt)
                params.append(Param(p["name"], p["type"], rt, is_ptr, abi))
            self._assign_slots(params)
            rkind, rrust = self.map_return(sp["return"])
            name = sp["name"]
            specs[name] = Command(
                name=name, params=params, ret_type=sp["return"],
                ret_kind=rkind, ret_rust=rrust,
                allowed=name in self.allowed_commands,
                scope=self._command_scope(params),
                special_kind=sp.get("special_kind", ""),
                source="supplemental",
            )

        # classify canonical commands
        for cmd in specs.values():
            exts = self.command_exts.get(cmd.name, set())
            sk = self._special_kind(cmd.name, cmd.params, exts)
            if not sk and cmd.special_kind:
                sk = cmd.special_kind
            cmd.special_kind = sk
            cmd.filter_params = self._compute_filter_specs(cmd)
            if sk:
                cmd.cls = CLASS_SPECIAL
            elif cmd.filter_params:
                cmd.cls = CLASS_PNEXT_FILTER
            else:
                cmd.cls = CLASS_PASSTHROUGH

        # aliases: inherit from resolved target, keep their own name
        aliases: List[Command] = []
        for name, el in self.command_elems.items():
            a = el.get("alias")
            if not a:
                continue
            # resolve alias chain
            target_name = a
            seen = 0
            while target_name not in specs and target_name in self.command_elems:
                ne = self.command_elems[target_name]
                na = ne.get("alias")
                if not na or seen > 16:
                    break
                target_name = na
                seen += 1
            basespec = specs.get(target_name)
            if basespec is None:
                # alias to a command filtered out (vulkansc only): skip
                continue
            params = [Param(p.name, p.xml_type, p.resolved_type,
                            p.is_pointer, p.abi_rust, p.xml_len, p.slot)
                      for p in basespec.params]
            alias_cmd = Command(
                name=name,
                params=params,
                ret_type=basespec.ret_type,
                ret_kind=basespec.ret_kind,
                ret_rust=basespec.ret_rust,
                alias_of=target_name,
                scope=basespec.scope,
                cls=basespec.cls,
                special_kind=basespec.special_kind,
                filter_params=basespec.filter_params,
                allowed=(name in self.allowed_commands) or basespec.allowed,
                stack_words=basespec.stack_words,
                max_slot=basespec.max_slot,
                source="vk.xml-alias",
            )
            aliases.append(alias_cmd)

        allcmds = list(specs.values()) + aliases
        # compute stack/slot metadata
        for cmd in allcmds:
            max_slot = 0
            stack_words = 0
            for p in cmd.params:
                max_slot = max(max_slot, p.slot + 1)
                if p.slot >= 16:
                    stack_words = max(stack_words, p.slot - 15)
            cmd.max_slot = max_slot
            cmd.stack_words = stack_words
        allcmds.sort(key=lambda c: c.name)
        self.commands = allcmds
        self.command_by_name = {c.name: c for c in allcmds}

    def _validate(self):
        # all pNext-bearing structs must have pNext at offset 8
        for n, t in self.types.items():
            if t.get("category") == "struct":
                members = [m for m in t.findall("member") if decl_applies(m)]
                if any(m.findtext("name") == "pNext" for m in members):
                    offs = self.layout.field_offsets(n)
                    if "pNext" not in offs or offs["pNext"][0] != 8:
                        raise ValueError(
                            "pNext offset assumption failed for %s: %r" %
                            (n, offs.get("pNext")))
        # all needed array lengths resolved by Layout already.
        if not self.denied_stypes:
            raise ValueError("deny list produced no denied sTypes")
        # sanity: special commands exist
        for name in SPECIAL_COMMANDS:
            if name not in self.command_by_name:
                raise ValueError("special command missing from vk.xml: " + name)

    # -- coverage ----------------------------------------------------------
    def coverage(self) -> dict:
        classes = {CLASS_LABELS[k]: 0 for k in CLASS_LABELS}
        scopes = {SCOPE_LABELS[k]: 0 for k in SCOPE_LABELS}
        special_kinds: Dict[str, List[str]] = {}
        aliases = 0
        denied_cmds: List[str] = []
        for c in self.commands:
            classes[CLASS_LABELS[c.cls]] += 1
            scopes[SCOPE_LABELS[c.scope]] += 1
            if c.alias_of:
                aliases += 1
            if not c.allowed:
                denied_cmds.append(c.name)
            if c.cls == CLASS_SPECIAL:
                special_kinds.setdefault(c.special_kind or "generic", []).append(c.name)
        return {
            "xml": self.xml_path,
            "xml_sha256": hashlib.sha256(self.xml_bytes).hexdigest(),
            "total_commands": len(self.commands),
            "aliases": aliases,
            "supplemental_commands": [s["name"] for s in SUPPLEMENTAL_COMMANDS],
            "classes": classes,
            "scopes": scopes,
            "special_commands": {k: sorted(v) for k, v in sorted(special_kinds.items())},
            "allowed_commands": sum(1 for c in self.commands if c.allowed),
            "denied_commands": sorted(denied_cmds),
            "allowed_extensions_count": len(self.allow_extensions),
            "denied_extensions": self.deny_extensions,
            "denied_stypes_count": len(self.denied_stypes),
            "pnext_filter_commands": sum(
                1 for c in self.commands
                if c.cls == CLASS_PNEXT_FILTER or
                (c.cls == CLASS_SPECIAL and c.filter_params)),
            "max_args_slots": max((c.max_slot for c in self.commands), default=0),
            "max_stack_words": max((c.stack_words for c in self.commands), default=0),
        }

    # -- Rust emission -----------------------------------------------------
    def generate_rust(self) -> str:
        out: List[str] = []
        w = out.append

        w("// @generated by vkthunk/gen_thunks.py -- do not edit by hand.")
        w("// vk.xml source: %s" % os.path.abspath(self.xml_path))
        w("// vk.xml sha256: %s" % hashlib.sha256(self.xml_bytes).hexdigest())
        w("//")
        w("// AAPCS64 register+stack image passed to every thunk in `args`:")
        w("//   args[0..8]   x0..x7 (integer/pointer argument registers)")
        w("//   args[8..16]  v0..v7 raw 64-bit FP/SIMD register images")
        w("//                (float arguments live in the low 32 bits)")
        w("//   args[16..]   stack argument words at guest SP + 8*i, one u64 each")
        w("// `ret` receives the integer/pointer return value (low 32 bits are")
        w("// authoritative for 32-bit returns; the upper bits are zero-extended).")
        w("#![allow(non_snake_case, non_camel_case_types, unused_variables)]")
        w("#![allow(dead_code, unused_unsafe, improper_ctypes, unused_parens)]")
        w("")
        w("use core::ffi::c_void;")
        w("use core::mem::{transmute, MaybeUninit};")
        w("use core::ptr::{null, null_mut};")
        w("use std::os::raw::{c_char, c_int};")
        w("use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering};")
        w("use std::sync::Once;")
        w("")
        w("pub type ThunkFn = unsafe extern \"C\" fn(args: *const u64, ret: *mut u64);")
        w("pub type PFN_vkVoidFunction = *mut c_void;")
        w("")
        w("pub const CLASS_PASSTHROUGH: u8 = %d;" % CLASS_PASSTHROUGH)
        w("pub const CLASS_PNEXT_FILTER: u8 = %d;" % CLASS_PNEXT_FILTER)
        w("pub const CLASS_HANDLE_REMAP: u8 = %d;" % CLASS_HANDLE_REMAP)
        w("pub const CLASS_SPECIAL: u8 = %d;" % CLASS_SPECIAL)
        w("")
        w("pub const SCOPE_GLOBAL: u8 = %d;" % SCOPE_GLOBAL)
        w("pub const SCOPE_INSTANCE_ARG0: u8 = %d;" % SCOPE_INSTANCE_ARG0)
        w("pub const SCOPE_INSTANCE_STORED: u8 = %d;" % SCOPE_INSTANCE_STORED)
        w("pub const SCOPE_DEVICE_ARG0: u8 = %d;" % SCOPE_DEVICE_ARG0)
        w("pub const SCOPE_DEVICE_STORED: u8 = %d;" % SCOPE_DEVICE_STORED)
        w("")
        w("pub const SWAPCHAIN_PRODUCER_USAGE: u64 = 0x%x;" % SWAPCHAIN_PRODUCER_USAGE)
        w("pub const PATCH_MAX: usize = %d;" % PATCH_MAX)
        w("pub const MAX_CREATE_EXT_NAMES: usize = %d;" % MAX_CREATE_EXT_NAMES)
        w("pub const MAX_ARGS_SLOTS: usize = 16 + %d;" %
          max((c.stack_words for c in self.commands), default=0))
        w("")

        # extension tables (sorted for binary search)
        w("// Extension policy used by vkEnumerate*ExtensionProperties and")
        w("// pNext/feature-struct filtering.  Names are NUL-terminated bytes.")
        w("pub static EXTENSION_ALLOW: &[&[u8]] = &[")
        for e in self.allow_extensions:
            w("    b\"%s\\0\"," % e)
        w("];")
        w("pub static EXTENSION_DENY: &[&[u8]] = &[")
        for e in self.deny_extensions:
            w("    b\"%s\\0\"," % e)
        w("];")
        w("pub static STRIP_CREATE_EXTENSIONS: &[&[u8]] = &[")
        for e in STRIP_CREATE_EXTENSIONS:
            w("    b\"%s\\0\"," % e)
        w("];")
        w("")
        w("// VkStructureType values belonging only to denied extensions.")
        w("pub static DENIED_STYPES: &[u32] = &[")
        for i in range(0, len(self.denied_stypes), 8):
            chunk = ", ".join("%d" % v for v in self.denied_stypes[i:i+8])
            w("    " + chunk + ",")
        w("];")
        w("")

        # create-info offsets
        inst_offs = self.layout.field_offsets("VkInstanceCreateInfo")
        dev_offs = self.layout.field_offsets("VkDeviceCreateInfo")
        inst_count = inst_offs["enabledExtensionCount"][0]
        inst_names = inst_offs["ppEnabledExtensionNames"][0]
        dev_count = dev_offs["enabledExtensionCount"][0]
        dev_names = dev_offs["ppEnabledExtensionNames"][0]
        w("pub const VK_INSTANCE_CREATE_INFO_EXT_COUNT_OFF: usize = %d;" % inst_count)
        w("pub const VK_INSTANCE_CREATE_INFO_EXT_NAMES_OFF: usize = %d;" % inst_names)
        w("pub const VK_DEVICE_CREATE_INFO_EXT_COUNT_OFF: usize = %d;" % dev_count)
        w("pub const VK_DEVICE_CREATE_INFO_EXT_NAMES_OFF: usize = %d;" % dev_names)
        w("")

        # runtime support code
        self._emit_runtime(w)

        # thunks
        w("// ---------------------------------------------------------------------------")
        w("// Generated entry-point thunks")
        w("// ---------------------------------------------------------------------------")
        for idx, cmd in enumerate(self.commands):
            self._emit_thunk(w, idx, cmd)

        # command table
        w("")
        w("pub struct CommandInfo {")
        w("    pub name: &'static [u8],")
        w("    pub class: u8,")
        w("    pub scope: u8,")
        w("    pub allowed: bool,")
        w("    pub thunk: ThunkFn,")
        w("    pub stack_words: u8,")
        w("    pub max_slot: u8,")
        w("    pub alias_of: &'static [u8],")
        w("}")
        w("")
        w("pub static COMMANDS: &[CommandInfo] = &[")
        for idx, cmd in enumerate(self.commands):
            alias_bytes = ""
            if cmd.alias_of:
                alias_bytes = "b\"%s\\0\"" % cmd.alias_of
            else:
                alias_bytes = "b\"\\0\""
            w("    CommandInfo { name: b\"%s\\0\", class: %d, scope: %d, allowed: %s, thunk: %s_thunk, stack_words: %d, max_slot: %d, alias_of: %s },"
              % (cmd.name, cmd.cls, cmd.scope, "true" if cmd.allowed else "false",
                 cmd.name, cmd.stack_words, cmd.max_slot, alias_bytes))
        w("];")
        w("")
        w("pub const COMMAND_COUNT: usize = %d;" % len(self.commands))
        w("")
        w("static HOST_FNS: [AtomicPtr<c_void>; COMMAND_COUNT] = [const { AtomicPtr::new(core::ptr::null_mut()) }; COMMAND_COUNT];")
        w("static HOOKS: [AtomicPtr<c_void>; COMMAND_COUNT] = [const { AtomicPtr::new(core::ptr::null_mut()) }; COMMAND_COUNT];")
        w("")
        w("/// Resolve a host function pointer by Vulkan entry point name.")
        w("pub unsafe fn host_fn_by_name(name: *const c_char) -> Option<*mut c_void> {")
        w("    let idx = find_command(name)?;")
        w("    let p = HOST_FNS[idx].load(Ordering::Relaxed);")
        w("    if p.is_null() {")
        w("        Some(resolve_host(idx, core::ptr::null()))")
        w("    } else { Some(p) }")
        w("}")
        w("")
        w(self._emit_api_tail())
        return "\n".join(out) + "\n"

    def _emit_runtime(self, w):
        w("// ---------------------------------------------------------------------------")
        w("// Runtime: host resolution, hooks, pNext and extension filtering")
        w("// ---------------------------------------------------------------------------")
        w("")
        w("static HOST_INIT: Once = Once::new();")
        w("static HOST_GIPA: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());")
        w("static HOST_GDPA: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());")
        w("static VULKAN_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());")
        w("static STORED_INSTANCE: AtomicU64 = AtomicU64::new(0);")
        w("static STORED_DEVICE: AtomicU64 = AtomicU64::new(0);")
        w("static MISSING_CALLS: AtomicU32 = AtomicU32::new(0);")
        w("")
        w("extern \"C\" {")
        w("    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;")
        w("    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;")
        w("    fn close(fd: c_int) -> c_int;")
        w("}")
        w("")
        w("type PFN_vkGetInstanceProcAddr = unsafe extern \"C\" fn(*mut c_void, *const c_char) -> *mut c_void;")
        w("type PFN_vkGetDeviceProcAddr = unsafe extern \"C\" fn(*mut c_void, *const c_char) -> *mut c_void;")
        w("")
        w("#[repr(C)]")
        w("#[derive(Clone, Copy)]")
        w("pub struct VkExtensionProperties {")
        w("    pub extension_name: [u8; 256],")
        w("    pub spec_version: u32,")
        w("}")
        w("impl VkExtensionProperties {")
        w("    pub const ZERO: Self = Self { extension_name: [0u8; 256], spec_version: 0 };")
        w("}")
        w("")
        w("/// Read a NUL-terminated guest string bounded by a static NUL-terminated slice.")
        w("#[inline]")
        w("unsafe fn cstr_cmp_bytes(a: *const c_char, b: &[u8]) -> i32 {")
        w("    if a.is_null() { return -1; }")
        w("    let p = a as *const u8;")
        w("    let mut i = 0usize;")
        w("    loop {")
        w("        let ca = *p.add(i);")
        w("        let cb = if i < b.len() { *b.get_unchecked(i) } else { 0 };")
        w("        if ca != cb { return if ca < cb { -1 } else { 1 }; }")
        w("        if ca == 0 { return 0; }")
        w("        i += 1;")
        w("    }")
        w("}")
        w("")
        w("#[inline]")
        w("unsafe fn cstr_eq_bytes(a: *const c_char, b: &[u8]) -> bool {")
        w("    cstr_cmp_bytes(a, b) == 0")
        w("}")
        w("")
        w("#[inline]")
        w("unsafe fn cstr_in_sorted(table: &[&[u8]], name: *const c_char) -> bool {")
        w("    if name.is_null() { return false; }")
        w("    let mut lo = 0usize;")
        w("    let mut hi = table.len();")
        w("    while lo < hi {")
        w("        let mid = (lo + hi) / 2;")
        w("        let c = cstr_cmp_bytes(name, *table.get_unchecked(mid));")
        w("        if c == 0 { return true; }")
        w("        if c < 0 { hi = mid; } else { lo = mid + 1; }")
        w("    }")
        w("    false")
        w("}")
        w("")
        w("#[inline]")
        w("unsafe fn extension_allowed(name: *const c_char) -> bool {")
        w("    if name.is_null() { return false; }")
        w("    if cstr_in_sorted(EXTENSION_DENY, name) { return false; }")
        w("    cstr_in_sorted(EXTENSION_ALLOW, name)")
        w("}")
        w("")
        w("#[inline]")
        w("unsafe fn extension_name_field_allowed(field: &[u8; 256]) -> bool {")
        w("    extension_allowed(field.as_ptr() as *const c_char)")
        w("}")
        w("")
        w("#[inline]")
        w("unsafe fn stype_denied(st: u32) -> bool {")
        w("    let mut lo = 0usize;")
        w("    let mut hi = DENIED_STYPES.len();")
        w("    while lo < hi {")
        w("        let mid = (lo + hi) / 2;")
        w("        let v = *DENIED_STYPES.get_unchecked(mid);")
        w("        if v == st { return true; }")
        w("        if st < v { hi = mid; } else { lo = mid + 1; }")
        w("    }")
        w("    false")
        w("}")
        w("")
        w("#[derive(Clone, Copy)]")
        w("struct Patch { link: *mut *const c_void, old: *const c_void }")
        w("pub struct PatchSet { n: usize, entries: [MaybeUninit<Patch>; PATCH_MAX] }")
        w("impl PatchSet {")
        w("    #[inline]")
        w("    pub fn new() -> Self { Self { n: 0, entries: [MaybeUninit::uninit(); PATCH_MAX] } }")
        w("    #[inline]")
        w("    pub unsafe fn restore(&self) {")
        w("        let mut i = self.n;")
        w("        while i > 0 {")
        w("            i -= 1;")
        w("            let p = self.entries[i].assume_init();")
        w("            *p.link = p.old;")
        w("        }")
        w("    }")
        w("}")
        w("")
        w("/// Unlink pNext nodes whose VkStructureType belongs to a denied extension.")
        w("#[inline]")
        w("pub unsafe fn filter_pnext_chain(head: *mut *const c_void, patches: &mut PatchSet) {")
        w("    let mut link = head;")
        w("    loop {")
        w("        let cur = *link;")
        w("        if cur.is_null() { break; }")
        w("        let st = *(cur as *const u32);")
        w("        let next = *((cur as *const u8).add(8) as *const *const c_void);")
        w("        if stype_denied(st) {")
        w("            if patches.n < PATCH_MAX {")
        w("                patches.entries[patches.n].write(Patch { link, old: cur });")
        w("                patches.n += 1;")
        w("                *link = next;")
        w("            } else { break; }")
        w("        } else {")
        w("            link = (cur as *mut u8).add(8) as *mut *const c_void;")
        w("        }")
        w("    }")
        w("}")
        w("")
        w("#[inline]")
        w("pub unsafe fn filter_struct(s: *mut c_void, patches: &mut PatchSet) {")
        w("    if !s.is_null() {")
        w("        filter_pnext_chain((s as *mut u8).add(8) as *mut *const c_void, patches);")
        w("    }")
        w("}")
        w("")
        w("#[inline]")
        w("pub unsafe fn filter_struct_array(s: *mut c_void, count: usize, stride: usize, patches: &mut PatchSet) {")
        w("    if s.is_null() || count == 0 { return; }")
        w("    let mut p = s as *mut u8;")
        w("    let mut i = 0usize;")
        w("    while i < count {")
        w("        filter_pnext_chain(p.add(8) as *mut *const c_void, patches);")
        w("        p = p.add(stride);")
        w("        i += 1;")
        w("    }")
        w("}")
        w("")
        w("#[cold]")
        w("#[inline(never)]")
        w("unsafe fn ensure_host() {")
        w("    HOST_INIT.call_once(|| {")
        w("        unsafe {")
        w("            if HOST_GIPA.load(Ordering::Relaxed).is_null() {")
        w("                let mut p = dlsym(null_mut(), b\"vkGetInstanceProcAddr\\0\".as_ptr() as *const c_char);")
        w("                if p.is_null() {")
        w("                    for lib in [b\"libvulkan.so.1\\0\".as_slice(), b\"libvulkan.so\\0\".as_slice()] {")
        w("                        let h = dlopen(lib.as_ptr() as *const c_char, 2 /* RTLD_NOW */);")
        w("                        if !h.is_null() {")
        w("                            let q = dlsym(h, b\"vkGetInstanceProcAddr\\0\".as_ptr() as *const c_char);")
        w("                            if !q.is_null() {")
        w("                                VULKAN_HANDLE.store(h, Ordering::Relaxed);")
        w("                                p = q;")
        w("                                break;")
        w("                            }")
        w("                        }")
        w("                    }")
        w("                }")
        w("                if !p.is_null() { HOST_GIPA.store(p, Ordering::Relaxed); }")
        w("            }")
        w("            if HOST_GDPA.load(Ordering::Relaxed).is_null() {")
        w("                let h = VULKAN_HANDLE.load(Ordering::Relaxed);")
        w("                let mut p = if !h.is_null() {")
        w("                    dlsym(h, b\"vkGetDeviceProcAddr\\0\".as_ptr() as *const c_char)")
        w("                } else { null_mut() };")
        w("                if p.is_null() {")
        w("                    p = dlsym(null_mut(), b\"vkGetDeviceProcAddr\\0\".as_ptr() as *const c_char);")
        w("                }")
        w("                if p.is_null() {")
        w("                    let g = HOST_GIPA.load(Ordering::Relaxed);")
        w("                    if !g.is_null() {")
        w("                        let f: PFN_vkGetInstanceProcAddr = transmute(g);")
        w("                        p = f(null_mut(), b\"vkGetDeviceProcAddr\\0\".as_ptr() as *const c_char);")
        w("                    }")
        w("                }")
        w("                if !p.is_null() { HOST_GDPA.store(p, Ordering::Relaxed); }")
        w("            }")
        w("        }")
        w("    });")
        w("}")
        w("")
        w("unsafe fn host_gipa(inst: u64, name: *const c_char) -> *mut c_void {")
        w("    let g = HOST_GIPA.load(Ordering::Relaxed);")
        w("    if g.is_null() { return null_mut(); }")
        w("    let f: PFN_vkGetInstanceProcAddr = transmute(g);")
        w("    f(inst as *mut c_void, name)")
        w("}")
        w("")
        w("unsafe fn host_gdpa(dev: u64, name: *const c_char) -> *mut c_void {")
        w("    let g = HOST_GDPA.load(Ordering::Relaxed);")
        w("    if g.is_null() {")
        w("        let gp = HOST_GIPA.load(Ordering::Relaxed);")
        w("        if gp.is_null() { return null_mut(); }")
        w("        let gf: PFN_vkGetInstanceProcAddr = transmute(gp);")
        w("        let got = gf(null_mut(), b\"vkGetDeviceProcAddr\\0\".as_ptr() as *const c_char);")
        w("        if got.is_null() { return null_mut(); }")
        w("        HOST_GDPA.store(got, Ordering::Relaxed);")
        w("        let f: PFN_vkGetDeviceProcAddr = transmute(got);")
        w("        return f(dev as *mut c_void, name);")
        w("    }")
        w("    let f: PFN_vkGetDeviceProcAddr = transmute(g);")
        w("    f(dev as *mut c_void, name)")
        w("}")
        vh = "VULKAN_HANDLE.load(Ordering::Relaxed)"
        w("#[cold]")
        w("#[inline(never)]")
        w("unsafe fn resolve_name_for_scope(scope: u8, args: *const u64, name: *const c_char) -> *mut c_void {")
        w("    match scope {")
        w("        x if x == SCOPE_GLOBAL => {")
        w("            let h = VULKAN_HANDLE.load(Ordering::Relaxed);")
        w("            let p = if !h.is_null() { dlsym(h, name) } else { dlsym(null_mut(), name) };")
        w("            if !p.is_null() { return p; }")
        w("            host_gipa(0, name)")
        w("        }")
        w("        x if x == SCOPE_INSTANCE_ARG0 => {")
        w("            let h = if !args.is_null() { *args } else { 0 };")
        w("            let p = host_gipa(h, name);")
        w("            if !p.is_null() { p } else { host_gipa(STORED_INSTANCE.load(Ordering::Relaxed), name) }")
        w("        }")
        w("        x if x == SCOPE_INSTANCE_STORED => {")
        w("            let p = host_gipa(STORED_INSTANCE.load(Ordering::Relaxed), name);")
        w("            if !p.is_null() { p } else {")
        w("                let h = VULKAN_HANDLE.load(Ordering::Relaxed);")
        w("                dlsym(if h.is_null() { null_mut() } else { h }, name)")
        w("            }")
        w("        }")
        w("        x if x == SCOPE_DEVICE_ARG0 => {")
        w("            let h = if !args.is_null() { *args } else { STORED_DEVICE.load(Ordering::Relaxed) };")
        w("            let p = host_gdpa(h, name);")
        w("            if !p.is_null() { p } else {")
        w("                let hh = VULKAN_HANDLE.load(Ordering::Relaxed);")
        w("                dlsym(if hh.is_null() { null_mut() } else { hh }, name)")
        w("            }")
        w("        }")
        w("        x if x == SCOPE_DEVICE_STORED => {")
        w("            let p = host_gdpa(STORED_DEVICE.load(Ordering::Relaxed), name);")
        w("            if !p.is_null() { p } else {")
        w("                let hh = VULKAN_HANDLE.load(Ordering::Relaxed);")
        w("                dlsym(if hh.is_null() { null_mut() } else { hh }, name)")
        w("            }")
        w("        }")
        w("        _ => dlsym(null_mut(), name),")
        w("    }")
        w("}")
        w("")
        w("#[cold]")
        w("#[inline(never)]")
        w("pub unsafe fn resolve_host(idx: usize, args: *const u64) -> *mut c_void {")
        w("    if idx >= COMMANDS.len() { return null_mut(); }")
        w("    ensure_host();")
        w("    let info = COMMANDS.get_unchecked(idx);")
        w("    if !args.is_null() {")
        w("        let a0 = *args;")
        w("        if a0 != 0 {")
        w("            if info.scope == SCOPE_INSTANCE_ARG0 { STORED_INSTANCE.store(a0, Ordering::Relaxed); }")
        w("            else if info.scope == SCOPE_DEVICE_ARG0 { STORED_DEVICE.store(a0, Ordering::Relaxed); }")
        w("        }")
        w("    }")
        w("    let name = info.name.as_ptr() as *const c_char;")
        w("    let mut p = resolve_name_for_scope(info.scope, args, name);")
        w("    if p.is_null() && info.alias_of.len() > 1 {")
        w("        p = resolve_name_for_scope(info.scope, args, info.alias_of.as_ptr() as *const c_char);")
        w("    }")
        w("    if p.is_null() {")
        w("        // Device/instance commands on a loader that only exports symbols globally.")
        w("        ensure_host();")
        w("        let h = VULKAN_HANDLE.load(Ordering::Relaxed);")
        w("        p = dlsym(if h.is_null() { null_mut() } else { h }, name);")
        w("    }")
        w("    if p.is_null() {")
        w("        MISSING_CALLS.fetch_add(1, Ordering::Relaxed);")
        w("    } else {")
        w("        HOST_FNS[idx].store(p, Ordering::Relaxed);")
        w("    }")
        w("    p")
        w("}")
        w("")
        w("unsafe fn find_command(name: *const c_char) -> Option<usize> {")
        w("    if name.is_null() { return None; }")
        w("    let mut lo = 0usize;")
        w("    let mut hi = COMMANDS.len();")
        w("    while lo < hi {")
        w("        let mid = (lo + hi) / 2;")
        w("        let c = cstr_cmp_bytes(name, COMMANDS[mid].name);")
        w("        if c == 0 { return Some(mid); }")
        w("        if c < 0 { hi = mid; } else { lo = mid + 1; }")
        w("    }")
        w("    None")
        w("}")
        w("")
        w("unsafe fn lookup_trampoline(name: *const c_char, device_only: bool) -> *mut c_void {")
        w("    let Some(i) = find_command(name) else { return null_mut(); };")
        w("    let info = COMMANDS.get_unchecked(i);")
        w("    if !info.allowed { return null_mut(); }")
        w("    if device_only {")
        w("        let gpa = cstr_eq_bytes(name, b\"vkGetInstanceProcAddr\\0\") || cstr_eq_bytes(name, b\"vkGetDeviceProcAddr\\0\");")
        w("        if !gpa && info.scope != SCOPE_DEVICE_ARG0 && info.scope != SCOPE_DEVICE_STORED {")
        w("            return null_mut();")
        w("        }")
        w("    }")
        w("    info.thunk as usize as *mut c_void")
        w("}")
        w("")
        w("unsafe fn keep_create_extension(name: *const c_char) -> bool {")
        w("    if !extension_allowed(name) { return false; }")
        w("    !cstr_in_sorted(STRIP_CREATE_EXTENSIONS, name)")
        w("}")
        w("")
        w("unsafe fn miss_ret(ret: *mut u64, kind: u8) {")
        w("    // kind: 0=void/zero, 1=VkResult (-7 = VK_ERROR_EXTENSION_NOT_PRESENT)")
        w("    if !ret.is_null() { *ret = if kind == 1 { 0xffff_fff9u64 } else { 0 }; }")
        w("}")
        w("")
        # helpers for filtering extension name arrays in create infos
        w("unsafe fn filter_create_ext_list(info: *mut u8, count_off: usize, names_off: usize,")
        w("                                  in_place: &mut FilteredNames) {")
        w("    if info.is_null() { return; }")
        w("    let count = *(info.add(count_off) as *const u32);")
        w("    let names_ptr = *(info.add(names_off) as *const *const *const c_char);")
        w("    in_place.orig_count = count;")
        w("    in_place.orig_names = names_ptr;")
        w("    in_place.info = info;")
        w("    in_place.count_off = count_off;")
        w("    in_place.names_off = names_off;")
        w("    in_place.active = true;")
        w("    if names_ptr.is_null() {")
        w("        *(info.add(count_off) as *mut u32) = 0;")
        w("        return;")
        w("    }")
        w("    let n = count as usize;")
        w("    let mut out = 0usize;")
        w("    if n > MAX_CREATE_EXT_NAMES {")
        w("        in_place.use_vec = true;")
        w("        in_place.vec.clear();")
        w("        in_place.vec.reserve(n);")
        w("        let mut i = 0usize;")
        w("        while i < n {")
        w("            let nm = *names_ptr.add(i);")
        w("            if keep_create_extension(nm) { in_place.vec.push(nm); out += 1; }")
        w("            i += 1;")
        w("        }")
        w("    } else {")
        w("        let mut i = 0usize;")
        w("        while i < n {")
        w("            let nm = *names_ptr.add(i);")
        w("            if keep_create_extension(nm) { in_place.buf[out] = nm; out += 1; }")
        w("            i += 1;")
        w("        }")
        w("    }")
        w("    *(info.add(count_off) as *mut u32) = out as u32;")
        w("    let newp = if in_place.use_vec { in_place.vec.as_ptr() } else { in_place.buf.as_ptr() };")
        w("    *(info.add(names_off) as *mut *const *const c_char) = newp;")
        w("}")
        w("")
        w("struct FilteredNames {")
        w("    active: bool,")
        w("    use_vec: bool,")
        w("    info: *mut u8,")
        w("    count_off: usize,")
        w("    names_off: usize,")
        w("    orig_count: u32,")
        w("    orig_names: *const *const c_char,")
        w("    buf: [*const c_char; MAX_CREATE_EXT_NAMES],")
        w("    vec: Vec<*const c_char>,")
        w("}")
        w("impl FilteredNames {")
        w("    unsafe fn new() -> Self {")
        w("        Self { active: false, use_vec: false, info: null_mut(), count_off: 0, names_off: 0,")
        w("               orig_count: 0, orig_names: null_mut(),")
        w("               buf: [null_mut(); MAX_CREATE_EXT_NAMES], vec: Vec::new() }")
        w("    }")
        w("    unsafe fn restore(&self) {")
        w("        if self.active && !self.info.is_null() {")
        w("            *(self.info.add(self.count_off) as *mut u32) = self.orig_count;")
        w("            *(self.info.add(self.names_off) as *mut *const *const c_char) = self.orig_names;")
        w("        }")
        w("    }")
        w("}")
        w("")
        # enumeration helpers
        w("type PFN_EnumerateInstanceExtensionProperties =")
        w("    unsafe extern \"C\" fn(*const c_char, *mut u32, *mut VkExtensionProperties) -> i32;")
        w("type PFN_EnumerateDeviceExtensionProperties =")
        w("    unsafe extern \"C\" fn(u64, *const c_char, *mut u32, *mut VkExtensionProperties) -> i32;")
        w("")
        w("unsafe fn filter_enum_buffer(buf: &mut Vec<VkExtensionProperties>, got: usize) -> usize {")
        w("    let mut out = 0usize;")
        w("    let mut i = 0usize;")
        w("    while i < got {")
        w("        if extension_name_field_allowed(&buf.get_unchecked(i).extension_name) {")
        w("            if out != i { *buf.get_unchecked_mut(out) = *buf.get_unchecked(i); }")
        w("            out += 1;")
        w("        }")
        w("        i += 1;")
        w("    }")
        w("    out")
        w("}")
        w("")
        w("unsafe fn finish_enum(p_count: *mut u32, p_props: *mut VkExtensionProperties,")
        w("                      buf: &Vec<VkExtensionProperties>, out: usize, host_rc: i32) -> i32 {")
        w("    if p_props.is_null() {")
        w("        if !p_count.is_null() { *p_count = out as u32; }")
        w("        return if host_rc == 5 { 5 } else { 0 };")
        w("    }")
        w("    if p_count.is_null() { return 0; }")
        w("    let cap = *p_count as usize;")
        w("    let n = cap.min(out);")
        w("    if n != 0 { core::ptr::copy_nonoverlapping(buf.as_ptr(), p_props, n); }")
        w("    *p_count = n as u32;")
        w("    if out > cap { 5 } else if host_rc == 5 { 5 } else { 0 }")
        w("}")
        w("")
        w("unsafe fn enumerate_filtered3(f: *mut c_void, layer: *const c_char,")
        w("                              p_count: *mut u32, p_props: *mut VkExtensionProperties) -> i32 {")
        w("    let real: PFN_EnumerateInstanceExtensionProperties = transmute(f);")
        w("    if !layer.is_null() { return real(layer, p_count, p_props); }")
        w("    let mut total: u32 = 0;")
        w("    let rc0 = real(null(), &mut total, null_mut());")
        w("    if rc0 != 0 && rc0 != 5 { return rc0; }")
        w("    let mut buf: Vec<VkExtensionProperties> = Vec::new();")
        w("    buf.resize(total as usize, VkExtensionProperties::ZERO);")
        w("    let mut got = total;")
        w("    let rc = real(null(), &mut got, buf.as_mut_ptr());")
        w("    if rc != 0 && rc != 5 { return rc; }")
        w("    let out = filter_enum_buffer(&mut buf, got as usize);")
        w("    finish_enum(p_count, p_props, &buf, out, rc)")
        w("}")
        w("")
        w("unsafe fn enumerate_filtered4(f: *mut c_void, phys: u64, layer: *const c_char,")
        w("                              p_count: *mut u32, p_props: *mut VkExtensionProperties) -> i32 {")
        w("    let real: PFN_EnumerateDeviceExtensionProperties = transmute(f);")
        w("    if !layer.is_null() { return real(phys, layer, p_count, p_props); }")
        w("    let mut total: u32 = 0;")
        w("    let rc0 = real(phys, null(), &mut total, null_mut());")
        w("    if rc0 != 0 && rc0 != 5 { return rc0; }")
        w("    let mut buf: Vec<VkExtensionProperties> = Vec::new();")
        w("    buf.resize(total as usize, VkExtensionProperties::ZERO);")
        w("    let mut got = total;")
        w("    let rc = real(phys, null(), &mut got, buf.as_mut_ptr());")
        w("    if rc != 0 && rc != 5 { return rc; }")
        w("    let out = filter_enum_buffer(&mut buf, got as usize);")
        w("    finish_enum(p_count, p_props, &buf, out, rc)")
        w("}")
        w("")
        w("// ---------------------------------------------------------------------------")
        w("// Public configuration / injection API")
        w("// ---------------------------------------------------------------------------")
        w("")
        w("/// Inject host proc-address resolvers (for tests or an existing loader bridge).")
        w("pub unsafe fn set_host_proc_addrs(gipa: *mut c_void, gdpa: *mut c_void) {")
        w("    HOST_GIPA.store(gipa, Ordering::Relaxed);")
        w("    HOST_GDPA.store(gdpa, Ordering::Relaxed);")
        w("}")
        w("")
        w("/// Force the cached host pointer for one command (used by tests/custom loaders).")
        w("pub unsafe fn set_host_fn(name: *const c_char, ptr: *mut c_void) -> bool {")
        w("    let Some(i) = find_command(name) else { return false; };")
        w("    HOST_FNS[i].store(ptr, Ordering::Relaxed);")
        w("    true")
        w("}")
        w("")
        w("/// Install an optional special-case hook. The hook has the same thunk ABI.")
        w("pub unsafe fn set_hook(name: *const c_char, f: *mut c_void) -> bool {")
        w("    let Some(i) = find_command(name) else { return false; };")
        w("    HOOKS[i].store(f, Ordering::Relaxed);")
        w("    true")
        w("}")
        w("")
        w("pub fn set_stored_instance(handle: u64) { STORED_INSTANCE.store(handle, Ordering::Relaxed); }")
        w("pub fn set_stored_device(handle: u64) { STORED_DEVICE.store(handle, Ordering::Relaxed); }")
        w("pub fn stored_instance() -> u64 { STORED_INSTANCE.load(Ordering::Relaxed) }")
        w("pub fn stored_device() -> u64 { STORED_DEVICE.load(Ordering::Relaxed) }")
        w("pub fn missing_call_count() -> u32 { MISSING_CALLS.load(Ordering::Relaxed) }")
        w("")
        w("/// Drop all cached host function pointers and hooks. Cold; for tests/reloads.")
        w("pub fn reset_cache() {")
        w("    for i in 0..COMMAND_COUNT {")
        w("        HOST_FNS[i].store(null_mut(), Ordering::Relaxed);")
        w("        HOOKS[i].store(null_mut(), Ordering::Relaxed);")
        w("    }")
        w("    MISSING_CALLS.store(0, Ordering::Relaxed);")
        w("}")
        w("")
        w("/// Return the thunk trampoline for an allowed command name.")
        w("pub unsafe fn thunk_by_name(name: *const c_char) -> Option<ThunkFn> {")
        w("    let i = find_command(name)?;")
        w("    let info = COMMANDS.get_unchecked(i);")
        w("    if !info.allowed { return None; }")
        w("    Some(info.thunk)")
        w("}")
        w("")
        w("/// Find the command index for a name.")
        w("pub unsafe fn command_index(name: *const c_char) -> Option<usize> { find_command(name) }")
        w("")
        w("/// Return a command's public metadata by index.")
        w("pub fn command_info(idx: usize) -> Option<&'static CommandInfo> { COMMANDS.get(idx) }")
        w("")

    def _emit_thunk(self, w, idx: int, cmd: Command):
        w("")
        w("#[doc = \"Direct thunk for %s (%s)\"]" %
          (cmd.name, CLASS_LABELS[cmd.cls]))
        w("pub unsafe extern \"C\" fn %s_thunk(args: *const u64, ret: *mut u64) {" % cmd.name)
        w("    const IDX: usize = %d;" % idx)

        # hook dispatch for special commands
        if cmd.cls == CLASS_SPECIAL:
            w("    let h = HOOKS[IDX].load(Ordering::Relaxed);")
            w("    if !h.is_null() {")
            w("        let hf: ThunkFn = transmute(h);")
            w("        hf(args, ret);")
            w("        return;")
            w("    }")

        # custom special bodies
        sk = cmd.special_kind if cmd.cls == CLASS_SPECIAL else ""
        if sk == "gipa":
            w("    let inst = if args.is_null() { 0 } else { *args };")
            w("    if inst != 0 { STORED_INSTANCE.store(inst, Ordering::Relaxed); }")
            w("    let name = if args.is_null() { null_mut() } else { *args.add(1) as *const c_char };")
            w("    let p = lookup_trampoline(name, false);")
            w("    if !ret.is_null() { *ret = p as usize as u64; }")
            w("}")
            return
        if sk == "gdpa":
            w("    let dev = if args.is_null() { 0 } else { *args };")
            w("    if dev != 0 { STORED_DEVICE.store(dev, Ordering::Relaxed); }")
            w("    let name = if args.is_null() { null_mut() } else { *args.add(1) as *const c_char };")
            w("    let p = lookup_trampoline(name, true);")
            w("    if !ret.is_null() { *ret = p as usize as u64; }")
            w("}")
            return
        if sk == "enum_instance_ext":
            w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
            w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
            w("    if f.is_null() {")
            w("        let cnt = *args.add(1) as *mut u32;")
            w("        if !cnt.is_null() { *cnt = 0; }")
            w("        *ret = 0;")
            w("        return;")
            w("    }")
            w("    let layer = *args.add(0) as *const c_char;")
            w("    let pc = *args.add(1) as *mut u32;")
            w("    let pp = *args.add(2) as *mut VkExtensionProperties;")
            w("    let r = enumerate_filtered3(f, layer, pc, pp);")
            w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
            w("}")
            return
        if sk == "enum_device_ext":
            w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
            w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
            w("    if f.is_null() {")
            w("        let cnt = *args.add(2) as *mut u32;")
            w("        if !cnt.is_null() { *cnt = 0; }")
            w("        *ret = 0;")
            w("        return;")
            w("    }")
            w("    let phys = *args.add(0);")
            w("    let layer = *args.add(1) as *const c_char;")
            w("    let pc = *args.add(2) as *mut u32;")
            w("    let pp = *args.add(3) as *mut VkExtensionProperties;")
            w("    let r = enumerate_filtered4(f, phys, layer, pc, pp);")
            w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
            w("}")
            return

        # generate argument locals first (all standard + special bodies use them)
        self._emit_arg_locals(w, cmd)

        if sk in ("create_instance", "create_device"):
            self._emit_create_body(w, cmd, sk)
            return
        if sk == "gralloc_usage1":
            self._emit_gralloc1(w, cmd)
            return
        if sk == "gralloc_usage2":
            self._emit_gralloc2(w, cmd)
            return
        if sk == "gralloc_usage34":
            self._emit_gralloc34(w, cmd)
            return
        if sk == "signal_release_android":
            self._emit_signal_release(w, cmd)
            return
        if sk == "acquire_image_android":
            self._emit_acquire_android(w, cmd)
            return
        if sk in ("ahb_props", "ahb_memory"):
            self._emit_generic_call(w, cmd, fallback_missing=-7)
            return

        # standard host call (passthrough / pnext filter / generic special)
        self._emit_generic_call(w, cmd, fallback_missing=None)

    def _emit_arg_locals(self, w, cmd: Command):
        # args is required to be non-null for any command with parameters; the
        # translator passes its register+stack image array directly.
        for i, p in enumerate(cmd.params):
            slot = p.slot
            if p.abi_rust == "ptr":
                w("    let a%d: *mut c_void = *args.add(%d) as *mut c_void;" % (i, slot))
            elif p.abi_rust == "f32":
                w("    let a%d: f32 = f32::from_bits(*args.add(%d) as u32);" % (i, slot))
            elif p.abi_rust == "f64":
                w("    let a%d: f64 = f64::from_bits(*args.add(%d));" % (i, slot))
            else:
                rt = p.abi_rust
                w("    let a%d: %s = *args.add(%d) as %s;" % (i, rt, slot, rt))

    def _emit_pnext_filter_pre(self, w, cmd: Command, patches_var="patches"):
        specs = cmd.filter_params
        if not specs:
            return
        w("    let mut %s = PatchSet::new();" % patches_var)
        for fs in specs:
            p = cmd.params[fs.param_idx]
            if fs.kind == "single":
                w("    filter_struct(a%d, &mut %s);" % (fs.param_idx, patches_var))
            elif fs.kind == "array_val":
                w("    if !a%d.is_null() {" % fs.param_idx)
                w("        filter_struct_array(a%d, (a%d as usize), %d, &mut %s);" %
                  (fs.param_idx, fs.count_idx, fs.stride, patches_var))
                w("    }")
            elif fs.kind == "array_ptr":
                cr = fs.count_rust
                w("    if !a%d.is_null() && !a%d.is_null() {" % (fs.param_idx, fs.count_idx))
                w("        let cnt = *(a%d as *const %s) as usize;" % (fs.count_idx, cr))
                w("        filter_struct_array(a%d, cnt, %d, &mut %s);" %
                  (fs.param_idx, fs.stride, patches_var))
                w("    }")
    def _host_fn_sig(self, cmd: Command) -> str:
        parts = []
        for p in cmd.params:
            if p.abi_rust == "ptr":
                parts.append("*mut c_void")
            else:
                parts.append(p.abi_rust)
        args = ", ".join(parts)
        if cmd.ret_kind == "void":
            return "unsafe extern \"C\" fn(%s)" % args
        return "unsafe extern \"C\" fn(%s) -> %s" % (args, cmd.ret_rust)

    def _store_ret(self, w, cmd: Command):
        if cmd.ret_kind == "void":
            w("    if !ret.is_null() { *ret = 0; }")
        elif cmd.ret_kind == "i32" or cmd.ret_kind == "u32":
            w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        elif cmd.ret_kind == "ptr":
            w("    if !ret.is_null() { *ret = r as usize as u64; }")
        else:
            w("    if !ret.is_null() { *ret = r as u64; }")

    def _emit_generic_call(self, w, cmd: Command, fallback_missing: Optional[int]):
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        if fallback_missing is not None:
            miss_lit = "0xffff_fff9u64" if fallback_missing == -7 else "%du64" % fallback_missing
            w("    if f.is_null() { if !ret.is_null() { *ret = %s; } return; }" % miss_lit)
        else:
            if cmd.ret_kind == "i32":
                w("    if f.is_null() { if !ret.is_null() { *ret = 0xffff_fff9u64; } return; }")
            else:
                w("    if f.is_null() { if !ret.is_null() { *ret = 0; } return; }")
        self._emit_pnext_filter_pre(w, cmd)
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        call_args = ", ".join("a%d" % i for i in range(len(cmd.params)))
        if cmd.ret_kind == "void":
            w("    fp(%s);" % call_args)
        else:
            w("    let r = fp(%s);" % call_args)
        if cmd.filter_params:
            w("    patches.restore();")
        self._store_ret(w, cmd)
        w("}")

    def _emit_create_body(self, w, cmd: Command, which: str):
        is_inst = which == "create_instance"
        info_idx = 0 if is_inst else 1
        out_idx = 2 if is_inst else 3
        count_off = ("VK_INSTANCE_CREATE_INFO_EXT_COUNT_OFF" if is_inst
                     else "VK_DEVICE_CREATE_INFO_EXT_COUNT_OFF")
        names_off = ("VK_INSTANCE_CREATE_INFO_EXT_NAMES_OFF" if is_inst
                     else "VK_DEVICE_CREATE_INFO_EXT_NAMES_OFF")
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        if cmd.ret_kind == "i32":
            w("    if f.is_null() { if !ret.is_null() { *ret = 0xffff_fff9u64; } return; }")
        else:
            w("    if f.is_null() { if !ret.is_null() { *ret = 0; } return; }")
        # pnext filter on pCreateInfo
        w("    let mut patches = PatchSet::new();")
        w("    filter_struct(a%d, &mut patches);" % info_idx)
        w("    let mut fnames = FilteredNames::new();")
        w("    filter_create_ext_list(a%d as *mut u8, %s, %s, &mut fnames);" %
          (info_idx, count_off, names_off))
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        call_args = ", ".join("a%d" % i for i in range(len(cmd.params)))
        if cmd.ret_kind == "void":
            w("    fp(%s);" % call_args)
        else:
            w("    let r = fp(%s);" % call_args)
        w("    fnames.restore();")
        w("    patches.restore();")
        # capture output handle on success
        if is_inst:
            w("    if a%d.is_null() { if !ret.is_null() { *ret = 0xffff_fff9u64; } return; }" % out_idx)
            if cmd.ret_kind == "i32":
                w("    if r == 0 { let h = *(a%d as *const u64); if h != 0 { STORED_INSTANCE.store(h, Ordering::Relaxed); } }" % out_idx)
            w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        else:
            if cmd.ret_kind == "i32":
                w("    if r == 0 && !a%d.is_null() { let h = *(a%d as *const u64); if h != 0 { STORED_DEVICE.store(h, Ordering::Relaxed); } }" % (out_idx, out_idx))
            w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        w("}")

    def _emit_gralloc1(self, w, cmd: Command):
        # device, format, imageUsage, int* grallocUsage (slot 3)
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        w("    if f.is_null() {")
        w("        if !a3.is_null() { *(a3 as *mut i32) = SWAPCHAIN_PRODUCER_USAGE as i32; }")
        w("        if !ret.is_null() { *ret = 0; }")
        w("        return;")
        w("    }")
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        w("    let r = fp(a0, a1, a2, a3);")
        w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        w("}")

    def _emit_gralloc2(self, w, cmd: Command):
        # device, format, imageUsage, swapchainImageUsage, uint64_t* consumer, uint64_t* producer
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        w("    if f.is_null() {")
        w("        if !a4.is_null() { *(a4 as *mut u64) = 0; }")
        w("        if !a5.is_null() { *(a5 as *mut u64) = SWAPCHAIN_PRODUCER_USAGE; }")
        w("        if !ret.is_null() { *ret = 0; }")
        w("        return;")
        w("    }")
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        w("    let r = fp(a0, a1, a2, a3, a4, a5);")
        w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        w("}")

    def _emit_gralloc34(self, w, cmd: Command):
        # device, const void* info, uint64_t* usage (slot 2)
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        w("    if f.is_null() {")
        w("        if !a2.is_null() { *(a2 as *mut u64) = SWAPCHAIN_PRODUCER_USAGE; }")
        w("        if !ret.is_null() { *ret = 0; }")
        w("        return;")
        w("    }")
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        w("    let r = fp(a0, a1, a2);")
        w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        w("}")

    def _emit_signal_release(self, w, cmd: Command):
        # queue, waitCount, waitSemaphores, image, int* pNativeFenceFd (slot 4)
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        w("    if f.is_null() {")
        w("        if !a4.is_null() { *(a4 as *mut i32) = -1; }")
        w("        if !ret.is_null() { *ret = 0; }")
        w("        return;")
        w("    }")
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        w("    let r = fp(a0, a1, a2, a3, a4);")
        w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        w("}")

    def _emit_acquire_android(self, w, cmd: Command):
        # device, image, int nativeFenceFd (slot 2), semaphore, fence
        w("    let f = HOST_FNS[IDX].load(Ordering::Relaxed);")
        w("    let f = if f.is_null() { resolve_host(IDX, args) } else { f };")
        w("    if f.is_null() {")
        w("        let fd = a2 as i32;")
        w("        if fd >= 0 { let _ = close(fd); }")
        w("        if !ret.is_null() { *ret = 0; }")
        w("        return;")
        w("    }")
        w("    let fp: %s = transmute(f);" % self._host_fn_sig(cmd))
        w("    let r = fp(a0, a1, a2, a3, a4);")
        w("    if !ret.is_null() { *ret = (r as u32) as u64; }")
        w("}")

    def _emit_api_tail(self) -> str:
        return "\n".join([
            "/// Convenience: name of a class constant (for diagnostics/tests).",
            "pub fn class_name(cls: u8) -> &'static str {",
            "    match cls {",
            "        0 => \"passthrough\",",
            "        1 => \"pnext_filter\",",
            "        2 => \"handle_remap\",",
            "        3 => \"special\",",
            "        _ => \"unknown\",",
            "    }",
            "}",
        ])


# ---------------------------------------------------------------------------
# Layout calculator

class Layout:
    def __init__(self, gen: Generator):
        self.gen = gen
        self.types = gen.types
        self.consts = gen.consts
        self.cache: Dict[str, Tuple[int, int]] = {}
        self.offsets_cache: Dict[str, Dict[str, Tuple[int, Optional[str], bool, int]]] = {}
        self.busy: Set[str] = set()

    def resolve(self, n: str) -> str:
        return self.gen.resolve_type(n)

    def scalar_size_align(self, n: str) -> Tuple[int, int]:
        rt = self.gen.rust_scalar_type(n)
        if rt in ("u8", "i8"):
            return 1, 1
        if rt in ("u16", "i16"):
            return 2, 2
        if rt in ("u32", "i32", "f32"):
            return 4, 4
        if rt in ("u64", "i64", "usize", "f64"):
            return 8, 8
        return 8, 8

    def member_info(self, m: ET.Element):
        txt = join_text(m)
        is_ptr = "*" in txt
        ty = m.findtext("type")
        if ty is None:
            ty = "void"
        arrs = re.findall(r"\[([^\]]*)\]", txt)
        count = 1
        if arrs:
            a = arrs[0].strip()
            if a.isdigit():
                count = int(a)
            elif a in self.consts:
                count = self.consts[a]
            else:
                val = self.gen.enum_value(a)
                if val is None:
                    raise ValueError("unresolved array length %r in %s" % (a, txt))
                count = val
        return ty, is_ptr, count

    def size_align(self, name: str) -> Tuple[int, int]:
        n = self.resolve(name)
        if n in self.cache:
            return self.cache[n]
        t = self.types.get(n)
        if t is None or t.get("category") not in ("struct", "union"):
            return self.scalar_size_align(n)
        if n in self.busy:
            # A by-value recursive struct cannot happen; pointers are handled
            # before recursion.
            return 8, 8
        self.busy.add(n)
        members = [m for m in t.findall("member") if decl_applies(m)]
        if t.get("category") == "struct":
            off = 0
            max_align = 1
            for m in members:
                ty, is_ptr, count = self.member_info(m)
                if is_ptr:
                    esz, eal = 8, 8
                else:
                    esz, eal = self.size_align(ty)
                off = (off + eal - 1) // eal * eal
                off += esz * count
                if eal > max_align:
                    max_align = eal
            size = (off + max_align - 1) // max_align * max_align
        else:
            max_size = 0
            max_align = 1
            for m in members:
                ty, is_ptr, count = self.member_info(m)
                if is_ptr:
                    esz, eal = 8, 8
                else:
                    esz, eal = self.size_align(ty)
                if esz * count > max_size:
                    max_size = esz * count
                if eal > max_align:
                    max_align = eal
            size = (max_size + max_align - 1) // max_align * max_align
        self.busy.remove(n)
        self.cache[n] = (size, max_align)
        return size, max_align

    def field_offsets(self, name: str):
        n = self.resolve(name)
        if n in self.offsets_cache:
            return self.offsets_cache[n]
        t = self.types.get(n)
        if t is None or t.get("category") != "struct":
            raise ValueError("not a struct: " + name)
        off = 0
        max_align = 1
        out: Dict[str, Tuple[int, Optional[str], bool, int]] = {}
        for m in [m for m in t.findall("member") if decl_applies(m)]:
            ty, is_ptr, count = self.member_info(m)
            if is_ptr:
                esz, eal = 8, 8
            else:
                esz, eal = self.size_align(ty)
            off = (off + eal - 1) // eal * eal
            mname = m.findtext("name")
            if mname:
                out[mname] = (off, ty, is_ptr, count)
            off += esz * count
            if eal > max_align:
                max_align = eal
        self.offsets_cache[n] = out
        return out


# ---------------------------------------------------------------------------
# CLI

def find_xml(explicit: Optional[str]) -> str:
    candidates = []
    if explicit:
        candidates.append(explicit)
    env = os.environ.get("ALR_VK_XML") or os.environ.get("VK_XML")
    if env:
        candidates.append(env)
    here = os.path.dirname(os.path.abspath(__file__))
    candidates += [
        "/usr/share/vulkan/registry/vk.xml",
        os.path.join(here, "vk.xml"),
    ]
    for c in candidates:
        if c and os.path.isfile(c):
            return c
    raise SystemExit("vk.xml not found; pass it as the first argument or set ALR_VK_XML")


def main(argv: Optional[List[str]] = None) -> int:
    ap = argparse.ArgumentParser(description="Generate direct Vulkan host thunks from vk.xml")
    ap.add_argument("xml", nargs="?", help="path to vk.xml (default: ALR_VK_XML or /usr/share/vulkan/registry/vk.xml)")
    ap.add_argument("-o", "--output", help="write generated Rust here (default stdout)")
    ap.add_argument("--coverage", help="write coverage JSON report here")
    ap.add_argument("--print-coverage", action="store_true", help="print coverage JSON to stderr")
    args = ap.parse_args(argv)
    xml_path = find_xml(args.xml)
    gen = Generator(xml_path)
    rust = gen.generate_rust()
    cov = gen.coverage()
    if args.coverage:
        with open(args.coverage, "w") as f:
            json.dump(cov, f, indent=2, sort_keys=True)
            f.write("\n")
    if args.print_coverage:
        print(json.dumps(cov, indent=2, sort_keys=True), file=sys.stderr)
    if args.output:
        with open(args.output, "w") as f:
            f.write(rust)
    else:
        sys.stdout.write(rust)
    return 0


if __name__ == "__main__":
    sys.exit(main())
