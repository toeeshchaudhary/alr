//! Manually load an AArch64 ELF shared object with the default loader.
//! Usage: cargo run --offline --example try_load -- <path> [symbol ...]

use tachyon_bridge::elf::ElfLoader;
use tachyon_bridge::loader::Loader;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: try_load <path.so> [symbol ...]");
        std::process::exit(2);
    };
    let loader = ElfLoader::new();
    match loader.load(&path, 2, std::ptr::null_mut()) {
        Ok(h) => {
            println!("loaded {:?} handle={:?}", path, h);
            if let Some(tls) = loader.tls_info(h) {
                println!("tls: {:?}", tls);
            }
            let inits = loader.init_functions(h);
            println!("init functions: {} ({:?})", inits.len(), inits);
            for s in args {
                match loader.resolve(h, &s) {
                    Some(a) => println!("resolve {} = {:#x}", s, a),
                    None => println!("resolve {} = None", s),
                }
            }
            println!("loaded_count={}", loader.loaded_count());
            match loader.unload(h) {
                Ok(()) => println!("unloaded"),
                Err(e) => println!("unload error: {}", e),
            }
        }
        Err(e) => {
            eprintln!("load error: {}", e);
            std::process::exit(1);
        }
    }
}
