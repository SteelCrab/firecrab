use super::image::Picture;

pub(super) fn encode(picture: Picture, cell: (u16, u16)) -> String {
    let (cols, rows) = picture.cells();
    let width = usize::from(cols * cell.0);
    let height = usize::from(rows * cell.1) / 6 * 6;
    let (w, h, palette, pixels) = picture.raster();
    let mut out = format!("\x1bP0;1;0q\"1;1;{width};{height}");
    for (i, rgb) in palette.iter().enumerate() {
        let [r, g, b] = rgb.map(|n| (u16::from(n) * 100 + 127) / 255);
        out.push_str(&format!("#{i};2;{r};{g};{b}"));
    }

    // Keep the source proportions and center it inside complete bands of six pixels.
    let dw = width.min(height * w / h);
    let dh = height.min(width * h / w);
    let (left, top) = ((width - dw) / 2, (height - dh) / 2);
    let mut colors = vec![vec![0u8; width]; palette.len()];
    for band in (0..height).step_by(6) {
        if band != 0 {
            out.push('-');
        }
        for dy in 0..6 {
            let y = band + dy;
            if !(top..top + dh).contains(&y) {
                continue;
            }
            let row = (2 * (y - top) + 1) * h / (2 * dh) * w;
            for x in 0..dw {
                let ink = pixels[row + (2 * x + 1) * w / (2 * dw)];
                if ink > 0 {
                    colors[ink as usize - 1][left + x] |= 1 << dy;
                }
            }
        }
        for (i, bits) in colors.iter_mut().enumerate() {
            if let Some(end) = bits.iter().rposition(|&b| b != 0) {
                out.push_str(&format!("$#{i}"));
                runs(&mut out, &bits[..=end]);
                bits.fill(0);
            }
        }
    }
    out.push_str("\x1b\\");
    out
}

fn runs(out: &mut String, bits: &[u8]) {
    for run in bits.chunk_by(|a, b| a == b) {
        let dot = char::from(b'?' + run[0]);
        if run.len() > 3 {
            out.push_str(&format!("!{}{dot}", run.len()));
        } else {
            out.extend(std::iter::repeat_n(dot, run.len()));
        }
    }
}
