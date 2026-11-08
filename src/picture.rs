//! One picture, decoded the one way this console decodes pictures.
//!
//! **THE ORIENTATION IS PART OF WHAT THE PIXELS MEAN.** A photograph from a
//! camera carries an EXIF `Orientation` tag instead of rotating its pixels
//! (JPEG's most common encoding of "this was shot sideways"), and
//! `image::load_from_memory` deliberately ignores it — decoding does what the
//! bytes say. A top-down hull stored as "rotate 90" therefore decodes on its
//! side, and a hull on its side on a north-up chart reads as a hull steaming
//! north when it is not. The same tag on a scanned chart would turn the chart.
//!
//! Two consumers decode a picture from bytes: the hull photographs off the
//! manifest, and a custom ground's imported image. They share this, because a
//! second decoder is a second opinion about which way up a picture is.
//!
//! A format without an orientation tag decodes exactly as before: PNG says
//! `NoTransforms`, and so does a JPEG that carries none.

/// Decode a picture, honouring the orientation its own metadata declares.
pub fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    use image::ImageDecoder as _;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    Some(img)
}

#[cfg(test)]
mod tests {
    /// A PNG decodes to the pixels it holds, upright: the ground import and
    /// the hull photographs both rely on this being one function.
    #[test]
    fn a_png_decodes_upright() {
        let img = image::RgbaImage::from_fn(4, 2, |x, _| {
            image::Rgba([x as u8, 0, 0, 255])
        });
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).expect("png");
        let decoded = super::decode(&png.into_inner()).expect("decoded");
        assert_eq!((decoded.width(), decoded.height()), (4, 2));
        assert_eq!(decoded.to_rgba8().get_pixel(2, 0), &image::Rgba([2, 0, 0, 255]));
    }

    /// Bytes that are not a picture are `None`, not a panic: a file the
    /// operator picked by mistake is a sentence, never a crash.
    #[test]
    fn what_is_not_a_picture_decodes_to_nothing() {
        assert!(super::decode(b"not a picture").is_none());
        assert!(super::decode(b"").is_none());
    }
}
