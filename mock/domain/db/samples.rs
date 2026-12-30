#[cfg(test)]
use std::cell::RefCell;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::OnceLock;

use anyhow::Result;

#[cfg(test)]
use super::Db;

const SAMPLE_FILES: &[&str] = &[
    "selector/src/main.rs",
    "selector/src/ui.rs",
    "selector/README.md",
    "selector/Cargo.toml",
    "docs/design.md",
    "docs/meeting.txt",
    "photos/cat.png",
    "photos/sea.jpg",
    "photos/panorama.jpg",
    "photos/tower.jpg",
];
pub(super) const SAMPLE_TAGS: &[(&str, &str)] = &[
    ("parentdir:*files/selector*", "project:selector"),
    ("name:main.rs", "status:todo"),
    ("name:README.md | name:design.md", "status:done"),
    ("extension:png | extension:jpg", "album:holiday"),
];
const SAMPLE_NOTES: usize = 120;

static NEXT_ROOT: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(super) type SharedSampleSlot =
    std::mem::ManuallyDrop<RefCell<Option<Rc<Db>>>>;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in bytes {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn cat_pixel(x: u32, y: u32) -> [u8; 3] {
    let (dx, dy) = (x as i32 - 64, y as i32 - 54);
    let ear_l =
        (34..=50).contains(&x) && y >= 18 && (y as i32) >= 42 - (x as i32 - 34);
    let ear_r =
        (78..=94).contains(&x) && y >= 18 && (y as i32) >= 42 - (94 - x as i32);
    let in_head = dx * dx + dy * dy <= 28 * 28;
    let eye_l = (x as i32 - 53).pow(2) + (y as i32 - 50).pow(2) <= 9;
    let eye_r = (x as i32 - 75).pow(2) + (y as i32 - 50).pow(2) <= 9;
    let nose = (x as i32 - 64).abs() <= 3 && (58..=61).contains(&y);
    if eye_l || eye_r {
        return [40, 35, 45];
    }
    if nose {
        return [230, 120, 140];
    }
    if in_head || ear_l || ear_r {
        return [235, 165, 95];
    }
    [244, 238, 224]
}

fn sample_cat_png() -> Vec<u8> {
    let (w, h) = (128_u32, 96_u32);
    let mut raw = Vec::with_capacity((h * (1 + w * 3)) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend_from_slice(&cat_pixel(x, y));
        }
    }
    let mut zlib = Vec::with_capacity(raw.len() + 11);
    zlib.extend_from_slice(&[0x78, 0x01, 0x01]);
    let len = raw.len() as u16;
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

struct JpegBits {
    out: Vec<u8>,
    acc: u32,
    bits: u8,
}

impl JpegBits {
    fn write_bits(&mut self, value: u32, count: u8) {
        self.acc = (self.acc << count) | (value & ((1_u32 << count) - 1));
        self.bits += count;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = ((self.acc >> self.bits) & 0xFF) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0x00);
            }
        }
    }

    fn write_dc(&mut self, diff: i32) {
        if diff == 0 {
            return self.write_bits(0, 1);
        }
        let cat = (diff.unsigned_abs().ilog2() + 1) as u8;
        for _ in 0..cat {
            self.write_bits(1, 1);
        }
        self.write_bits(0, 1);
        let mant = if diff > 0 {
            diff as u32
        } else {
            (diff + (1 << cat) - 1) as u32
        };
        self.write_bits(mant, cat);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.write_bits((1_u32 << pad) - 1, pad);
        }
        self.out
    }
}

fn sea_block_rgb(bx: u32, by: u32) -> [f64; 3] {
    if by < 6 {
        let sun = (bx as i32 - 12).pow(2) + (by as i32 - 2).pow(2) <= 2;
        if sun {
            return [255.0, 215.0, 95.0];
        }
        return [110.0, 185.0, 240.0];
    }
    if (bx + by).is_multiple_of(3) {
        return [55.0, 145.0, 210.0];
    }
    [25.0, 95.0, 175.0]
}

