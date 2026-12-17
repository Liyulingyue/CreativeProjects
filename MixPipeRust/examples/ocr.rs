//! OCR e2e：文本检测 → 裁剪文本行 → 文本识别。
//!
//! 用法：cargo run --release --example ocr -- <图片路径>
use mixpipe::{OcrDet, OcrRec, PretrainedModel};

fn main() -> anyhow::Result<()> {
    println!("=== MixPipeRust: OCR (检测 + 识别) ===\n");

    let img_path = std::env::args().nth(1).expect("用法: cargo run --example ocr -- <图片路径>");
    let img = image::open(&img_path)?.to_rgb8();
    let (w, h) = img.dimensions();
    let pixels = img.as_raw().to_vec();
    println!("图像尺寸: {}x{}\n", w, h);

    println!("加载文本检测模型 (PP-OCRv5 mobile det)...");
    let det = OcrDet::from_pretrained(PretrainedModel::OcrDet)?;
    let dets = det.infer(&pixels, w, h)?;
    println!("检测到 {} 个文本区域\n", dets.len());

    println!("加载文本识别模型 (PP-OCRv5 mobile rec)...");
    let rec = OcrRec::from_pretrained(PretrainedModel::OcrRec)?;

    let mut idx = 0;
    for d in &dets {
        let [x1, y1, x2, y2] = d.bbox;
        let x1 = x1.max(0.0) as u32;
        let y1 = y1.max(0.0) as u32;
        let x2 = (x2.min(w as f32)) as u32;
        let y2 = (y2.min(h as f32)) as u32;
        if x2 <= x1 || y2 <= y1 {
            continue;
        }
        // 手动裁剪文本行区域
        let cw = x2 - x1;
        let ch = y2 - y1;
        let mut cpixels = Vec::with_capacity((cw * ch * 3) as usize);
        for y in y1..y2 {
            for x in x1..x2 {
                let idx = ((y * w + x) * 3) as usize;
                cpixels.push(pixels[idx]);
                cpixels.push(pixels[idx + 1]);
                cpixels.push(pixels[idx + 2]);
            }
        }
        let text = rec.infer(&cpixels, cw, ch)?;
        println!("  [{}] bbox=[{:.0},{:.0},{:.0},{:.0}] score={:.3} 文本=\"{}\"",
            idx, d.bbox[0], d.bbox[1], d.bbox[2], d.bbox[3], d.score, text);
        idx += 1;
    }
    println!("\nOCR 完成。");
    Ok(())
}
