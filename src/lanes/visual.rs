use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{io::Cursor, path::Path};
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}
impl std::str::FromStr for Rect {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        let values = s
            .split(',')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()?;
        let [x, y, width, height] = values[..] else {
            anyhow::bail!("expected X,Y,WIDTH,HEIGHT")
        };
        ensure!(width > 0 && height > 0, "empty rectangle");
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
}
impl Rect {
    fn fits(self, w: u32, h: u32) -> bool {
        self.width > 0
            && self.height > 0
            && self.x.checked_add(self.width).is_some_and(|end| end <= w)
            && self.y.checked_add(self.height).is_some_and(|end| end <= h)
    }
}

fn ratio(s: &str) -> Result<f64> {
    let n = s.parse()?;
    ensure!((0.0..=1.0).contains(&n), "expected a fraction from 0 to 1");
    Ok(n)
}

#[derive(clap::Args, Default, serde::Serialize, serde::Deserialize)]
pub struct Options {
    /// Ignore per-channel differences up to this value.
    #[arg(long, default_value_t = 0)]
    tolerance: u8,
    /// Compare only this rectangle in original pixel coordinates.
    #[arg(long, value_name = "X,Y,WIDTH,HEIGHT")]
    region: Option<Rect>,
    /// Exclude a rectangle, repeatable up to 32 times.
    #[arg(long, value_name = "X,Y,WIDTH,HEIGHT")]
    ignore: Vec<Rect>,
    /// Compare only RGB channels.
    #[arg(long)]
    ignore_alpha: bool,
    /// Exit 1 if more than this many pixels changed.
    #[arg(long)]
    max_pixels: Option<u32>,
    /// Exit 1 if the changed fraction exceeds this value (0 to 1).
    #[arg(long,value_parser=ratio)]
    max_ratio: Option<f64>,
}

struct Image {
    width: u32,
    height: u32,
    channels: usize,
    data: Vec<u8>,
}
impl Image {
    fn row(&self, start: usize, end: usize) -> &[u8] {
        &self.data[start * self.channels..end * self.channels]
    }
}
fn pixels(data: &[u8], channels: usize) -> impl Iterator<Item = [u8; 4]> + '_ {
    data.chunks_exact(channels).map(|p| match p {
        [g] => [*g, *g, *g, 255],
        [g, a] => [*g, *g, *g, *a],
        [r, g, b] => [*r, *g, *b, 255],
        [r, g, b, a] => [*r, *g, *b, *a],
        _ => unreachable!(),
    })
}
fn decode(reader: impl std::io::BufRead + std::io::Seek) -> Result<Image> {
    let mut decoder = png::Decoder::new(reader);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let (w, h) = reader.info().size();
    ensure!(
        u64::from(w) * u64::from(h) <= 24_000_000,
        "image exceeds 24 MP"
    );
    let mut buf = vec![
        0;
        reader
            .output_buffer_size()
            .context("invalid PNG dimensions")?
    ];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    Ok(Image {
        width: info.width,
        height: info.height,
        channels: info.color_type.samples(),
        data: buf,
    })
}
fn read_png(path: &Path) -> Result<Image> {
    std::fs::File::open(path)
        .map(std::io::BufReader::new)
        .map_err(anyhow::Error::from)
        .and_then(decode)
        .with_context(|| format!("cannot decode PNG {}", path.display()))
}

pub(super) fn files(before: &Path, after: &Path, options: &Options) -> Result<Value> {
    compare(read_png(before)?, read_png(after)?, options)
}

pub(super) fn capture(path: &Path, current: &[u8], options: &Options) -> Result<Value> {
    compare(
        read_png(path)?,
        decode(Cursor::new(current)).context("invalid simulator PNG")?,
        options,
    )
}

// Compare packed rows without expanding grayscale or synthesizing alpha.
// Skip equal blocks on sparse changes, including partial final blocks.
fn packed<const STRIDE: usize, const USED: usize>(
    a: &[u8],
    b: &[u8],
    mut record: impl FnMut(usize, u8),
) {
    const BLOCK: usize = 64;
    for (block, (p, q)) in a
        .chunks(STRIDE * BLOCK)
        .zip(b.chunks(STRIDE * BLOCK))
        .enumerate()
    {
        if p == q {
            continue;
        }
        for (i, (l, r)) in p
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .zip(q.as_chunks::<STRIDE>().0)
            .enumerate()
        {
            let mut delta = 0;
            for c in 0..USED {
                delta = delta.max(l[c].abs_diff(r[c]));
            }
            record(block * BLOCK + i, delta);
        }
    }
}

