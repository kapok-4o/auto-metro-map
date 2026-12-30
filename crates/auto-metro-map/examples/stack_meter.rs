use auto_metro_map::{lay_out_detailed, svg, Network, Options};
use std::{env, fs, time::Instant};
extern "C" {
    fn clock() -> std::os::raw::c_long;
}
fn checksum(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}
fn main() {
    for path in env::args().skip(1) {
        let net: Network = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let opts = Options::default();
        let wall = Instant::now();
        let t = unsafe { clock() };
        let result = lay_out_detailed(&net, &opts).unwrap();
        let elapsed = unsafe { clock() } - t;
        if path.starts_with("world/") {
            println!("{} {} {}", path, elapsed, wall.elapsed().as_micros());
        } else {
            for (style, opt) in [("classic", opts), ("transit", Options::transit())] {
                let run = lay_out_detailed(&net, &opt).unwrap();
                assert_eq!(run.report.hard_violations, 0);
                assert_eq!(run.report.labelled, run.report.stations);
                assert_eq!(serde_json::to_vec(&run.map.stations).unwrap(), serde_json::to_vec(&result.map.stations).unwrap());
                assert_eq!(serde_json::to_vec(&run.map.tracks).unwrap(), serde_json::to_vec(&result.map.tracks).unwrap());
                println!(
                    "{} {} {} {}",
                    path,
                    style,
                    checksum(&serde_json::to_vec(&run.map).unwrap()),
                    checksum(svg::render(&run.map, &svg::Theme::default()).as_bytes())
                );
            }
        }
    }
}
