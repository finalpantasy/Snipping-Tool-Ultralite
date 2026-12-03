//! Compare two images pixel for pixel (CI check for the capture backends).
//! Exits 0 when the sizes and every RGBA pixel match, 1 otherwise.
//!
//! Run with `cargo run --release --example png_compare -- a.png b.png`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [a, b] = args.as_slice() else {
        eprintln!("usage: png_compare A.png B.png");
        std::process::exit(2);
    };
    let a = image::open(a).expect("first image").into_rgba8();
    let b = image::open(b).expect("second image").into_rgba8();
    if a.dimensions() != b.dimensions() {
        println!("size differs: {:?} vs {:?}", a.dimensions(), b.dimensions());
        std::process::exit(1);
    }
    let differing = a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count();
    let (w, h) = a.dimensions();
    println!("{w}x{h}: {differing} differing pixels");
    std::process::exit(i32::from(differing != 0));
}