fn rgb_to_ycbcr_q8(rgb: [f64; 3]) -> [i32; 3] {
    let [r, g, b] = rgb;
    let y = (0.299 * r + 0.587 * g + 0.114 * b).round() as i32 - 128;
    let cb = (-0.1687 * r - 0.3313 * g + 0.5 * b).round() as i32;
    let cr = (0.5 * r - 0.4187 * g - 0.0813 * b).round() as i32;
    [y.clamp(-128, 127), cb.clamp(-128, 127), cr.clamp(-128, 127)]
}

fn push_dht(out: &mut Vec<u8>, info: u8, counts: &[u8; 16], vals: &[u8]) {
    let len = (2 + 1 + 16 + vals.len()) as u16;
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push(info);
    out.extend_from_slice(counts);
    out.extend_from_slice(vals);
}

fn panorama_block_rgb(bx: u32, by: u32) -> [f64; 3] {
    if by < 78 {
        let ridge = 76 - ((bx as i32 - 250).abs() / 8);
        if (by as i32) >= ridge {
            return [72.0, 96.0, 128.0];
        }
        let glow = (bx as f64 / 500.0) * 65.0;
        return [125.0 + glow, 175.0, 238.0];
    }
    if (bx + by).is_multiple_of(4) {
        return [42.0, 130.0, 185.0];
    }
    [28.0, 92.0, 152.0]
}

fn tower_block_rgb(bx: u32, by: u32) -> [f64; 3] {
    let half_w = ((by as i32) / 38).clamp(2, 34);
    let in_spire = by >= 55 && (bx as i32 - 75).abs() <= half_w;
    if in_spire {
        if (bx + by).is_multiple_of(5) {
            return [238.0, 210.0, 140.0];
        }
        return [185.0, 95.0, 82.0];
    }
    let sky = (by as f64 / 500.0) * 70.0;
    [90.0 + sky, 145.0, 220.0 - sky * 0.5]
}

fn encode_sample_jpg(
    w: u16,
    h: u16,
    block_rgb: impl Fn(u32, u32) -> [f64; 3],
) -> Vec<u8> {
    let mut jpg = Vec::new();
    jpg.extend_from_slice(&[
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01,
        0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
    ]);
    jpg.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    jpg.extend_from_slice(&[8_u8; 64]);
    let [hb0, hb1] = h.to_be_bytes();
    let [wb0, wb1] = w.to_be_bytes();
    jpg.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x11, 0x08, hb0, hb1, wb0, wb1, 0x03, 0x01, 0x11,
        0x00, 0x02, 0x11, 0x00, 0x03, 0x11, 0x00,
    ]);
    push_dht(
        &mut jpg,
        0x00,
        &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    );
    push_dht(
        &mut jpg,
        0x10,
        &[1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[0x00, 0x01],
    );
    jpg.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x00,
        0x3F, 0x00,
    ]);
    let mut bits = JpegBits {
        out: jpg,
        acc: 0,
        bits: 0,
    };
    let mut prev = [0_i32; 3];
    for by in 0..(h as u32 / 8) {
        for bx in 0..(w as u32 / 8) {
            let ycc = rgb_to_ycbcr_q8(block_rgb(bx, by));
            for c in 0..3 {
                bits.write_dc(ycc[c] - prev[c]);
                prev[c] = ycc[c];
                bits.write_bits(0, 1);
            }
        }
    }
    let mut out = bits.finish();
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn sample_sea_jpg() -> Vec<u8> {
    encode_sample_jpg(128, 96, sea_block_rgb)
}

fn sample_panorama_jpg() -> Vec<u8> {
    encode_sample_jpg(4000, 1200, panorama_block_rgb)
}

fn sample_tower_jpg() -> Vec<u8> {
    encode_sample_jpg(1200, 4000, tower_block_rgb)
}

