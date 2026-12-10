//! Profile-coloured versions of Claude's icon, for the Dock, the taskbar and launchers.
//!
//! Claude's icon is read from the user's own install at run time and recoloured on their
//! machine; no Claude artwork ships with this tool. If it can't be read, a plain badge in
//! the profile colour is drawn instead. Everything here is pure, so it's tested on any OS.

use std::path::Path;

use crate::error::{Error, Result};

/// A square-or-not RGBA8 image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// Largest edge used for generated icons.
pub const SIZE: u32 = 512;

/// Loads the largest image from a `.icns`, `.ico` or `.png` file. `None` if the file is
/// missing or holds no PNG-encoded image.
pub fn load(path: &Path) -> Option<Rgba> {
    let data = std::fs::read(path).ok()?;
    let png = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "icns" => largest_png_in_icns(&data)?,
        "ico" => largest_png_in_ico(&data)?,
        "png" => &data[..],
        _ => return None,
    };
    decode_png(png).ok()
}

const PNG_MAGIC: &[u8] = b"\x89PNG";

/// macOS icon files: `icns` + length, then entries of type (4 bytes) + length + data.
/// Modern entries (ic07 to ic14) hold PNG data.
pub fn largest_png_in_icns(data: &[u8]) -> Option<&[u8]> {
    if data.get(..4)? != b"icns" {
        return None;
    }
    let mut best: Option<&[u8]> = None;
    let mut i = 8;
    while i + 8 <= data.len() {
        let len = u32::from_be_bytes(data[i + 4..i + 8].try_into().ok()?) as usize;
        if len < 8 || i + len > data.len() {
            break;
        }
        let body = &data[i + 8..i + len];
        if body.starts_with(PNG_MAGIC) && best.is_none_or(|b| body.len() > b.len()) {
            best = Some(body);
        }
        i += len;
    }
    best
}

/// Windows icon files: a 6-byte header, then 16-byte entries pointing at BMP or PNG data.
pub fn largest_png_in_ico(data: &[u8]) -> Option<&[u8]> {
    if data.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let mut best: Option<&[u8]> = None;
    for n in 0..count {
        let e = data.get(6 + n * 16..6 + n * 16 + 16)?;
        let size = u32::from_le_bytes(e[8..12].try_into().ok()?) as usize;
        let off = u32::from_le_bytes(e[12..16].try_into().ok()?) as usize;
        let Some(body) = data.get(off..off.checked_add(size)?) else {
            continue;
        };
        if body.starts_with(PNG_MAGIC) && best.is_none_or(|b| body.len() > b.len()) {
            best = Some(body);
        }
    }
    best
}

pub fn decode_png(bytes: &[u8]) -> Result<Rgba> {
    let bad = |e: String| Error::Icon(e);
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|e| bad(e.to_string()))?;
    let mut buf = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| bad("too big".into()))?
    ];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| bad(e.to_string()))?;
    let src = &buf[..info.buffer_size()];
    let px = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => src
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => src
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => src.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err(bad("unexpanded palette".into())),
    };
    Ok(Rgba {
        w: info.width,
        h: info.height,
        px,
    })
}

pub fn encode_png(img: &Rgba) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w, img.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        // Writing to a Vec with a matching buffer can't fail.
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&img.px).expect("png data");
    }
    out
}

