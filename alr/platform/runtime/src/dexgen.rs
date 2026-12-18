//! Minimal DEX writer used to synthesise the `alr` Activity launcher and minimal
//! framework-stub classes (`android.app.Activity`, `android.os.Bundle`,
//! `android.util.Log`) so that real ART can execute an APK's Activity lifecycle.
//!
//! The output passes ART's DexFileVerifier (verified by the `alr run --engine art`
//! integration test).

use sha1::Digest as _;

#[derive(Clone, Debug)]
pub enum Op {
    ConstString(u8, String),
    Const4(u8, i8),
    SGetObject { dst: u8, class: String, name: String, ty: String },
    Invoke { kind: u8, args: Vec<u8>, class: String, name: String, params: Vec<String>, ret: String },
    MoveResultObj(u8),
    ReturnVoid,
    Return(u8),
    NewInstance(u8, String),
}

#[derive(Clone, Debug)]
pub struct MethodSpec {
    pub class: String,
    pub name: String,
    pub params: Vec<String>,
    pub ret: String,
    pub access: u32,
    pub virtual_: bool,
    /// registers_size, ins_size, ops
    pub code: Option<(u16, u16, Vec<Op>)>,
}

#[derive(Clone, Debug)]
pub struct ClassSpec {
    pub name: String,
    pub super_name: Option<String>,
    pub access: u32,
    pub methods: Vec<MethodSpec>,
}

fn shorty_char(desc: &str) -> char {
    match desc.chars().next().unwrap_or('V') {
        'L' => 'L',
        '[' => 'L',
        other => other,
    }
}

