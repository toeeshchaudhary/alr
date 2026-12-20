use std::io::BufRead;
fn main() {
    for l in std::io::stdin().lock().lines() {
        let w = u32::from_str_radix(l.unwrap().trim(), 16).unwrap();
        let i = tachyon_a64::decode(w);
        println!("{:08x} {} {}", w, if i.is_undefined() { "undef" } else { "defined" }, i);
    }
}
