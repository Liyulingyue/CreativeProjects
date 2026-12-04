//! 感知哈希：pHash / aHash / dHash。
//!
//! 移植自 Python 侧 `src/dedup/image_hash.py`，算法对齐 `imagehash` 4.3.2：
//!
//! | 哈希 | 预处理 | 判定 |
//! |---|---|---|
//! | phash | 灰度 → 32×32 → 2D DCT-II → 取左上 8×8 | 逐位 `> median` |
//! | ahash | 灰度 → 8×8 | 逐位 `> mean` |
//! | dhash | 灰度 → 9×8 | `pixels[:,1:] > pixels[:,:-1]` |
//!
//! 三者都是 64 位，按行优先、MSB 在前编码成 16 位小写十六进制。
//!
//! 注意几个容易搞错的细节：
//! - pHash 取的 8×8 **包含 DC 项**（左上角那个系数），它远大于交流分量，
//!   所以必然固定占一位。
//! - 所有比较都是**严格大于**，等于算 0。
//! - median 是 64 个系数的中间两个的平均。

use image::imageops::FilterType;
use image::DynamicImage;

/// 64 位感知哈希（hash_size = 8）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHash(pub u64);

impl ImageHash {
    /// 行优先、MSB 在前的 16 位小写十六进制，与 `str(imagehash.ImageHash)` 一致。
    pub fn to_hex(self) -> String {
        format!("{:016x}", self.0)
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        u64::from_str_radix(s.trim(), 16).ok().map(ImageHash)
    }

    /// Hamming 距离（`count_nonzero(a != b)`）。
    pub fn distance(self, other: Self) -> u32 {
        (self.0 ^ other.0).count_ones()
    }
}

/// 把 8×8 的布尔矩阵编码成哈希。
///
/// `bits[r][c]` 对应第 `r * 8 + c` 位（行优先），且第 0 位是最高位 ——
/// 这样 `format!("{:016x}")` 才和 Python 的 `_binary_array_to_hex` 一致。
fn pack_bits(bits: &[[bool; 8]; 8]) -> ImageHash {
    let mut hash: u64 = 0;
    for (r, row) in bits.iter().enumerate() {
        for (c, &bit) in row.iter().enumerate() {
            if bit {
                let index = r * 8 + c;
                hash |= 1u64 << (63 - index);
            }
        }
    }
    ImageHash(hash)
}

/// 转灰度，对齐 Pillow 的 ITU-R 601-2 定点实现。
///
/// Pillow: `L = (R*19595 + G*38470 + B*7471 + 32768) >> 16`
///
/// 不用 `image` crate 的 `to_luma8()`，因为它用的是 Rec.709 系数，
/// 会让哈希和 Python 侧对不上。
fn to_pillow_luma(img: &DynamicImage) -> image::GrayImage {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let mut out = image::GrayImage::new(w, h);
    for (x, y, p) in rgb.enumerate_pixels() {
        let r = p[0] as u32;
        let g = p[1] as u32;
        let b = p[2] as u32;
        let l = (r * 19595 + g * 38470 + b * 7471 + 32768) >> 16;
        out.put_pixel(x, y, image::Luma([l.min(255) as u8]));
    }
    out
}

/// 缩放到指定尺寸（Lanczos3）。
fn resize_luma(gray: &image::GrayImage, w: u32, h: u32) -> image::GrayImage {
    image::imageops::resize(gray, w, h, FilterType::Lanczos3)
}

/// aHash：8×8 灰度，逐位与均值比较。
pub fn average_hash(img: &DynamicImage) -> ImageHash {
    let gray = to_pillow_luma(img);
    let small = resize_luma(&gray, 8, 8);

    let mut sum: u64 = 0;
    for p in small.pixels() {
        sum += p[0] as u64;
    }
    let mean = sum as f64 / 64.0;

    let mut bits = [[false; 8]; 8];
    for (x, y, p) in small.enumerate_pixels() {
        bits[y as usize][x as usize] = (p[0] as f64) > mean;
    }
    pack_bits(&bits)
}

/// dHash：9×8 灰度，比较水平相邻像素。
///
/// resize 成 (宽 9, 高 8)，所以数组形状是 (8 行, 9 列)，
/// 比较 `pixels[:, 1:] > pixels[:, :-1]` 得到 8×8。
pub fn difference_hash(img: &DynamicImage) -> ImageHash {
    let gray = to_pillow_luma(img);
    let small = resize_luma(&gray, 9, 8);

    let mut bits = [[false; 8]; 8];
    for y in 0..8u32 {
        for x in 0..8u32 {
            let left = small.get_pixel(x, y)[0];
            let right = small.get_pixel(x + 1, y)[0];
            bits[y as usize][x as usize] = right > left;
        }
    }
    pack_bits(&bits)
}

