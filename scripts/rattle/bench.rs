// Copy the original r-stats modules next to this file before compiling.
mod ansari;
pub mod splines;
mod stl;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rounds = args[2].parse::<usize>().unwrap();
    let mut checksum = 0u64;
    for pass in 0..rounds {
        let mut record = |value: f64| {
            let bits = value.to_bits();
            if rounds == 1 {
                println!("{}", bits);
            }
            checksum = checksum.rotate_left(7) ^ bits;
        };
        match args[1].as_str() {
            "ansari" => {
                record(ansari::pansari(194.0 + (pass % 13) as f64, 20, 20));
            }
            "splines" => {
                let mut x = Vec::with_capacity(1024);
                let mut y = Vec::with_capacity(1024);
                let mut u = Vec::with_capacity(16384);
                for i in 0..1024 {
                    x.push(i as f64);
                    y.push(((i * 37 + pass) % 101) as f64);
                }
                for i in 0..16384 {
                    u.push(((i * 7919) % 16384) as f64 / 16.0);
                }
                let (b, c, d) = splines::spline_coef(2, &x, &y);
                for value in splines::spline_eval(2, &u, &x, &y, &b, &c, &d) {
                    record(value);
                }
            }
            "stl" => {
                let mut y = Vec::with_capacity(2400);
                for i in 0..2400 {
                    y.push(
                        (i % 12) as f64 + i as f64 / 100.0 + ((i * 17 + pass) % 37) as f64 / 10.0,
                    );
                }
                let (weights, season, trend) = stl::stl(&y, 12, 11, 21, 13, 0, 1, 1, 1, 1, 1, 2, 1);
                for series in [weights, season, trend] {
                    for value in series {
                        record(value);
                    }
                }
            }
            "deflate" => {
                let mut input = Vec::with_capacity(65536);
                for i in 0..65536 {
                    input.push(((i * 31 + i / 257 + pass) % 251) as u8);
                }
                for byte in zlib::zlib_compress_level6(&input) {
                    record(byte as f64);
                }
            }
            _ => unreachable!(),
        }
    }
    println!("{}", checksum);
}
