use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, io::Cursor, path::Path};

struct Image {
    width: u32,
    height: u32,
    channels: usize,
    data: Vec<u8>,
}
impl Image {
    fn pixels(&self) -> impl Iterator<Item = [u8; 4]> + '_ {
        self.data.chunks_exact(self.channels).map(|p| match p {
            [g] => [*g, *g, *g, 255],
            [g, a] => [*g, *g, *g, *a],
            [r, g, b] => [*r, *g, *b, 255],
            [r, g, b, a] => [*r, *g, *b, *a],
            _ => unreachable!(),
        })
    }
}
fn decode(bytes: &[u8]) -> Result<Image> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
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
pub(super) fn compare(path: &Path, current: &[u8], tolerance: u8) -> Result<Value> {
    let a = decode(&fs::read(path)?)?;
    let (w, h) = (a.width, a.height);
    let b = decode(current)?;
    let (cw, ch) = (b.width, b.height);
    ensure!((w, h) == (cw, ch), "image dimensions differ");
    let (mut left, mut top, mut right, mut bottom, mut changed) = (w, h, 0, 0, 0u32);
    for (i, (a, b)) in a.pixels().zip(b.pixels()).enumerate() {
        if a.iter().zip(b).any(|(v, u)| v.abs_diff(u) > tolerance) {
            let (x, y) = (i as u32 % w, i as u32 / w);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
            changed += 1;
        }
    }
    let bounds =
        (changed > 0).then(|| json!({"x":left,"y":top,"width":right-left+1,"height":bottom-top+1}));
    Ok(
        json!({"width":w,"height":h,"changedPixels":changed,"ratio":changed as f64/(w*h) as f64,"bounds":bounds}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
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
            img.pixels().collect::<Vec<_>>(),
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
}
