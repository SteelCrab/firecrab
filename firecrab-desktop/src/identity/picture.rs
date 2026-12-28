use super::*;
use crate::words::Text;
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const SIDE: u32 = 256;
const INVALID: Text = "icon.invalid";

pub struct Picture {
    pub(super) hash: String,
    pub(super) bytes: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.hash)
    }
}
impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}
impl Eq for Picture {}
impl std::hash::Hash for Picture {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.hash.hash(state)
    }
}

fn read(path: &Path) -> Result<Vec<u8>, Text> {
    if !path.metadata().is_ok_and(|m| m.is_file()) {
        return Err(INVALID);
    }
    let file = fs::File::open(path).map_err(|_| INVALID)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() > MAX_BYTES {
        return Err("icon.large");
    }
    Ok(bytes)
}

impl Art {
    pub fn file(path: &Path) -> Result<Self, Text> {
        Self::png(&read(path)?)
    }

    pub fn png(bytes: &[u8]) -> Result<Self, Text> {
        if bytes.len() > MAX_BYTES {
            return Err("icon.large");
        }
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().map_err(|_| INVALID)?;
        let (w, h) = reader.info().size();
        if w > 2048 || h > 2048 {
            return Err("icon.large");
        }
        let mut buf = vec![0; reader.output_buffer_size().ok_or(INVALID)?];
        let info = reader.next_frame(&mut buf).map_err(|_| INVALID)?;
        reader.finish().map_err(|_| INVALID)?;
        let mut pixels = tiny_skia::Pixmap::new(info.width, info.height).ok_or(INVALID)?;
        for (pixel, src) in pixels
            .pixels_mut()
            .iter_mut()
            .zip(buf[..info.buffer_size()].chunks_exact(info.color_type.samples()))
        {
            let (r, g, b, a) = match *src {
                [r, g, b, a] => (r, g, b, a),
                [g, a] => (g, g, g, a),
                _ => return Err(INVALID),
            };
            *pixel = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
        }
        let scale = SIDE as f32 / info.width.max(info.height) as f32;
        let offset = |d: u32| (SIDE as f32 - scale * d as f32) / 2.;
        let mut square = tiny_skia::Pixmap::new(SIDE, SIDE).ok_or(INVALID)?;
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..Default::default()
        };
        square.draw_pixmap(
            0,
            0,
            pixels.as_ref(),
            &paint,
            tiny_skia::Transform::from_row(
                scale,
                0.,
                0.,
                scale,
                offset(info.width),
                offset(info.height),
            ),
            None,
        );
        let bytes = square.encode_png().map_err(|_| INVALID)?;
        Ok(Picture::art(bytes))
    }
}

fn path(folder: &Path, value: &str) -> Option<PathBuf> {
    let hash = value.strip_prefix("png:")?;
    (hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then(|| folder.join("icons").join(format!("{hash}.png")))
}

impl Picture {
    fn art(bytes: Vec<u8>) -> Art {
        Art::Png(Arc::new(Self {
            hash: format!("{:x}", Sha256::digest(&bytes)),
            bytes,
        }))
    }

    pub(super) fn load(folder: &Path, value: &str) -> Option<Art> {
        let bytes = read(&path(folder, value)?).ok()?;
        let art = Self::art(bytes);
        if art.value() != value {
            return None;
        }
        if let Art::Png(p) = &art {
            let size = SIDE.to_be_bytes();
            if p.bytes.get(16..20)? != size || p.bytes.get(20..24)? != size {
                return None;
            }
            tiny_skia::Pixmap::decode_png(&p.bytes).ok()?;
        }
        Some(art)
    }

    pub(super) fn write(&self, folder: &Path) -> io::Result<()> {
        let dir = folder.join("icons");
        fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{}.png", self.hash));
        if read(&file).is_ok_and(|bytes| bytes == self.bytes) {
            return Ok(());
        }
        let temp = file.with_extension(format!(
            "{:x}.tmp",
            getrandom::u64().map_err(|_| io::ErrorKind::Other)?
        ));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&temp)?;
        let result = out.write_all(&self.bytes).and_then(|_| {
            drop(out);
            fs::rename(&temp, &file)
        });
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(crate) fn remove(folder: &Path, value: &str) {
        if let Some(file) = path(folder, value) {
            let _ = fs::remove_file(file);
        }
    }

    #[cfg(feature = "window")]
    pub(super) fn image(&self, on: bool) -> Option<podbag_ui::Image> {
        use std::sync::Mutex;
        // Registered images live for the whole process, across settings reloads.
        static IMAGES: Mutex<BTreeMap<String, [Option<podbag_ui::Image>; 2]>> =
            Mutex::new(BTreeMap::new());
        let mut images = IMAGES.lock().unwrap_or_else(|p| p.into_inner());
        let image = &mut images.entry(self.hash.clone()).or_default()[usize::from(on)];
        if image.is_none() {
            let mut data = podbag_ui::ImageData::from_png(&self.bytes).ok()?;
            if !on {
                for pixel in data.rgba.chunks_exact_mut(4) {
                    pixel[3] = (f32::from(pixel[3]) * 0.45).round() as u8;
                }
            }
            *image = Some(podbag_ui::Image::register(data));
        }
        *image
    }
}
