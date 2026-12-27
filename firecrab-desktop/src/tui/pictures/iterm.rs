use base64::{Engine, engine::general_purpose::STANDARD};

use super::image::Picture;

pub(super) fn encode(picture: Picture) -> String {
    let (w, h) = picture.cells();
    let png = picture.png();
    let size = png.len();
    let data = STANDARD.encode(png);
    format!(
        "\x1b]1337;File=inline=1;size={size};width={w};height={h};preserveAspectRatio=1:{data}\x07"
    )
}