/// A Windows `.ico` holding each image as PNG (supported since Windows Vista).
pub fn encode_ico(images: &[Rgba]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = images.iter().map(encode_png).collect();
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (img, png) in images.iter().zip(&pngs) {
        // 0 means 256 in the one-byte size fields.
        out.push(if img.w >= 256 { 0 } else { img.w as u8 });
        out.push(if img.h >= 256 { 0 } else { img.h as u8 });
        out.extend_from_slice(&[0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += png.len();
    }
    for png in pngs {
        out.extend_from_slice(&png);
    }
    out
}

/// Scales a square-ish image so its longer edge is `size`, averaging the covered pixels.
pub fn resize(img: &Rgba, size: u32) -> Rgba {
    let (w, h) = (size, size);
    let sx = img.w as f32 / w as f32;
    let sy = img.h as f32 / h as f32;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let (y0, y1) = (
            (y as f32 * sy) as u32,
            (((y + 1) as f32 * sy).ceil() as u32).min(img.h),
        );
        for x in 0..w {
            let (x0, x1) = (
                (x as f32 * sx) as u32,
                (((x + 1) as f32 * sx).ceil() as u32).min(img.w),
            );
            // Premultiplied average so transparent pixels don't darken edges.
            let mut acc = [0f32; 4];
            let mut n = 0f32;
            for yy in y0..y1.max(y0 + 1) {
                for xx in x0..x1.max(x0 + 1) {
                    let i = ((yy * img.w + xx) * 4) as usize;
                    let a = img.px[i + 3] as f32 / 255.0;
                    acc[0] += img.px[i] as f32 * a;
                    acc[1] += img.px[i + 1] as f32 * a;
                    acc[2] += img.px[i + 2] as f32 * a;
                    acc[3] += a;
                    n += 1.0;
                }
            }
            let a = acc[3] / n;
            let c = |v: f32| {
                if acc[3] > 0.0 {
                    (v / acc[3]).round() as u8
                } else {
                    0
                }
            };
            px.extend_from_slice(&[c(acc[0]), c(acc[1]), c(acc[2]), (a * 255.0).round() as u8]);
        }
    }
    Rgba { w, h, px }
}

/// Gives the coloured parts of `img` the hue, saturation and brightness of `target`,
/// leaving white, grey and black parts (like the spark on Claude's icon) as they are.
pub fn recolour(img: &Rgba, target: (u8, u8, u8)) -> Rgba {
    let (th, ts, tl) = rgb_to_hsl(target);
    let (_, ss, sl) = dominant(img);
    let mut px = img.px.clone();
    for p in px.chunks_mut(4) {
        let (_, s, l) = rgb_to_hsl((p[0], p[1], p[2]));
        let weight = smoothstep(0.12, 0.3, s);
        if weight == 0.0 {
            continue;
        }
        let ns = if ss > 0.0 {
            (s * ts / ss).clamp(0.0, 1.0)
        } else {
            ts
        };
        let nl = (l + tl - sl).clamp(0.0, 1.0);
        let (r, g, b) = hsl_to_rgb((th, ns, nl));
        for (c, n) in p.iter_mut().zip([r, g, b]) {
            *c = (*c as f32 + (n as f32 - *c as f32) * weight).round() as u8;
        }
    }
    Rgba { px, ..img.clone() }
}

/// The average colour of the clearly coloured, mostly opaque pixels.
fn dominant(img: &Rgba) -> (f32, f32, f32) {
    let mut acc = [0f64; 3];
    let mut n = 0f64;
    for p in img.px.chunks(4) {
        if p[3] < 200 {
            continue;
        }
        let (_, s, _) = rgb_to_hsl((p[0], p[1], p[2]));
        if s > 0.3 {
            acc[0] += p[0] as f64;
            acc[1] += p[1] as f64;
            acc[2] += p[2] as f64;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return (0.0, 0.0, 0.5);
    }
    rgb_to_hsl(((acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8))
}

/// A rounded square in `color` with a white ring, used when Claude's icon can't be read.
pub fn badge(size: u32, color: (u8, u8, u8)) -> Rgba {
    let s = size as f32;
    let margin = s * 0.1;
    let radius = s * 0.18;
    let c = s / 2.0;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Distance outside a rounded rectangle (negative inside).
            let qx = (fx - c).abs() - (c - margin - radius);
            let qy = (fy - c).abs() - (c - margin - radius);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let alpha = (0.5 - outside).clamp(0.0, 1.0);
            let d = (fx - c).hypot(fy - c);
            let ring = ((s * 0.05) - (d - s * 0.2).abs() + 0.5).clamp(0.0, 1.0);
            let mix = |v: u8| (v as f32 + (255.0 - v as f32) * ring).round() as u8;
            px.extend_from_slice(&[
                mix(color.0),
                mix(color.1),
                mix(color.2),
                (alpha * 255.0) as u8,
            ]);
        }
    }
    Rgba {
        w: size,
        h: size,
        px,
    }
}

/// Claude's icon from `source` recoloured to `hex`, or a badge if it can't be read.
pub fn profile_icon(source: Option<&Path>, hex: &str) -> Rgba {
    let rgb = parse_hex(hex).unwrap_or((0x8b, 0x8f, 0x96));
    match source.and_then(load) {
        Some(img) => {
            let img = if img.w > SIZE || img.h > SIZE || img.w != img.h {
                resize(&img, SIZE)
            } else {
                img
            };
            recolour(&img, rgb)
        }
        None => badge(SIZE, rgb),
    }
}

/// A launcher's icon: Claude's icon in the profile colour, or as it is for a profile without
/// one. A plain badge if Claude's icon can't be read.
pub fn launcher_icon(source: Option<&Path>, hex: Option<&str>) -> Rgba {
    if let Some(hex) = hex {
        return profile_icon(source, hex);
    }
    match source.and_then(load) {
        Some(img) if img.w > SIZE || img.h > SIZE || img.w != img.h => resize(&img, SIZE),
        Some(img) => img,
        None => badge(SIZE, (0x8b, 0x8f, 0x96)),
    }
}

/// A macOS `.icns` holding PNGs at 128, 256 and 512 pixels (types ic07, ic08, ic09).
pub fn encode_icns(img: &Rgba) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, size) in [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512)] {
        let png = encode_png(&resize(img, size));
        body.extend_from_slice(kind);
        body.extend_from_slice(&(png.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(&png);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn parse_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let v = u32::from_str_radix(hex, 16).ok()?;
    (hex.len() == 6).then_some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn smoothstep(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rgb_to_hsl((r, g, b): (u8, u8, u8)) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s.clamp(0.0, 1.0), l)
}

fn hsl_to_rgb((h, s, l): (f32, f32, f32)) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h.rem_euclid(360.0) / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (f(r), f(g), f(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An orange square with a white centre, like Claude's icon in miniature.
    fn sample() -> Rgba {
        let mut px = Vec::new();
        for y in 0..8u32 {
            for x in 0..8u32 {
                let centre = (3..5).contains(&x) && (3..5).contains(&y);
                px.extend_from_slice(if centre {
                    &[255, 255, 255, 255]
                } else {
                    &[0xd9, 0x77, 0x57, 255]
                });
            }
        }
        Rgba { w: 8, h: 8, px }
    }

    fn at(img: &Rgba, x: u32, y: u32) -> &[u8] {
        let i = ((y * img.w + x) * 4) as usize;
        &img.px[i..i + 4]
    }

    #[test]
    fn recolour_changes_colour_and_keeps_white() {
        let blue = recolour(&sample(), (0x4a, 0x7b, 0xd0));
        assert_eq!(at(&blue, 3, 3), [255, 255, 255, 255]);
        let p = at(&blue, 0, 0);
        // Close to the target, allowing for rounding.
        for (got, want) in p.iter().zip([0x4a, 0x7b, 0xd0]) {
            assert!((*got as i32 - want).abs() <= 3, "{p:?}");
        }
        // Grey drops the saturation.
        let grey = recolour(&sample(), (0x8b, 0x8f, 0x96));
        let g = at(&grey, 0, 0);
        assert!(g[0].abs_diff(g[2]) < 16, "{g:?}");
    }

    #[test]
    fn png_and_ico_round_trip() {
        let img = sample();
        let png = encode_png(&img);
        assert_eq!(decode_png(&png).unwrap(), img);
        let small = resize(&img, 4);
        let ico = encode_ico(&[img.clone(), small.clone()]);
        // The largest entry is found again.
        assert_eq!(
            largest_png_in_ico(&ico).map(|p| decode_png(p).unwrap()),
            Some(img)
        );
        assert_eq!(small.w, 4);
    }

    #[test]
    fn finds_the_largest_png_in_icns() {
        let small = encode_png(&resize(&sample(), 4));
        let big = encode_png(&sample());
        let mut icns = b"icns\0\0\0\0".to_vec();
        for (t, body) in [(b"ic07", &small), (b"ic10", &big)] {
            icns.extend_from_slice(t);
            icns.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
            icns.extend_from_slice(body);
        }
        icns.extend_from_slice(b"ic04\0\0\0\x0cARGB");
        let len = icns.len() as u32;
        icns[4..8].copy_from_slice(&len.to_be_bytes());
        assert_eq!(largest_png_in_icns(&icns), Some(&big[..]));
        assert_eq!(largest_png_in_icns(b"nope"), None);
    }

    #[test]
    fn badge_is_coloured_and_round_cornered() {
        let b = badge(64, (0x4c, 0xaf, 0x68));
        assert_eq!(at(&b, 0, 0)[3], 0);
        assert_eq!(&at(&b, 10, 32)[..3], [0x4c, 0xaf, 0x68]);
        assert_eq!(at(&b, 32, 32)[3], 255);
        assert_eq!(profile_icon(None, "4caf68").w, SIZE);
    }

    #[test]
    fn icns_holds_three_pngs_of_the_right_sizes() {
        let icns = encode_icns(&sample());
        assert_eq!(&icns[..4], b"icns");
        assert_eq!(
            u32::from_be_bytes(icns[4..8].try_into().unwrap()) as usize,
            icns.len()
        );
        let biggest = decode_png(largest_png_in_icns(&icns).unwrap()).unwrap();
        assert_eq!((biggest.w, biggest.h), (512, 512));
        assert_eq!(launcher_icon(None, None).w, SIZE);
    }
}
