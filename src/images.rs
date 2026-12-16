//! Loads PNG, JPEG, GIF and WebP images for documents, keeping only what's on the GPU.
//!
//! egui's own loaders keep three copies of every image for as long as the document is open:
//! the file's bytes, the decoded pixels and the GPU texture. This loader is tried before them.
//! It gets the bytes through egui's file loader (which knows how to turn a `file://` URI into
//! a path on each system), decodes them on a background thread, shrinks images wider than a
//! page can show, uploads the texture and drops everything else. A 1942 x 1150 screenshot
//! went from ~21 MB to ~9 MB; a large photo saves far more. SVGs are left to egui's loader,
//! which draws them again at each size.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use eframe::egui;
use egui::load::{BytesPoll, LoadError, SizeHint, SizedTexture, TextureLoadResult, TexturePoll, TextureLoader};
use egui::{ColorImage, TextureHandle, TextureOptions};

/// Images wider than this many pixels are shrunk to it. The text column is at most 860 points
/// wide, so this stays sharp up to about 2.4x (a high-DPI screen, or zoomed in).
const MAX_WIDTH: u32 = 2048;
/// Very tall images are shrunk to fit this too; GPUs can't take textures much taller.
const MAX_HEIGHT: u32 = 8192;

const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];

enum Entry {
    /// Waiting for the bytes, or being decoded by the load with this ticket.
    Loading(u64),
    Ready { texture: TextureHandle, size: egui::Vec2 },
    Failed(String),
}

#[derive(Default)]
pub struct RasterLoader {
    entries: Arc<Mutex<HashMap<(String, TextureOptions), Entry>>>,
    next_ticket: std::sync::atomic::AtomicU64,
}

impl RasterLoader {
    pub fn install(ctx: &egui::Context) {
        ctx.add_texture_loader(Arc::new(Self::default()));
    }
}

fn is_supported(uri: &str) -> bool {
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

impl TextureLoader for RasterLoader {
    fn id(&self) -> &str {
        concat!(module_path!(), "::RasterLoader")
    }

    fn load(&self, ctx: &egui::Context, uri: &str, options: TextureOptions, _: SizeHint) -> TextureLoadResult {
        if !is_supported(uri) {
            return Err(LoadError::NotSupported);
        }
        // egui asks for GIFs and WebPs by frame ("a.gif#0"). Like egui's own loader, RustMD shows
        // their first frame, and the file is the part before the '#'.
        let uri = egui::decode_animated_image_uri(uri).map_or(uri, |(file, _)| file);
        let key = (uri.to_owned(), options);
        let mut entries = self.entries.lock().unwrap();
        match entries.get(&key) {
            Some(Entry::Ready { texture, size }) => {
                return Ok(TexturePoll::Ready { texture: SizedTexture::new(texture.id(), *size) });
            }
            Some(Entry::Failed(error)) => return Err(LoadError::Loading(error.clone())),
            Some(Entry::Loading(_)) => return Ok(TexturePoll::Pending { size: None }),
            None => {}
        }

        let bytes = match ctx.try_load_bytes(uri) {
            Ok(BytesPoll::Ready { bytes, .. }) => bytes,
            Ok(BytesPoll::Pending { .. }) => return Ok(TexturePoll::Pending { size: None }),
            Err(e) => return Err(e),
        };
        // The bytes are ours now; the file loader needn't keep its copy.
        for loader in ctx.loaders().bytes.lock().iter() {
            loader.forget(uri);
        }

        let ticket = self.next_ticket.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        entries.insert(key.clone(), Entry::Loading(ticket));
        let (entries, ctx) = (Arc::clone(&self.entries), ctx.clone());
        decode_later(Box::new(move || {
            let still_wanted = || matches!(entries.lock().unwrap().get(&key), Some(Entry::Loading(t)) if *t == ticket);
            let decoded = if still_wanted() { Some(decode(&bytes)) } else { None };
            drop(bytes);
            let entry = match decoded {
                None => Entry::Failed(String::new()), // forgotten before its turn; never stored
                Some(Ok((image, size))) if still_wanted() => {
                    Entry::Ready { texture: ctx.load_texture(&key.0, image, key.1), size }
                }
                Some(Ok(_)) => Entry::Failed(String::new()), // forgotten while decoding
                Some(Err(error)) => Entry::Failed(error),
            };
            // Decoding a photo briefly needs several times its final size.
            crate::memory::return_freed();
            // Keep it only if this is still the load the entry is waiting for. If the image was
            // forgotten meanwhile (another document, or the file changed and is loading again),
            // this result is out of date.
            if let Some(slot) = entries.lock().unwrap().get_mut(&key)
                && matches!(slot, Entry::Loading(t) if *t == ticket)
            {
                *slot = entry;
            }
            ctx.request_repaint();
        }));
        Ok(TexturePoll::Pending { size: None })
    }

    fn forget(&self, uri: &str) {
        self.entries.lock().unwrap().retain(|(u, _), _| u != uri);
    }

    fn forget_all(&self) {
        self.entries.lock().unwrap().clear();
    }

    fn byte_size(&self) -> usize {
        let entries = self.entries.lock().unwrap();
        entries
            .values()
            .map(|e| match e {
                Entry::Ready { texture, .. } => texture.byte_size(),
                _ => 0,
            })
            .sum()
    }
}

/// How many images are decoded at once. Decoding needs several times an image's final size, so
/// a page full of photos is decoded two at a time rather than all at once.
const DECODE_THREADS: usize = 2;

type DecodeTask = Box<dyn FnOnce() + Send>;

/// Queues a decode for the decoding threads, which take them in the order they were asked for
/// (so images near the top of a page come first). The threads start with the first image, so a
/// page without images never starts them, and then wait for work without using any CPU.
fn decode_later(task: DecodeTask) {
    static QUEUE: OnceLock<mpsc::Sender<DecodeTask>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<DecodeTask>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..DECODE_THREADS {
            let rx = Arc::clone(&rx);
            let _ = std::thread::Builder::new().name(format!("image decoder {i}")).spawn(move || {
                loop {
                    // The lock is held only while waiting for the next task, not while running it.
                    let next = rx.lock().unwrap().recv();
                    let Ok(task) = next else { return };
                    task();
                }
            });
        }
        tx
    });
    let _ = queue.send(task);
}