fn uleb128(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn u16v(v: u16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
fn u32v(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

pub fn build_dex(classes: &[ClassSpec]) -> Vec<u8> {
    // ---- pass 1: collect strings, types, protos, fields, methods
    let mut strings: Vec<String> = Vec::new();
    let add_str = |strings: &mut Vec<String>, s: &str| {
        if !strings.iter().any(|x| x == s) {
            strings.push(s.to_string());
        }
    };
    let mut proto_keys: Vec<(Vec<String>, String)> = Vec::new();
    let mut method_keys: Vec<(String, String, Vec<String>, String)> = Vec::new();
    let mut field_keys: Vec<(String, String, String)> = Vec::new(); // class, type, name
    let add_proto = |protos: &mut Vec<(Vec<String>, String)>, params: &[String], ret: &str| {
        let key = (params.to_vec(), ret.to_string());
        if !protos.contains(&key) {
            protos.push(key);
        }
    };
    let add_method = |methods: &mut Vec<(String, String, Vec<String>, String)>,
                      class: &str,
                      name: &str,
                      params: &[String],
                      ret: &str| {
        let key = (class.to_string(), name.to_string(), params.to_vec(), ret.to_string());
        if !methods.contains(&key) {
            methods.push(key);
        }
    };
    let add_field = |fields: &mut Vec<(String, String, String)>, class: &str, name: &str, ty: &str| {
        let key = (class.to_string(), ty.to_string(), name.to_string());
        if !fields.contains(&key) {
            fields.push(key);
        }
    };

    for c in classes {
        add_str(&mut strings, &c.name);
        if let Some(s) = &c.super_name {
            add_str(&mut strings, s);
        }
        for m in &c.methods {
            add_str(&mut strings, &m.name);
            add_str(&mut strings, &m.ret);
            for p in &m.params {
                add_str(&mut strings, p);
            }
            add_proto(&mut proto_keys, &m.params, &m.ret);
            add_method(&mut method_keys, &m.class, &m.name, &m.params, &m.ret);
            if let Some((_, _, ops)) = &m.code {
                for op in ops {
                    match op {
                        Op::ConstString(_, s) => add_str(&mut strings, s),
                        Op::SGetObject { class, name, ty, .. } => {
                            add_str(&mut strings, class);
                            add_str(&mut strings, name);
                            add_str(&mut strings, ty);
                            add_field(&mut field_keys, class, name, ty);
                        }
                        Op::NewInstance(_, class) => add_str(&mut strings, class),
                        Op::Invoke { class, name, params, ret, .. } => {
                            add_str(&mut strings, class);
                            add_str(&mut strings, name);
                            add_str(&mut strings, ret);
                            for p in params {
                                add_str(&mut strings, p);
                            }
                            add_proto(&mut proto_keys, params, ret);
                            add_method(&mut method_keys, class, name, params, ret);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    for (params, ret) in &proto_keys {
        let mut shorty = String::new();
        shorty.push(shorty_char(ret));
        for p in params {
            shorty.push(shorty_char(p));
        }
        add_str(&mut strings, &shorty);
    }
    // types = all descriptors
    let mut types: Vec<String> = Vec::new();
    let add_type = |types: &mut Vec<String>, s: &str| {
        if !types.iter().any(|x| x == s) {
            types.push(s.to_string());
        }
    };
    for c in classes {
        add_type(&mut types, &c.name);
        if let Some(s) = &c.super_name {
            add_type(&mut types, s);
        }
    }
    for (class, ty, _) in &field_keys {
        add_str(&mut strings, class);
        add_str(&mut strings, ty);
        add_type(&mut types, class);
        add_type(&mut types, ty);
    }
    for (params, ret) in &proto_keys {
        add_type(&mut types, ret);
        for p in params {
            add_type(&mut types, p);
        }
    }
    for (class, _, params, ret) in &method_keys {
        add_str(&mut strings, class);
        add_str(&mut strings, ret);
        for p in params {
            add_str(&mut strings, p);
        }
        add_type(&mut types, class);
        add_type(&mut types, ret);
        for p in params {
            add_type(&mut types, p);
        }
    }

    // sort string_ids by UTF-16 code points
    strings.sort_by(|a, b| a.encode_utf16().collect::<Vec<u16>>().cmp(&b.encode_utf16().collect::<Vec<u16>>()));
    let sidx = |s: &str| -> u16 { strings.iter().position(|x| x == s).unwrap() as u16 };

    // type_ids sorted by string index
    types.sort_by_key(|t| sidx(t));
    let tidx = |t: &str| -> u16 { types.iter().position(|x| x == t).unwrap() as u16 };

    // proto_ids sorted by (return type, params)
    let mut protos: Vec<(String, Vec<String>, String)> = proto_keys
        .iter()
        .map(|(params, ret)| {
            let mut shorty = String::new();
            shorty.push(shorty_char(ret));
            for p in params {
                shorty.push(shorty_char(p));
            }
            (shorty, params.clone(), ret.clone())
        })
        .collect();
    protos.sort_by_key(|(_, params, ret)| {
        let r = tidx(ret);
        let ps: Vec<u16> = params.iter().map(|p| tidx(p)).collect();
        (r, ps)
    });
    let pidx = |params: &[String], ret: &str| -> u16 {
        protos.iter().position(|(_, pp, r)| pp == params && r == ret).unwrap() as u16
    };

    // field_ids sorted by (class_idx, name_idx, type_idx)
    let mut fields: Vec<(String, String, String)> = field_keys.clone();
    fields.sort_by_key(|(class, ty, name)| (tidx(class), sidx(name), tidx(ty)));
    let fidx = |class: &str, name: &str, ty: &str| -> u16 {
        fields.iter().position(|(c, t, n)| c == class && t == ty && n == name).unwrap() as u16
    };

    // method_ids sorted by (class_idx, name_idx, proto_idx)
    let mut methods: Vec<(String, String, Vec<String>, String)> = method_keys.clone();
    methods.sort_by_key(|(class, name, params, ret)| (tidx(class), sidx(name), pidx(params, ret)));
    let midx = |class: &str, name: &str, params: &[String], ret: &str| -> u16 {
        methods
            .iter()
            .position(|(c, n, p, r)| c == class && n == name && p == params && r == ret)
            .unwrap() as u16
    };

    // class_defs sorted by class_idx
    let mut sorted_classes: Vec<&ClassSpec> = classes.iter().collect();
    sorted_classes.sort_by_key(|c| tidx(&c.name));

    // ---- pass 2: layout
    let header_size = 0x70usize;
    let string_ids_off = header_size;
    let type_ids_off = string_ids_off + 4 * strings.len();
    let proto_ids_off = type_ids_off + 4 * types.len();
    let field_ids_off = proto_ids_off + 12 * protos.len();
    let method_ids_off = field_ids_off + 8 * fields.len();
    let class_defs_off = method_ids_off + 8 * methods.len();
    let mut pos = class_defs_off + 32 * sorted_classes.len();
    while pos % 4 != 0 {
        pos += 1;
    }
    let data_off = pos;
    let mut data: Vec<u8> = Vec::new();
    let base = data_off;

    // string_data_items
    let mut string_data_off = Vec::with_capacity(strings.len());
    for s in &strings {
        string_data_off.push((base + data.len()) as u32);
        let units: Vec<u16> = s.encode_utf16().collect();
        uleb128(units.len() as u32, &mut data);
        for u in units {
            if u == 0 {
                data.push(0xc0);
                data.push(0x80);
            } else if u < 0x80 {
                data.push(u as u8);
            } else {
                data.push(u as u8);
            }
        }
        data.push(0);
    }
    while (base + data.len()) % 4 != 0 {
        data.push(0);
    }

    // type_lists for protos with params
    let mut proto_params_off = vec![0u32; protos.len()];
    for (i, (_, params, _)) in protos.iter().enumerate() {
        if params.is_empty() {
            continue;
        }
        while (base + data.len()) % 4 != 0 {
            data.push(0);
        }
        proto_params_off[i] = (base + data.len()) as u32;
        data.extend_from_slice(&u32v(params.len() as u32));
        for p in params {
            data.extend_from_slice(&u16v(tidx(p)));
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
    }

    // code items
    let mut code_offsets: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    let method_key = |m: &MethodSpec| -> String {
        format!("{}->{}({}){}", m.class, m.name, m.params.join(""), m.ret)
    };
    for c in &sorted_classes {
        for m in &c.methods {
            let Some((regs, ins, ops)) = &m.code else { continue };
            while (base + data.len()) % 4 != 0 {
                data.push(0);
            }
            let mut insns: Vec<u16> = Vec::new();
            for op in ops {
                match op {
                    Op::ConstString(v, s) => {
                        insns.push(0x001a | ((*v as u16) << 8));
                        insns.push(sidx(s));
                    }
                    Op::Const4(v, n) => {
                        insns.push(0x0012 | ((*v as u16) << 8) | (((*n as u16) & 0xf) << 12));
                    }
                    Op::SGetObject { dst, class, name, ty } => {
                        insns.push(0x0062 | ((*dst as u16) << 8));
                        insns.push(fidx(class, name, ty));
                    }
                    Op::MoveResultObj(v) => insns.push(0x000c | ((*v as u16) << 8)),
                    Op::ReturnVoid => insns.push(0x000e),
                    Op::Return(v) => insns.push(0x000f | ((*v as u16) << 8)),
                    Op::NewInstance(v, class) => {
                        insns.push(0x0022 | ((*v as u16) << 8));
                        insns.push(tidx(class));
                    }
                    Op::Invoke { kind, args, class, name, params, ret } => {
                        assert!(args.len() <= 5);
                        let count = args.len() as u16;
                        let g = if args.len() == 5 { args[4] as u16 } else { 0 };
                        insns.push(*kind as u16 | (g << 8) | (count << 12));
                        insns.push(midx(class, name, params, ret));
                        let c0 = args.first().copied().unwrap_or(0) as u16;
                        let c1 = args.get(1).copied().unwrap_or(0) as u16;
                        let c2 = args.get(2).copied().unwrap_or(0) as u16;
                        let c3 = args.get(3).copied().unwrap_or(0) as u16;
                        insns.push(c0 | (c1 << 4) | (c2 << 8) | (c3 << 12));
                    }
                }
            }
            code_offsets.insert(method_key(m), (base + data.len()) as u32);
            data.extend_from_slice(&u16v(*regs));
            data.extend_from_slice(&u16v(*ins));
            data.extend_from_slice(&u16v(5)); // outs_size
            data.extend_from_slice(&u16v(0)); // tries_size
            data.extend_from_slice(&u32v(0)); // debug_info_off
            data.extend_from_slice(&u32v(insns.len() as u32));
            for i in insns {
                data.extend_from_slice(&u16v(i));
            }
        }
    }

    // class_data_items
    let mut class_data_off = Vec::with_capacity(sorted_classes.len());
    for c in &sorted_classes {
        class_data_off.push((base + data.len()) as u32);
        let mut direct: Vec<&MethodSpec> = Vec::new();
        let mut virt: Vec<&MethodSpec> = Vec::new();
        for m in &c.methods {
            if m.virtual_ {
                virt.push(m);
            } else {
                direct.push(m);
            }
        }
        let key_of = |m: &MethodSpec| -> u16 { midx(&m.class, &m.name, &m.params, &m.ret) };
        direct.sort_by_key(|m| key_of(m));
        virt.sort_by_key(|m| key_of(m));
        uleb128(0, &mut data);
        uleb128(0, &mut data);
        uleb128(direct.len() as u32, &mut data);
        uleb128(virt.len() as u32, &mut data);
        for list in [direct, virt] {
            let mut prev: u16 = 0;
            for m in list {
                let idx = key_of(m);
                uleb128((idx - prev) as u32, &mut data);
                uleb128(m.access, &mut data);
                let off = code_offsets.get(&method_key(m)).copied().unwrap_or(0);
                uleb128(off, &mut data);
                prev = idx;
            }
        }
    }

    // map_list
    while (base + data.len()) % 4 != 0 {
        data.push(0);
    }
    let map_off = (base + data.len()) as u32;
    let mut map_entries: Vec<(u16, u32, u32)> = vec![(0x0000, 1, 0)];
    if !strings.is_empty() {
        map_entries.push((0x0001, strings.len() as u32, string_ids_off as u32));
    }
    if !types.is_empty() {
        map_entries.push((0x0002, types.len() as u32, type_ids_off as u32));
    }
    if !protos.is_empty() {
        map_entries.push((0x0003, protos.len() as u32, proto_ids_off as u32));
    }
    if !fields.is_empty() {
        map_entries.push((0x0004, fields.len() as u32, field_ids_off as u32));
    }
    if !methods.is_empty() {
        map_entries.push((0x0005, methods.len() as u32, method_ids_off as u32));
    }
    if !sorted_classes.is_empty() {
        map_entries.push((0x0006, sorted_classes.len() as u32, class_defs_off as u32));
    }
    if !strings.is_empty() {
        map_entries.push((0x2002, strings.len() as u32, string_data_off[0]));
    }
    let type_lists: Vec<u32> = proto_params_off.iter().copied().filter(|o| *o != 0).collect();
    if !type_lists.is_empty() {
        map_entries.push((0x1001, type_lists.len() as u32, type_lists[0]));
    }
    let codes: Vec<u32> = code_offsets.values().copied().collect();
    if !codes.is_empty() {
        map_entries.push((0x2001, codes.len() as u32, *codes.iter().min().unwrap()));
    }
    if !class_data_off.is_empty() {
        map_entries.push((0x2000, class_data_off.len() as u32, class_data_off[0]));
    }
    map_entries.push((0x1000, 1, map_off));
    map_entries.sort_by_key(|e| e.2);
    data.extend_from_slice(&u32v(map_entries.len() as u32));
    for (t, count, off) in map_entries {
        data.extend_from_slice(&u16v(t));
        data.extend_from_slice(&u16v(0));
        data.extend_from_slice(&u32v(count));
        data.extend_from_slice(&u32v(off));
    }

    let file_size = data_off + data.len();
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"dex\n035\0");
    out.extend_from_slice(&u32v(0));
    out.extend_from_slice(&[0u8; 20]);
    out.extend_from_slice(&u32v(file_size as u32));
    out.extend_from_slice(&u32v(header_size as u32));
    out.extend_from_slice(&u32v(0x1234_5678));
    out.extend_from_slice(&u32v(0));
    out.extend_from_slice(&u32v(0));
    out.extend_from_slice(&u32v(map_off));
    out.extend_from_slice(&u32v(strings.len() as u32));
    out.extend_from_slice(&u32v(string_ids_off as u32));
    out.extend_from_slice(&u32v(types.len() as u32));
    out.extend_from_slice(&u32v(type_ids_off as u32));
    out.extend_from_slice(&u32v(protos.len() as u32));
    out.extend_from_slice(&u32v(proto_ids_off as u32));
    out.extend_from_slice(&u32v(fields.len() as u32));
    out.extend_from_slice(&u32v(if fields.is_empty() { 0 } else { field_ids_off as u32 }));
    out.extend_from_slice(&u32v(methods.len() as u32));
    out.extend_from_slice(&u32v(method_ids_off as u32));
    out.extend_from_slice(&u32v(sorted_classes.len() as u32));
    out.extend_from_slice(&u32v(class_defs_off as u32));
    out.extend_from_slice(&u32v(data.len() as u32));
    out.extend_from_slice(&u32v(data_off as u32));
    assert_eq!(out.len(), header_size);

    for s in &strings {
        out.extend_from_slice(&u32v(string_data_off[sidx(s) as usize]));
    }
    for t in &types {
        out.extend_from_slice(&u32v(sidx(t) as u32));
    }
    for (i, (shorty, _params, ret)) in protos.iter().enumerate() {
        out.extend_from_slice(&u32v(sidx(shorty) as u32));
        out.extend_from_slice(&u16v(tidx(ret)));
        out.extend_from_slice(&u16v(0));
        out.extend_from_slice(&u32v(proto_params_off[i]));
    }
    for (class, ty, name) in &fields {
        out.extend_from_slice(&u16v(tidx(class)));
        out.extend_from_slice(&u16v(tidx(ty)));
        out.extend_from_slice(&u32v(sidx(name) as u32));
    }
    for (class, name, params, ret) in &methods {
        out.extend_from_slice(&u16v(tidx(class)));
        out.extend_from_slice(&u16v(pidx(params, ret)));
        out.extend_from_slice(&u32v(sidx(name) as u32));
    }
    for (i, c) in sorted_classes.iter().enumerate() {
        out.extend_from_slice(&u16v(tidx(&c.name)));
        out.extend_from_slice(&u16v(0));
        out.extend_from_slice(&u32v(c.access));
        match &c.super_name {
            Some(s) => {
                out.extend_from_slice(&u16v(tidx(s)));
                out.extend_from_slice(&u16v(0));
            }
            None => {
                out.extend_from_slice(&u16v(0xffff));
                out.extend_from_slice(&u16v(0));
            }
        }
        out.extend_from_slice(&u32v(0)); // interfaces_off
        out.extend_from_slice(&u32v(0xffff_ffff)); // source_file_idx
        out.extend_from_slice(&u32v(0)); // annotations_off
        out.extend_from_slice(&u32v(class_data_off[i]));
        out.extend_from_slice(&u32v(0)); // static_values_off
    }
    out.extend_from_slice(&data);
    assert_eq!(out.len(), file_size);

    let digest = sha1::Sha1::digest(&out[32..]);
    out[12..32].copy_from_slice(&digest);
    let checksum = adler32(&out[12..]);
    out[8..12].copy_from_slice(&checksum.to_le_bytes());
    out
}

/// Build the launcher + minimal framework-stub DEX for a given Activity binary name.
/// The launcher instantiates the Activity, creates a Bundle and calls onCreate(Bundle).
/// `android.util.Log.i` prints messages through `System.out.println`.
/// Build the stub `Lalr/Canvas;` class: static methods `fill(int)`, `rect(int,int,int,int,int)`
/// and `text(String,int,int,int)` that print one `ALRCANVAS ...` line each through
/// `System.out` (via StringBuilder + Integer.toString/toHexString). The host manager parses
/// these lines and renders them into the app's Wayland window (Surface bridge, Phase 2).
fn canvas_stub_class() -> ClassSpec {
    let sb = "Ljava/lang/StringBuilder;".to_string();
    let string = "Ljava/lang/String;".to_string();
    let int = "I".to_string();
    let void = "V".to_string();
    let print = "Ljava/io/PrintStream;".to_string();
    let obj = "Ljava/lang/Object;".to_string();
    let cls = "Lalr/Canvas;".to_string();

    // Helpers that emit ops against a StringBuilder in v0, temp in v1.
    let sb_init = |ops: &mut Vec<Op>| {
        ops.push(Op::NewInstance(0, sb.clone()));
        ops.push(Op::Invoke {
            kind: 0x70,
            args: vec![0],
            class: sb.clone(),
            name: "<init>".into(),
            params: vec![],
            ret: void.clone(),
        });
    };
    let append_str = |ops: &mut Vec<Op>, v: u8| {
        ops.push(Op::Invoke {
            kind: 0x6e,
            args: vec![0, v],
            class: sb.clone(),
            name: "append".into(),
            params: vec![string.clone()],
            ret: sb.clone(),
        });
        ops.push(Op::MoveResultObj(0));
    };
    let append_const = |ops: &mut Vec<Op>, text: &str| {
        ops.push(Op::ConstString(1, text.to_string()));
        append_str(ops, 1);
    };
    // Append the per-run bridge token from the environment ($ALR_BRIDGE_TOKEN) so forged
    // stdout lines printed by the app can be rejected by the host manager.
    let append_token = |ops: &mut Vec<Op>| {
        ops.push(Op::ConstString(1, "ALR_BRIDGE_TOKEN".to_string()));
        ops.push(Op::Invoke {
            kind: 0x71,
            args: vec![1],
            class: "Ljava/lang/System;".into(),
            name: "getenv".into(),
            params: vec![string.clone()],
            ret: string.clone(),
        });
        ops.push(Op::MoveResultObj(1));
        append_str(ops, 1);
        append_const(ops, " ");
    };
    // Integer.toString(param_reg) -> StringBuilder
    let append_int = |ops: &mut Vec<Op>, reg: u8, hex: bool| {
        ops.push(Op::Invoke {
            kind: 0x71,
            args: vec![reg],
            class: "Ljava/lang/Integer;".into(),
            name: if hex { "toHexString" } else { "toString" }.into(),
            params: vec![int.clone()],
            ret: string.clone(),
        });
        ops.push(Op::MoveResultObj(1));
        append_str(ops, 1);
    };
    let finish = |ops: &mut Vec<Op>| {
        ops.push(Op::SGetObject {
            dst: 2,
            class: "Ljava/lang/System;".into(),
            name: "out".into(),
            ty: print.clone(),
        });
        ops.push(Op::Invoke {
            kind: 0x6e,
            args: vec![2, 0],
            class: print.clone(),
            name: "println".into(),
            params: vec![obj.clone()],
            ret: void.clone(),
        });
        ops.push(Op::ReturnVoid);
    };

    // fill(I)V: param at v3 (regs 4, ins 1)
    let mut fill_ops = Vec::new();
    sb_init(&mut fill_ops);
    append_const(&mut fill_ops, "ALRCANVAS ");
    append_token(&mut fill_ops);
    append_const(&mut fill_ops, "fill 0x");
    append_int(&mut fill_ops, 3, true);
    finish(&mut fill_ops);

    // rect(IIIII)V: params at v3..v7 (regs 8, ins 5)
    let mut rect_ops = Vec::new();
    sb_init(&mut rect_ops);
    append_const(&mut rect_ops, "ALRCANVAS ");
    append_token(&mut rect_ops);
    append_const(&mut rect_ops, "rect ");
    for (i, reg) in [3u8, 4, 5, 6].iter().enumerate() {
        if i > 0 {
            append_const(&mut rect_ops, " ");
        }
        append_int(&mut rect_ops, *reg, false);
    }
    append_const(&mut rect_ops, " 0x");
    append_int(&mut rect_ops, 7, true);
    finish(&mut rect_ops);

    // text(String;III)V: params at v3(str), v4(x), v5(y), v6(color) (regs 7, ins 4)
    let mut text_ops = Vec::new();
    sb_init(&mut text_ops);
    append_const(&mut text_ops, "ALRCANVAS ");
    append_token(&mut text_ops);
    append_const(&mut text_ops, "text ");
    append_int(&mut text_ops, 4, false);
    append_const(&mut text_ops, " ");
    append_int(&mut text_ops, 5, false);
    append_const(&mut text_ops, " 0x");
    append_int(&mut text_ops, 6, true);
    append_const(&mut text_ops, " ");
    append_str(&mut text_ops, 3);
    finish(&mut text_ops);

    ClassSpec {
        name: cls.clone(),
        super_name: Some(obj),
        access: 0x1,
        methods: vec![
            MethodSpec {
                class: cls.clone(),
                name: "fill".into(),
                params: vec![int.clone()],
                ret: void.clone(),
                access: 0x9,
                virtual_: false,
                code: Some((4, 1, fill_ops)),
            },
            MethodSpec {
                class: cls.clone(),
                name: "rect".into(),
                params: vec![int.clone(), int.clone(), int.clone(), int.clone(), int.clone()],
                ret: void.clone(),
                access: 0x9,
                virtual_: false,
                code: Some((8, 5, rect_ops)),
            },
            MethodSpec {
                class: cls.clone(),
                name: "text".into(),
                params: vec![string.clone(), int.clone(), int.clone(), int.clone()],
                ret: void.clone(),
                access: 0x9,
                virtual_: false,
                code: Some((7, 4, text_ops)),
            },
        ],
    }
}

/// Stub `Lalr/Notify;` (`post(title, body)`) and `Lalr/Clip;` (`copy(text)`): print
/// `ALRNOTIFY title|body` / `ALRCLIP text` through System.out; the host manager delivers
/// them to the desktop notification service / clipboard.
fn notify_clip_stub_classes() -> Vec<ClassSpec> {
    let sb = "Ljava/lang/StringBuilder;".to_string();
    let string = "Ljava/lang/String;".to_string();
    let void = "V".to_string();
    let print = "Ljava/io/PrintStream;".to_string();
    let obj = "Ljava/lang/Object;".to_string();
    let build = |regs: u16, ins: u16, head: &str, parts: &[u8], sep_between: Option<&str>, tail: Option<u8>| -> (u16, u16, Vec<Op>) {
        let mut ops = Vec::new();
        ops.push(Op::NewInstance(0, sb.clone()));
        ops.push(Op::Invoke { kind: 0x70, args: vec![0], class: sb.clone(), name: "<init>".into(), params: vec![], ret: void.clone() });
        ops.push(Op::ConstString(1, head.to_string()));
        ops.push(Op::Invoke { kind: 0x6e, args: vec![0, 1], class: sb.clone(), name: "append".into(), params: vec![string.clone()], ret: sb.clone() });
        ops.push(Op::MoveResultObj(0));
        // per-run bridge token from System.getenv("ALR_BRIDGE_TOKEN")
        ops.push(Op::ConstString(1, "ALR_BRIDGE_TOKEN".to_string()));
        ops.push(Op::Invoke { kind: 0x71, args: vec![1], class: "Ljava/lang/System;".into(), name: "getenv".into(), params: vec![string.clone()], ret: string.clone() });
        ops.push(Op::MoveResultObj(1));
        ops.push(Op::Invoke { kind: 0x6e, args: vec![0, 1], class: sb.clone(), name: "append".into(), params: vec![string.clone()], ret: sb.clone() });
        ops.push(Op::MoveResultObj(0));
        ops.push(Op::ConstString(1, " ".to_string()));
        ops.push(Op::Invoke { kind: 0x6e, args: vec![0, 1], class: sb.clone(), name: "append".into(), params: vec![string.clone()], ret: sb.clone() });
        ops.push(Op::MoveResultObj(0));
        for (i, reg) in parts.iter().enumerate() {
            if i > 0 {
                if let Some(sep) = sep_between {
                    ops.push(Op::ConstString(1, sep.to_string()));
                    ops.push(Op::Invoke { kind: 0x6e, args: vec![0, 1], class: sb.clone(), name: "append".into(), params: vec![string.clone()], ret: sb.clone() });
                    ops.push(Op::MoveResultObj(0));
                }
            }
            ops.push(Op::Invoke { kind: 0x6e, args: vec![0, *reg], class: sb.clone(), name: "append".into(), params: vec![string.clone()], ret: sb.clone() });
            ops.push(Op::MoveResultObj(0));
        }
        if let Some(t) = tail {
            ops.push(Op::SGetObject { dst: 2, class: "Ljava/lang/System;".into(), name: "out".into(), ty: print.clone() });
            ops.push(Op::Invoke { kind: 0x6e, args: vec![2, t], class: print.clone(), name: "println".into(), params: vec![obj.clone()], ret: void.clone() });
        }
        ops.push(Op::ReturnVoid);
        (regs, ins, ops)
    };
    let notify_cls = "Lalr/Notify;".to_string();
    let clip_cls = "Lalr/Clip;".to_string();
    let (r, i, post_ops) = build(5, 2, "ALRNOTIFY ", &[3, 4], Some("|"), Some(0));
    let (r2, i2, copy_ops) = build(4, 1, "ALRCLIP ", &[3], None, Some(0));
    vec![
        ClassSpec {
            name: notify_cls.clone(),
            super_name: Some(obj.clone()),
            access: 0x1,
            methods: vec![MethodSpec {
                class: notify_cls,
                name: "post".into(),
                params: vec![string.clone(), string.clone()],
                ret: void.clone(),
                access: 0x9,
                virtual_: false,
                code: Some((r, i, post_ops)),
            }],
        },
        ClassSpec {
            name: clip_cls.clone(),
            super_name: Some(obj),
            access: 0x1,
            methods: vec![MethodSpec {
                class: clip_cls,
                name: "copy".into(),
                params: vec![string.clone()],
                ret: void,
                access: 0x9,
                virtual_: false,
                code: Some((r2, i2, copy_ops)),
            }],
        },
    ]
}

pub fn build_activity_launcher(activity_binary_name: &str) -> Vec<u8> {
    let act = format!("L{};", activity_binary_name.replace('.', "/"));
    let object = "Ljava/lang/Object;".to_string();
    let bundle = "Landroid/os/Bundle;".to_string();
    let void_proto = "V".to_string();
    let print_stream = "Ljava/io/PrintStream;".to_string();
    let string = "Ljava/lang/String;".to_string();
    let int = "I".to_string();

    let stub_activity = ClassSpec {
        name: "Landroid/app/Activity;".into(),
        super_name: Some(object.clone()),
        access: 0x1,
        methods: vec![
            MethodSpec {
                class: "Landroid/app/Activity;".into(),
                name: "<init>".into(),
                params: vec![],
                ret: void_proto.clone(),
                access: 0x10001,
                virtual_: false,
                code: Some((
                    1,
                    1,
                    vec![
                        Op::Invoke {
                            kind: 0x70,
                            args: vec![0],
                            class: "Ljava/lang/Object;".into(),
                            name: "<init>".into(),
                            params: vec![],
                            ret: "V".into(),
                        },
                        Op::ReturnVoid,
                    ],
                )),
            },
            MethodSpec {
                class: "Landroid/app/Activity;".into(),
                name: "onCreate".into(),
                params: vec![bundle.clone()],
                ret: void_proto.clone(),
                access: 0x1,
                virtual_: true,
                code: Some((2, 2, vec![Op::ReturnVoid])),
            },
        ],
    };
    let stub_bundle = ClassSpec {
        name: bundle.clone(),
        super_name: Some(object.clone()),
        access: 0x1,
        methods: vec![MethodSpec {
            class: bundle.clone(),
            name: "<init>".into(),
            params: vec![],
            ret: void_proto.clone(),
            access: 0x10001,
            virtual_: false,
            code: Some((
                    1,
                    1,
                    vec![
                        Op::Invoke {
                            kind: 0x70,
                            args: vec![0],
                            class: "Ljava/lang/Object;".into(),
                            name: "<init>".into(),
                            params: vec![],
                            ret: "V".into(),
                        },
                        Op::ReturnVoid,
                    ],
                )),
        }],
    };
    // android.util.Log.i(tag, msg) -> System.out.println(msg); return 0
    let stub_log = ClassSpec {
        name: "Landroid/util/Log;".into(),
        super_name: Some(object.clone()),
        access: 0x1,
        methods: vec![MethodSpec {
            class: "Landroid/util/Log;".into(),
            name: "i".into(),
            params: vec![string.clone(), string.clone()],
            ret: int.clone(),
            access: 0x9,
            virtual_: false,
            code: Some((
                4,
                2,
                vec![
                    Op::SGetObject {
                        dst: 0,
                        class: "Ljava/lang/System;".into(),
                        name: "out".into(),
                        ty: print_stream.clone(),
                    },
                    // static Log.i(tag, msg): parameters live in v2 (tag) and v3 (msg)
                    Op::Invoke {
                        kind: 0x6e,
                        args: vec![0, 3],
                        class: print_stream.clone(),
                        name: "println".into(),
                        params: vec![string.clone()],
                        ret: void_proto.clone(),
                    },
                    Op::Const4(0, 0),
                    Op::Return(0),
                ],
            )),
        }],
    };
    let launcher = ClassSpec {
        name: "LAlrLauncher;".into(),
        super_name: Some(object.clone()),
        access: 0x1,
        methods: vec![MethodSpec {
            class: "LAlrLauncher;".into(),
            name: "main".into(),
            params: vec!["[Ljava/lang/String;".into()],
            ret: void_proto.clone(),
            access: 0x9,
            virtual_: false,
            code: Some((
                5,
                1,
                vec![
                    Op::NewInstance(0, act.clone()),
                    Op::Invoke {
                        kind: 0x70,
                        args: vec![0],
                        class: act.clone(),
                        name: "<init>".into(),
                        params: vec![],
                        ret: void_proto.clone(),
                    },
                    Op::NewInstance(1, bundle.clone()),
                    Op::Invoke {
                        kind: 0x70,
                        args: vec![1],
                        class: bundle.clone(),
                        name: "<init>".into(),
                        params: vec![],
                        ret: void_proto.clone(),
                    },
                    Op::Invoke {
                        kind: 0x6e,
                        args: vec![0, 1],
                        class: act.clone(),
                        name: "onCreate".into(),
                        params: vec![bundle.clone()],
                        ret: void_proto.clone(),
                    },
                    Op::SGetObject {
                        dst: 1,
                        class: "Ljava/lang/System;".into(),
                        name: "out".into(),
                        ty: print_stream.clone(),
                    },
                    Op::ConstString(2, format!("alr: displayed {activity_binary_name}")),
                    Op::Invoke {
                        kind: 0x6e,
                        args: vec![1, 2],
                        class: print_stream.clone(),
                        name: "println".into(),
                        params: vec![string.clone()],
                        ret: void_proto.clone(),
                    },
                    Op::ReturnVoid,
                ],
            )),
        }],
    };
    let mut classes = vec![stub_activity, stub_bundle, stub_log, canvas_stub_class()];
    classes.extend(notify_clip_stub_classes());
    classes.push(launcher);
    build_dex(&classes)
}

/// Minimal DEX whose `PropInit.main` loads `libpropinit.so` (JNI_OnLoad boots the
/// Bionic property area in `/dev/__properties__` using the generated `property_info`).
pub fn build_propinit() -> Vec<u8> {
    let cls = "LPropInit;".to_string();
    let methods = vec![MethodSpec {
        class: cls.clone(),
        name: "main".into(),
        params: vec!["[Ljava/lang/String;".into()],
        ret: "V".into(),
        access: 0x0009,
        virtual_: false,
        code: Some((
            3,
            1,
            vec![
                Op::ConstString(1, "propinit".into()),
                Op::Invoke {
                    kind: 0x71,
                    args: vec![1],
                    class: "Ljava/lang/System;".into(),
                    name: "loadLibrary".into(),
                    params: vec!["Ljava/lang/String;".into()],
                    ret: "V".into(),
                },
                Op::ReturnVoid,
            ],
        )),
    }];
    build_dex(&[ClassSpec {
        name: cls,
        super_name: Some("Ljava/lang/Object;".into()),
        access: 0x0001,
        methods,
    }])
}

/// Minimal DEX whose `Probe.main` loads `libandroid_runtime.so` and calls the real
/// framework `android.util.Log.i` (requires `framework.jar` on BOOTCLASSPATH and
/// `app_process64` so `AndroidRuntime::startReg` has registered the JNI natives).
pub fn build_framework_probe() -> Vec<u8> {
    let cls = "LProbe;".to_string();
    let methods = vec![MethodSpec {
        class: cls.clone(),
        name: "main".into(),
        params: vec!["[Ljava/lang/String;".into()],
        ret: "V".into(),
        access: 0x0009,
        virtual_: false,
        code: Some((
            3,
            1,
            vec![
                Op::ConstString(1, "android_runtime".into()),
                Op::Invoke {
                    kind: 0x71,
                    args: vec![1],
                    class: "Ljava/lang/System;".into(),
                    name: "loadLibrary".into(),
                    params: vec!["Ljava/lang/String;".into()],
                    ret: "V".into(),
                },
                Op::ConstString(1, "ALRProbe".into()),
                Op::ConstString(2, "real framework.jar Log.i via libandroid_runtime JNI on Android 16 ART".into()),
                Op::Invoke {
                    kind: 0x71,
                    args: vec![1, 2],
                    class: "Landroid/util/Log;".into(),
                    name: "i".into(),
                    params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()],
                    ret: "I".into(),
                },
                // IPC round-trip to the real servicemanager: listServices() is a
                // binder transaction returning a String[] (non-null when it answered).
                Op::Invoke {
                    kind: 0x71,
                    args: vec![],
                    class: "Landroid/os/ServiceManager;".into(),
                    name: "listServices".into(),
                    params: vec![],
                    ret: "[Ljava/lang/String;".into(),
                },
                Op::MoveResultObj(1),
                Op::Invoke {
                    kind: 0x71,
                    args: vec![1],
                    class: "Ljava/lang/String;".into(),
                    name: "valueOf".into(),
                    params: vec!["Ljava/lang/Object;".into()],
                    ret: "Ljava/lang/String;".into(),
                },
                Op::MoveResultObj(1),
                Op::ConstString(2, "ALRSvc".into()),
                Op::Invoke {
                    kind: 0x71,
                    args: vec![2, 1],
                    class: "Landroid/util/Log;".into(),
                    name: "i".into(),
                    params: vec!["Ljava/lang/String;".into(), "Ljava/lang/String;".into()],
                    ret: "I".into(),
                },
                Op::ReturnVoid,
            ],
        )),
    }];
    build_dex(&[ClassSpec {
        name: cls,
        super_name: Some("Ljava/lang/Object;".into()),
        access: 0x0001,
        methods,
    }])
}

/// Minimal DEX whose `PropServ.main` loads `libpropserv.so` (property-service daemon).
pub fn build_propserv() -> Vec<u8> {
    let cls = "LPropServ;".to_string();
    let methods = vec![MethodSpec {
        class: cls.clone(),
        name: "main".into(),
        params: vec!["[Ljava/lang/String;".into()],
        ret: "V".into(),
        access: 0x0009,
        virtual_: false,
        code: Some((
            3,
            1,
            vec![
                Op::ConstString(1, "propserv".into()),
                Op::Invoke {
                    kind: 0x71,
                    args: vec![1],
                    class: "Ljava/lang/System;".into(),
                    name: "loadLibrary".into(),
                    params: vec!["Ljava/lang/String;".into()],
                    ret: "V".into(),
                },
                Op::ReturnVoid,
            ],
        )),
    }];
    build_dex(&[ClassSpec {
        name: cls,
        super_name: Some("Ljava/lang/Object;".into()),
        access: 0x0001,
        methods,
    }])
}