fn compare(a: Image, b: Image, options: &Options) -> Result<Value> {
    let (w, h) = (a.width, a.height);
    ensure!(
        (w, h) == (b.width, b.height),
        "image dimensions differ: {w}x{h} vs {}x{}",
        b.width,
        b.height
    );
    let area = options.region.unwrap_or(Rect {
        x: 0,
        y: 0,
        width: w,
        height: h,
    });
    ensure!(options.ignore.len() <= 32, "at most 32 ignored rectangles");
    ensure!(
        area.fits(w, h) && options.ignore.iter().all(|r| r.fits(w, h)),
        "rectangle outside {w}x{h} image"
    );
    let (mut left, mut top, mut right, mut bottom, mut changed) = (w, h, 0, 0, 0u32);
    let mut compared = 0u32;
    let mut peak = 0;
    let mut sum = 0u64;
    let channels = if options.ignore_alpha { 3 } else { 4 };
    let mut ignored = options.ignore.clone();
    ignored.sort_unstable_by_key(|r| r.x);
    for y in area.y..area.y + area.height {
        let mut span = |from: u32, to: u32| {
            if from >= to {
                return;
            }
            compared += to - from;
            let start = (y * w + from) as usize;
            let end = (y * w + to) as usize;
            let row_a = a.row(start, end);
            let row_b = b.row(start, end);
            let mut record = |i: usize, delta: u8| {
                peak = peak.max(delta);
                sum += u64::from(delta);
                if delta > options.tolerance {
                    let x = from + i as u32;
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x);
                    bottom = bottom.max(y);
                    changed += 1;
                }
            };
            if a.channels == b.channels {
                if row_a == row_b {
                    return;
                }
                match (a.channels, options.ignore_alpha) {
                    (1, _) => packed::<1, 1>(row_a, row_b, record),
                    (2, true) => packed::<2, 1>(row_a, row_b, record),
                    (2, false) => packed::<2, 2>(row_a, row_b, record),
                    (3, _) => packed::<3, 3>(row_a, row_b, record),
                    (4, true) => packed::<4, 3>(row_a, row_b, record),
                    (4, false) => packed::<4, 4>(row_a, row_b, record),
                    _ => unreachable!(),
                }
            } else {
                for (i, (p, q)) in pixels(row_a, a.channels)
                    .zip(pixels(row_b, b.channels))
                    .enumerate()
                {
                    record(
                        i,
                        p.iter()
                            .zip(q)
                            .take(channels)
                            .map(|(a, b)| a.abs_diff(b))
                            .max()
                            .unwrap(),
                    );
                }
            }
        };
        // Walk the union of active masks in x order, comparing only visible spans.
        let end = area.x + area.width;
        let mut x = area.x;
        for r in &ignored {
            if r.x >= end || x >= end {
                break;
            }
            if y >= r.y && y < r.y + r.height {
                span(x, r.x);
                x = x.max(r.x + r.width);
            }
        }
        span(x, end);
    }
    ensure!(compared > 0, "no pixels left to compare");
    let bounds =
        (changed > 0).then(|| json!({"x":left,"y":top,"width":right-left+1,"height":bottom-top+1}));
    let ratio = changed as f64 / compared as f64;
    let passed = options.max_pixels.is_none_or(|n| changed <= n)
        && options.max_ratio.is_none_or(|n| ratio <= n);
    Ok(
        json!({"width":w,"height":h,"changedPixels":changed,"comparedPixels":compared,"ratio":ratio,"bounds":bounds,
    "maxDelta":peak,"meanDelta":sum as f64/compared as f64,"passed":passed}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn decode(bytes: &[u8]) -> Result<Image> {
        super::decode(Cursor::new(bytes))
    }
    fn compare(path: &Path, bytes: &[u8], tolerance: u8) -> Result<Value> {
        capture(
            path,
            bytes,
            &Options {
                tolerance,
                ..Default::default()
            },
        )
    }
    fn image(color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![];
        let mut enc = png::Encoder::new(&mut bytes, 2, 1);
        enc.set_color(color);
        enc.write_header().unwrap().write_image_data(data).unwrap();
        bytes
    }
    #[test]
    fn grayscale_alpha_stays_packed_until_comparison() {
        let img = decode(&image(png::ColorType::GrayscaleAlpha, &[1, 2, 3, 4])).unwrap();
        assert_eq!(img.data.len(), 4);
        assert_eq!(
            pixels(&img.data, img.channels).collect::<Vec<_>>(),
            [[1, 1, 1, 2], [3, 3, 3, 4]]
        );
    }
    #[test]
    fn tolerance_and_bounds_use_decoded_pixels() {
        let path = std::env::temp_dir().join(format!("{}.png", uuid::Uuid::new_v4()));
        fs::write(&path, image(png::ColorType::Grayscale, &[0, 1])).unwrap();
        let current = image(png::ColorType::Rgba, &[0, 0, 0, 255, 1, 1, 3, 255]);
        let result = compare(&path, &current, 1).unwrap();
        assert_eq!(result["changedPixels"], 1);
        assert_eq!(result["bounds"], json!({"x":1,"y":0,"width":1,"height":1}));
        assert_eq!(result["ratio"], 0.5);
        assert!(compare(&path, &current, 2).unwrap()["bounds"].is_null());
        assert!(compare(&path, b"not a PNG", 0).is_err());
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn packed_spans_match_pixel_reference() {
        let make = |channels: usize, edit: bool| {
            let mut data: Vec<u8> = (0..207 * 3 * channels).map(|i| (i % 251) as u8).collect();
            if edit {
                for pixel in [0, 1, 4, 68, 69, 130, 195, 203, 207, 410, 612] {
                    data[pixel * channels + channels - 1] ^= 127;
                    if pixel % 2 == 0 {
                        data[pixel * channels] ^= 65;
                    }
                }
            }
            Image {
                width: 207,
                height: 3,
                channels,
                data,
            }
        };
        for channels in 1..=4 {
            for ignore_alpha in [false, true] {
                let a = make(channels, false);
                let b = make(channels, true);
                let options = Options {
                    region: Some("1,0,203,3".parse().unwrap()),
                    ignore: ["180,1,26,1", "0,0,4,2", "2,0,3,1", "55,1,10,1", "56,1,4,1"]
                        .map(|s| s.parse().unwrap())
                        .to_vec(),
                    ignore_alpha,
                    tolerance: 70,
                    ..Default::default()
                };
                let mut deltas = Vec::new();
                let mut changed = Vec::new();
                for (i, (p, q)) in pixels(&a.data, channels)
                    .zip(pixels(&b.data, channels))
                    .enumerate()
                {
                    let (x, y) = ((i % 207) as u32, (i / 207) as u32);
                    if !(1..204).contains(&x)
                        || options.ignore.iter().any(|r| {
                            (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
                        })
                    {
                        continue;
                    }
                    let d = (0..if ignore_alpha { 3 } else { 4 })
                        .map(|j| p[j].abs_diff(q[j]))
                        .max()
                        .unwrap();
                    deltas.push(d);
                    if d > options.tolerance {
                        changed.push((x, y));
                    }
                }
                let result = super::compare(a, b, &options).unwrap();
                assert_eq!(result["comparedPixels"], deltas.len());
                assert_eq!(result["changedPixels"], changed.len());
                assert_eq!(result["maxDelta"], *deltas.iter().max().unwrap());
                assert_eq!(
                    result["meanDelta"],
                    deltas.iter().map(|v| f64::from(*v)).sum::<f64>() / deltas.len() as f64
                );
                if changed.is_empty() {
                    assert!(result["bounds"].is_null());
                } else {
                    let left = changed.iter().map(|v| v.0).min().unwrap();
                    let right = changed.iter().map(|v| v.0).max().unwrap();
                    assert_eq!(result["bounds"]["x"], left);
                    assert_eq!(result["bounds"]["width"], right - left + 1);
                }
            }
        }
    }
}