/// pHash：32×32 灰度 → 2D DCT-II → 取左上 8×8 → 逐位与中位数比较。
pub fn perceptual_hash(img: &DynamicImage) -> ImageHash {
    const N: usize = 32;
    const HASH_SIZE: usize = 8;

    let gray = to_pillow_luma(img);
    let small = resize_luma(&gray, N as u32, N as u32);

    // 2D DCT-II（未归一化）。先沿 axis=0（列方向）再沿 axis=1（行方向），
    // 与 `scipy.fftpack.dct(dct(pixels, axis=0), axis=1)` 一致。
    let mut data = vec![0f64; N * N];
    for (x, y, p) in small.enumerate_pixels() {
        data[y as usize * N + x as usize] = p[0] as f64;
    }
    let dct = dct2d(&data, N);

    // 取左上 8×8，含 DC 项
    let mut coeffs = Vec::with_capacity(HASH_SIZE * HASH_SIZE);
    for r in 0..HASH_SIZE {
        for c in 0..HASH_SIZE {
            coeffs.push(dct[r * N + c]);
        }
    }

    let median = median_of(&coeffs);
    let mut bits = [[false; 8]; 8];
    for (i, &v) in coeffs.iter().enumerate() {
        bits[i / HASH_SIZE][i % HASH_SIZE] = v > median;
    }
    pack_bits(&bits)
}

