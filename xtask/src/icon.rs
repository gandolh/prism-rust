//! `cargo xtask icon`: draws the app's icon, a play sign on a rust-coloured tile. The two files are
//! committed, so this runs only when the drawing changes.

use std::fs;

use anyhow::Context;

const PICTURE: &str = "prism-rust.png";
const ICON: &str = "prism-rust.ico";
/// Windows shows the first three in lists and on the taskbar, and the last one on the desktop.
const SIZES: [u32; 4] = [16, 32, 48, 256];

const TILE: [f64; 3] = [168.0, 70.0, 36.0];
const SIGN: [f64; 3] = [255.0, 244.0, 230.0];
/// Points a pixel's side is cut into, for smooth edges.
const FINE: u32 = 8;

/// Writes both files into the app's `assets/`.
pub fn write() -> anyhow::Result<()> {
    let assets = crate::root()?.join("crates/app/assets");
    let save = |name: &str, bytes: Vec<u8>| {
        let file = assets.join(name);
        fs::write(&file, bytes).with_context(|| file.display().to_string())
    };
    save(PICTURE, picture(256)?)?;
    save(ICON, icon(&SIZES)?)
}

/// Windows' own format around one PNG for each size.
fn icon(sizes: &[u32]) -> anyhow::Result<Vec<u8>> {
    let pictures = sizes.iter().map(|size| Ok((*size, picture(*size)?)));
    let pictures: Vec<(u32, Vec<u8>)> = pictures.collect::<anyhow::Result<_>>()?;
    let mut file = Vec::new();
    // Reserved, the type (1 is an icon), and how many pictures follow.
    for number in [0, 1, u16::try_from(pictures.len())?] {
        file.extend(number.to_le_bytes());
    }
    let mut offset = 6 + 16 * u32::try_from(pictures.len())?;
    for (size, png) in &pictures {
        // One byte a side: 0 stands for 256.
        let side = u8::try_from(size % 256)?;
        let length = u32::try_from(png.len())?;
        // Width, height, no palette, reserved; one plane of 32 bits; where the picture is.
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend(length.to_le_bytes());
        file.extend(offset.to_le_bytes());
        offset += length;
    }
    file.extend(pictures.into_iter().flat_map(|(_, png)| png));
    Ok(file)
}

fn picture(size: u32) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels(size))?;
    writer.finish()?;
    Ok(bytes)
}

fn pixels(size: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for row in 0..size {
        for column in 0..size {
            pixels.extend(pixel(size, column, row));
        }
    }
    pixels
}

fn pixel(size: u32, column: u32, row: u32) -> [u8; 4] {
    let (mut on_tile, mut on_sign) = (0.0, 0.0);
    for fine_row in 0..FINE {
        for fine_column in 0..FINE {
            // From 0 to 1 across the icon, in the middle of each point.
            let place = |pixel: u32, fine: u32| {
                (f64::from(pixel) + (f64::from(fine) + 0.5) / f64::from(FINE)) / f64::from(size)
            };
            let (x, y) = (place(column, fine_column), place(row, fine_row));
            if is_tile(x, y) {
                on_tile += 1.0;
                if is_sign(x, y) {
                    on_sign += 1.0;
                }
            }
        }
    }
    if on_tile == 0.0 {
        return [0; 4];
    }
    let share = on_sign / on_tile;
    let mix = |at: usize| (TILE[at] + (SIGN[at] - TILE[at]) * share).round() as u8;
    let alpha = 255.0 * on_tile / f64::from(FINE * FINE);
    [mix(0), mix(1), mix(2), alpha.round() as u8]
}

/// A square with round corners.
fn is_tile(x: f64, y: f64) -> bool {
    const EDGE: f64 = 0.03;
    const ROUND: f64 = 0.2;
    let beyond = |at: f64| ((at - 0.5).abs() - (0.5 - EDGE - ROUND)).max(0.0);
    beyond(x).hypot(beyond(y)) <= ROUND
}

/// A triangle that points right, a little right of the middle, where it looks centred.
fn is_sign(x: f64, y: f64) -> bool {
    const LEFT: f64 = 0.34;
    const RIGHT: f64 = 0.76;
    const HALF: f64 = 0.25;
    let along = (x - LEFT) / (RIGHT - LEFT);
    (0.0..=1.0).contains(&along) && (y - 0.5).abs() <= HALF * (1.0 - along)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows shows a blank page for an icon whose table is off by a byte.
    #[test]
    fn the_icon_leads_to_a_picture_of_each_size() {
        let file = icon(&SIZES).unwrap();
        assert_eq!(file[..6], [0, 0, 1, 0, 4, 0]);
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let mut end = 6 + 4 * 16;
        for (at, (side, width)) in [(16, 16), (32, 32), (48, 48), (0, 256)].iter().enumerate() {
            let entry = 6 + at * 16;
            assert_eq!(file[entry..entry + 2], [*side, *side]);
            let (length, start) = (number(entry + 8), number(entry + 12));
            assert_eq!(start, end);
            end = start + length;
            let decoder = png::Decoder::new(std::io::Cursor::new(&file[start..end]));
            let reader = decoder.read_info().unwrap();
            assert_eq!(reader.info().size(), (*width, *width));
        }
        assert_eq!(end, file.len());
    }
}