/// Decodes an image the right way up (photos often say how they were rotated in their EXIF
/// data, as egui's own loader respects), shrunk to fit MAX_WIDTH x MAX_HEIGHT. Also returns
/// the original size, which is what the page lays out with, so a shrunk image takes the same
/// space as before.
fn decode(bytes: &[u8]) -> Result<(ColorImage, egui::Vec2), String> {
    use image::ImageDecoder as _;
    let read = || -> image::ImageResult<image::DynamicImage> {
        let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?.into_decoder()?;
        let orientation = decoder.orientation()?;
        let mut image = image::DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        Ok(image)
    };
    let image = read().map_err(|e| e.to_string())?;
    let (width, height) = (image.width(), image.height());
    let scale = (MAX_WIDTH as f32 / width as f32).min(MAX_HEIGHT as f32 / height as f32).min(1.0);
    let image = if scale < 1.0 {
        let (w, h) = (((width as f32 * scale).round() as u32).max(1), ((height as f32 * scale).round() as u32).max(1));
        image.resize_exact(w, h, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let pixels = ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba);
    Ok((pixels, egui::vec2(width as f32, height as f32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(width, height).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn picks_raster_images_only() {
        assert!(is_supported("file:///notes/a.PNG"));
        assert!(is_supported("file:///notes/photo.jpeg?raw=1"));
        assert!(!is_supported("file:///notes/diagram.svg"));
        assert!(!is_supported("file:///notes/README"));
    }

    #[test]
    fn decodes_gifs() {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(30, 20).write_to(&mut out, image::ImageFormat::Gif).unwrap();
        let (image, size) = decode(out.get_ref()).unwrap();
        assert_eq!(image.resolution(), [30, 20]);
        assert_eq!(size, egui::vec2(30.0, 20.0));
    }

    #[test]
    fn keeps_small_images_as_they_are() {
        let (image, size) = decode(&png(640, 480)).unwrap();
        assert_eq!(image.resolution(), [640, 480]);
        assert_eq!(size, egui::vec2(640.0, 480.0));
    }

    #[test]
    fn shrinks_big_images_but_reports_their_real_size() {
        let (image, size) = decode(&png(4096, 1024)).unwrap();
        assert_eq!(image.resolution(), [2048, 512]);
        assert_eq!(size, egui::vec2(4096.0, 1024.0));
        let (image, _) = decode(&png(100, 16384)).unwrap();
        assert_eq!(image.resolution(), [50, 8192]);
    }
}
