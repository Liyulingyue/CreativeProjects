//! 调试用：打印 EXIF 特征，用于和 Python 的 PIL._getexif() 对拍。
use photo_analyzer::dedup::exif;

fn main() {
    for path in std::env::args().skip(1) {
        println!("{}", path);
        match exif::extract(std::path::Path::new(&path)) {
            Some(f) => {
                println!("  datetime: {:?}", f.datetime);
                println!("  make:     {:?}", f.camera_make);
                println!("  model:    {:?}", f.camera_model);
            }
            None => println!("  (读不到 EXIF)"),
        }
    }
}