fn sample_text_body(name: &str) -> String {
    match name {
        "selector/README.md" => [
            "# TTFM Selector",
            "",
            "Typed Tag File Manager (TTFM) の GUI クライアントモックです。",
            "",
            "## 主な機能",
            "- TTQL によるタグ検索とブロック編集",
            "- 左ペイン: ホーム / ピン留め / お気に入り / クエリ履歴",
            "- 中央ペイン: アイテム一覧とフォーカスカードプレビュー",
            "- 下ペイン: 仮置きステージとスタック操作",
            "- 右ペイン: タグ・Type ライブラリとインスペクタ",
            "",
            "## プレビュー",
            "画像・テキスト・Note・ディレクトリの確認に対応しています。",
        ]
        .join("\n"),
        "selector/src/main.rs" => [
            "mod app;",
            "mod ui;",
            "",
            "fn main() {",
            "    println!(\"TTFM Selector starting...\");",
            "    app::run();",
            "}",
        ]
        .join("\n"),
        "selector/src/ui.rs" => [
            "pub struct Theme {",
            "    pub accent: &'static str,",
            "    pub compact: bool,",
            "}",
            "",
            "impl Default for Theme {",
            "    fn default() -> Self {",
            "        Self { accent: \"#3584e4\", compact: false }",
            "    }",
            "}",
        ]
        .join("\n"),
        "selector/Cargo.toml" => [
            "[package]",
            "name = \"selector\"",
            "version = \"0.0.1\"",
            "edition = \"2021\"",
        ]
        .join("\n"),
        "docs/design.md" => [
            "# Focus Card Preview Design",
            "",
            "1. 単体アイテムのフォーカス時にプレビューを表示する",
            "2. 画像・テキスト・Note・ディレクトリをサポートする",
            "3. 小 / 中 / 大 の 3 段階サイズを種別毎に永続化する",
            "4. 大プレビューではビューワー操作を提供する",
        ]
        .join("\n"),
        "docs/meeting.txt" => [
            "議事録メモ (2026-12-04)",
            "- フォーカスカードのプレビュー仕様を確認",
            "- 左右キーでの前後アイテムめくりを追加",
            "- 行番号表示と画像ズーム・パンに対応",
        ]
        .join("\n"),
        other => {
            if let Some(stem) = other
                .strip_prefix("notes/note_")
                .and_then(|s| s.strip_suffix(".txt"))
            {
                return format!("note {stem}\nsample text");
            }
            format!("{other}\n\nSample item preview line 1.\nLine 2.\n")
        }
    }
}

pub(crate) fn sample_file_bytes(name: &str) -> Vec<u8> {
    if name.ends_with(".png") {
        return sample_cat_png();
    }
    match name {
        "photos/panorama.jpg" => sample_panorama_jpg(),
        "photos/tower.jpg" => sample_tower_jpg(),
        _ if name.ends_with(".jpg") => sample_sea_jpg(),
        _ => sample_text_body(name).into_bytes(),
    }
}

pub(super) fn write_samples(files: &Path) -> Result<()> {
    let notes = (0..SAMPLE_NOTES).map(|n| format!("notes/note_{n:03}.txt"));
    let names = SAMPLE_FILES.iter().map(|name| name.to_string());
    for name in names.chain(notes) {
        let path = files.join(&name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, sample_file_bytes(&name))?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let dst_path = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else {
            std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn sample_template_root() -> &'static Path {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let name = format!("selector-mock-tpl-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root)
                .expect("sample template dir must be creatable");
            let root = root
                .canonicalize()
                .expect("sample template must canonicalize");
            let _db = Db::build_sample_root(&root, None)
                .expect("sample template db must build");
            root
        })
        .as_path()
}

pub(super) fn create_temp_root() -> Result<PathBuf> {
    let serial = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let name = format!("selector-mock-{}-{stamp}-{serial}", std::process::id());
    let root = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&root)?;
    Ok(root.canonicalize()?)
}
