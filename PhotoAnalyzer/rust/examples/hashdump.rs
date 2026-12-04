//! 调试用：打印若干图片的三种感知哈希，用于和 Python 的 imagehash 对拍。
use photo_analyzer::dedup::hash::{average_hash, difference_hash, perceptual_hash};

fn main() {
    for path in std::env::args().skip(1) {
        match image::open(&path) {
            Ok(img) => {
                println!("{}", path);
                println!("  phash: {}", perceptual_hash(&img).to_hex());
                println!("  ahash: {}", average_hash(&img).to_hex());
                println!("  dhash: {}", difference_hash(&img).to_hex());
            }
            Err(e) => println!("{}: 打开失败 {}", path, e),
        }
    }
}
