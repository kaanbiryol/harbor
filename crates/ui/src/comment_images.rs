//! Loads the images of descriptions and comments. Anyone who can comment chooses them, so unlike
//! GPUI's own loader this one limits where they come from and how much memory they take.

use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use futures::AsyncReadExt;
use gpui::{
    App, Asset, AssetLogger, Global, ImageCacheError, ImageSource, RenderImage, SharedUri,
    SvgRenderer,
    http_client::{HttpClient, Url},
};
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Rgba,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};

pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024;
/// Decoded. A longer animation shows only its first frame.
const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;
/// Decoded, for all images of the open pull request.
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// What a frame takes at least, so that millions of tiny ones count too.
const MIN_FRAME_BYTES: u64 = 4 * 1024;
const MAX_REDIRECTS: usize = 5;

pub(crate) fn comment_image_source(uri: &SharedUri) -> ImageSource {
    let uri = uri.clone();
    ImageSource::Custom(Arc::new(move |window, cx| {
        window.use_asset::<AssetLogger<CommentImage>>(&uri, cx)
    }))
}

/// Frees the images loaded so far, which GPUI otherwise keeps until the app quits.
pub(crate) fn release_comment_images(cx: &mut App) {
    // Deferred because the window being updated could not drop its textures now.
    cx.defer(|cx| {
        let images = std::mem::take(cx.default_global::<CommentImages>());
        for uri in images.requested {
            if let Some(Ok(image)) = cx.fetch_asset::<AssetLogger<CommentImage>>(&uri) {
                cx.drop_image(image, None);
            }
            cx.remove_asset::<AssetLogger<CommentImage>>(&uri);
        }
    });
}

#[derive(Default)]
struct CommentImages {
    requested: Vec<SharedUri>,
    memory: ImageMemory,
}

impl Global for CommentImages {}

#[derive(Clone, Default)]
struct ImageMemory(Arc<AtomicU64>);

impl ImageMemory {
    fn reserve(&self, bytes: u64) -> bool {
        let fits = self.0.fetch_add(bytes, Ordering::Relaxed) + bytes <= MAX_TOTAL_BYTES;
        if !fits {
            self.release(bytes);
        }
        fits
    }

    fn release(&self, bytes: u64) {
        self.0.fetch_sub(bytes, Ordering::Relaxed);
    }
}

pub(crate) enum CommentImage {}

impl Asset for CommentImage {
    type Source = SharedUri;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let images = cx.default_global::<CommentImages>();
        images.requested.push(source.clone());
        let memory = images.memory.clone();
        let client = cx.http_client();
        let svg_renderer = cx.svg_renderer();
        async move {
            let bytes = download(client, &source).await?;
            decode(&bytes, &svg_renderer, &memory)
        }
    }
}

/// Errors are logged, so they leave out the address, which can hold a token.
fn refused(reason: &'static str) -> ImageCacheError {
    ImageCacheError::Asset(reason.into())
}

async fn download(
    client: Arc<dyn HttpClient>,
    uri: &SharedUri,
) -> Result<Vec<u8>, ImageCacheError> {
    let mut url =
        Url::parse(uri.as_ref()).map_err(|_| refused("comment image address is not valid"))?;
    // Redirects are followed here, because one could lead to an address that is not allowed.
    for _ in 0..=MAX_REDIRECTS {
        if url.scheme() != "https" {
            return Err(refused("comment image address is not https"));
        }
        let response = client
            .get(url.as_str(), ().into(), false)
            .await
            .map_err(|_| refused("comment image request failed"))?;
        if response.status().is_redirection() {
            url = response
                .headers()
                .get("location")
                .and_then(|location| url.join(location.to_str().ok()?).ok())
                .ok_or_else(|| refused("comment image redirect has no address"))?;
            continue;
        }
        if !response.status().is_success() {
            return Err(refused("comment image is not available"));
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .take(MAX_DOWNLOAD_BYTES + 1)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
            return Err(refused("comment image is too large to download"));
        }
        return Ok(bytes);
    }
    Err(refused("comment image redirects too often"))
}

fn decode(
    bytes: &[u8],
    svg_renderer: &SvgRenderer,
    memory: &ImageMemory,
) -> Result<Arc<RenderImage>, ImageCacheError> {
    let Ok(format) = image::guess_format(bytes) else {
        let image = svg_renderer.render_single_frame(bytes, 1.0)?;
        let size = image.as_bytes(0).map_or(0, <[u8]>::len) as u64;
        return if memory.reserve(size) {
            Ok(image)
        } else {
            Err(too_large())
        };
    };
    let bytes = Cursor::new(bytes);
    let mut frames = match format {
        ImageFormat::Gif => decode_animation(GifDecoder::new(bytes)?, memory)?,
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(bytes)?;
            if decoder.has_animation() {
                decoder.set_background_color(Rgba([0, 0, 0, 0]))?;
                decode_animation(decoder, memory)?
            } else {
                decode_still(decoder, memory)?
            }
        }
        _ => decode_still(
            ImageReader::with_format(bytes, format).into_decoder()?,
            memory,
        )?,
    };
    // GPUI draws BGRA.
    for frame in &mut frames {
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Ok(Arc::new(RenderImage::new(frames)))
}

fn too_large() -> ImageCacheError {
    refused("comment image takes too much memory")
}

fn frame_bytes(decoder: &impl ImageDecoder) -> u64 {
    let (width, height) = decoder.dimensions();
    (u64::from(width) * u64::from(height))
        .saturating_mul(4)
        .max(MIN_FRAME_BYTES)
}

fn decode_still(
    mut decoder: impl ImageDecoder,
    memory: &ImageMemory,
) -> Result<Vec<Frame>, ImageCacheError> {
    let size = frame_bytes(&decoder);
    if size > MAX_IMAGE_BYTES || !memory.reserve(size) {
        return Err(too_large());
    }
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(vec![Frame::new(image.into_rgba8())])
}

fn decode_animation<'a>(
    decoder: impl ImageDecoder + AnimationDecoder<'a>,
    memory: &ImageMemory,
) -> Result<Vec<Frame>, ImageCacheError> {
    let size = frame_bytes(&decoder);
    if size > MAX_IMAGE_BYTES || !memory.reserve(size) {
        return Err(too_large());
    }
    let mut decoded = decoder.into_frames();
    let mut frames = vec![
        decoded
            .next()
            .ok_or_else(|| refused("comment image has no frames"))??,
    ];
    for frame in decoded.map_while(Result::ok) {
        let kept = frames.len() as u64;
        if (kept + 1) * size > MAX_IMAGE_BYTES || !memory.reserve(size) {
            memory.release((kept - 1) * size);
            frames.truncate(1);
            break;
        }
        frames.push(frame);
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::gif;

    #[test]
    fn all_images_share_one_memory_limit() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let memory = ImageMemory::default();
        let image_bytes = 100 * 100 * 4;
        assert!(memory.reserve(MAX_TOTAL_BYTES - 2 * image_bytes));

        let shown = [(); 3].map(|()| decode(&gif(100, 1), &renderer, &memory).is_ok());

        assert_eq!(shown, [true, true, false]);
    }
}