/// 偶数个元素的中位数：中间两个的平均（对齐 `numpy.median`）。
fn median_of(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

/// 二维 DCT-II（未归一化），可分离：先对列做 1D DCT，再对行做。
///
/// `y[k] = 2 * Σ x[n] * cos(π·k·(2n+1) / (2N))`
///
/// 全局缩放因子对结果没有影响（后面只做 `> median` 比较），
/// 但两个轴必须用同一套缩放，否则相对大小会变。
fn dct2d(data: &[f64], n: usize) -> Vec<f64> {
    // 预计算余弦表：cos(π·k·(2n+1) / (2N))
    let mut table = vec![0f64; n * n];
    for k in 0..n {
        for i in 0..n {
            table[k * n + i] =
                (std::f64::consts::PI * k as f64 * (2 * i + 1) as f64 / (2 * n) as f64).cos();
        }
    }

    // 沿 axis=0：固定列，对列方向做 1D DCT
    let mut tmp = vec![0f64; n * n];
    for col in 0..n {
        for k in 0..n {
            let mut sum = 0f64;
            for i in 0..n {
                sum += data[i * n + col] * table[k * n + i];
            }
            tmp[k * n + col] = 2.0 * sum;
        }
    }

    // 沿 axis=1：固定行，对行方向做 1D DCT
    let mut out = vec![0f64; n * n];
    for row in 0..n {
        for k in 0..n {
            let mut sum = 0f64;
            for i in 0..n {
                sum += tmp[row * n + i] * table[k * n + i];
            }
            out[row * n + k] = 2.0 * sum;
        }
    }
    out
}

/// 三个哈希的组合签名。
#[derive(Debug, Clone, Default)]
pub struct MultiHash {
    pub phash: Option<ImageHash>,
    pub ahash: Option<ImageHash>,
    pub dhash: Option<ImageHash>,
}

impl MultiHash {
    /// 计算全部三种哈希。
    pub fn compute(img: &DynamicImage) -> Self {
        Self {
            phash: Some(perceptual_hash(img)),
            ahash: Some(average_hash(img)),
            dhash: Some(difference_hash(img)),
        }
    }

    /// 从缓存的十六进制字符串还原。
    pub fn from_hex(phash: Option<&str>, ahash: Option<&str>, dhash: Option<&str>) -> Self {
        Self {
            phash: phash.and_then(ImageHash::from_hex),
            ahash: ahash.and_then(ImageHash::from_hex),
            dhash: dhash.and_then(ImageHash::from_hex),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.phash.is_none() && self.ahash.is_none() && self.dhash.is_none()
    }

    /// 相似判定：三种哈希中，Hamming 距离 `<= threshold` 的占比 >= 50%。
    ///
    /// 对齐 `image_hash.py:172-183` —— 默认三种都启用，所以要求至少 2/3 命中。
    pub fn is_similar(&self, other: &Self, threshold: u32) -> bool {
        let pairs = [
            (self.phash, other.phash),
            (self.ahash, other.ahash),
            (self.dhash, other.dhash),
        ];
        let total = pairs.iter().filter(|(a, b)| a.is_some() && b.is_some()).count();
        if total == 0 {
            return false;
        }
        let matched = pairs
            .iter()
            .filter(|(a, b)| match (a, b) {
                (Some(x), Some(y)) => x.distance(*y) <= threshold,
                _ => false,
            })
            .count();
        matched as f64 / total as f64 >= 0.5
    }

    /// 与另一组哈希的平均相似度（0.0~1.0），用于展示。
    pub fn similarity(&self, other: &Self) -> f64 {
        let pairs = [
            (self.phash, other.phash),
            (self.ahash, other.ahash),
            (self.dhash, other.dhash),
        ];
        let mut total = 0usize;
        let mut sum = 0f64;
        for (a, b) in pairs {
            if let (Some(x), Some(y)) = (a, b) {
                total += 1;
                sum += 1.0 - x.distance(y) as f64 / 64.0;
            }
        }
        if total == 0 {
            0.0
        } else {
            sum / total as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(color: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 64, image::Rgb(color)))
    }

    #[test]
    fn hex_roundtrip() {
        let h = ImageHash(0x0123_4567_89ab_cdef);
        assert_eq!(h.to_hex(), "0123456789abcdef");
        assert_eq!(ImageHash::from_hex("0123456789abcdef"), Some(h));
    }

    #[test]
    fn hamming_distance_counts_bits() {
        assert_eq!(ImageHash(0).distance(ImageHash(0)), 0);
        assert_eq!(ImageHash(0b1111).distance(ImageHash(0b0001)), 3);
        assert_eq!(ImageHash(u64::MAX).distance(ImageHash(0)), 64);
    }

    #[test]
    fn pack_bits_is_row_major_msb_first() {
        let mut bits = [[false; 8]; 8];
        bits[0][0] = true; // 第一行第一列 → 最高位
        assert_eq!(pack_bits(&bits).to_hex(), "8000000000000000");

        let mut bits2 = [[false; 8]; 8];
        bits2[7][7] = true; // 最后一行最后一列 → 最低位
        assert_eq!(pack_bits(&bits2).to_hex(), "0000000000000001");
    }

    #[test]
    fn solid_image_gives_uniform_hash() {
        // 纯色图所有像素相同：ahash 全部与均值相等，`>` 严格大于 → 全 0
        let img = solid([128, 128, 128]);
        assert_eq!(average_hash(&img).to_hex(), "0000000000000000");
    }

    #[test]
    fn median_of_even_count_averages_middle_two() {
        assert_eq!(median_of(&[1.0, 2.0, 3.0, 4.0]), 2.5);
        assert_eq!(median_of(&[1.0, 2.0, 3.0]), 2.0);
        assert_eq!(median_of(&[5.0]), 5.0);
    }

    #[test]
    fn dct_of_constant_is_dc_only() {
        // 常量信号只有 DC 分量非零，其余全为 0
        let data = vec![10.0; 4 * 4];
        let out = dct2d(&data, 4);
        assert!(out[0].abs() > 0.0, "DC 应非零");
        for (i, &v) in out.iter().enumerate().skip(1) {
            assert!(v.abs() < 1e-9, "第 {i} 项应为 0，实为 {v}");
        }
    }

    #[test]
    fn different_images_produce_different_hashes() {
        let a = solid([255, 0, 0]);
        let b = solid([0, 0, 255]);
        // 纯色图 ahash/dhash 都是全 0（无变化），但 phash 的 DC 项会因亮度不同而不同
        let pa = perceptual_hash(&a);
        let pb = perceptual_hash(&b);
        assert_ne!(pa, pb, "亮度不同的纯色图 pHash 应不同");
    }

    #[test]
    fn multihash_vote_needs_two_of_three() {
        let base = ImageHash(0);
        let close = ImageHash(0b11); // 距离 2
        let far = ImageHash(u64::MAX); // 距离 64

        let a = MultiHash {
            phash: Some(base),
            ahash: Some(base),
            dhash: Some(base),
        };
        // 只有 phash 命中 → 1/3 < 0.5 → 不相似
        let one_hit = MultiHash {
            phash: Some(close),
            ahash: Some(far),
            dhash: Some(far),
        };
        assert!(!a.is_similar(&one_hit, 5));

        // 两个命中 → 2/3 >= 0.5 → 相似
        let two_hits = MultiHash {
            phash: Some(close),
            ahash: Some(close),
            dhash: Some(far),
        };
        assert!(a.is_similar(&two_hits, 5));
    }

    #[test]
    fn similarity_is_one_for_identical_hashes() {
        let a = MultiHash {
            phash: Some(ImageHash(0xabc)),
            ahash: Some(ImageHash(0xdef)),
            dhash: Some(ImageHash(0x123)),
        };
        assert!((a.similarity(&a) - 1.0).abs() < 1e-9);
    }
}
