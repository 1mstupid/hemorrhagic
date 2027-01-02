use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use tiny_skia::Pixmap;

pub const ICON_PX: u32 = 44;
pub const ICON_RGBA_BYTES: usize = (ICON_PX as usize) * (ICON_PX as usize) * 4;
pub const MAX_CACHED_ICONS: usize = 192;
pub const THUMB_MAGIC: u32 = 0x4854_4D31;
pub const THUMB_HDR_BYTES: usize = 24;

#[derive(Debug)]
struct CachedIcon {
    premultiplied: bool,
    pixmap: Pixmap,
    last_used: u64,
}

#[derive(Debug)]
struct CachedThumb {
    path: String,
    max_w: u32,
    max_h: u32,
    pixmap: Pixmap,
}

#[derive(Debug, Default)]
pub struct AssetCache {
    icons: HashMap<String, CachedIcon>,
    thumb: Option<CachedThumb>,
    use_clock: u64,
}

#[inline]
fn premultiply_pixel(r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
    let a16 = a as u16;
    let pr = ((r as u16 * a16 + 127) / 255) as u8;
    let pg = ((g as u16 * a16 + 127) / 255) as u8;
    let pb = ((b as u16 * a16 + 127) / 255) as u8;
    [pr, pg, pb, a]
}

#[inline]
fn clamp_premultiplied_pixel(r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
    [r.min(a), g.min(a), b.min(a), a]
}

fn build_pixmap(w: u32, h: u32, raw_rgba: &[u8], premultiplied: bool) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(w, h)?;
    let dst = pixmap.data_mut();
    if raw_rgba.len() != dst.len() {
        return None;
    }
    for (s, d) in raw_rgba.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        let px = if premultiplied {
            clamp_premultiplied_pixel(s[0], s[1], s[2], s[3])
        } else {
            premultiply_pixel(s[0], s[1], s[2], s[3])
        };
        d.copy_from_slice(&px);
    }
    Some(pixmap)
}

fn read_icon_pixmap(path: &str, premultiplied: bool) -> Option<Pixmap> {
    let pre_meta = std::fs::metadata(path).ok()?;
    if !pre_meta.is_file() || pre_meta.len() != ICON_RGBA_BYTES as u64 {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() != ICON_RGBA_BYTES as u64 {
        return None;
    }
    let mut buf = Vec::with_capacity(ICON_RGBA_BYTES);
    file.take((ICON_RGBA_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() != ICON_RGBA_BYTES {
        return None;
    }
    build_pixmap(ICON_PX, ICON_PX, &buf, premultiplied)
}

fn read_thumb_pixmap(path: &str, max_w: u32, max_h: u32) -> Option<Pixmap> {
    let pre_meta = std::fs::metadata(path).ok()?;
    if !pre_meta.is_file() || pre_meta.len() < THUMB_HDR_BYTES as u64 {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() < THUMB_HDR_BYTES as u64 {
        return None;
    }
    let mut hdr = [0u8; THUMB_HDR_BYTES];
    file.read_exact(&mut hdr).ok()?;
    let magic = u32::from_le_bytes(hdr[0..4].try_into().ok()?);
    if magic != THUMB_MAGIC {
        return None;
    }
    let w = u32::from_le_bytes(hdr[4..8].try_into().ok()?);
    let h = u32::from_le_bytes(hdr[8..12].try_into().ok()?);
    if w == 0 || h == 0 || w > max_w || h > max_h || w > 16_384 || h > 16_384 {
        return None;
    }
    let payload_u64 = (w as u64).checked_mul(h as u64)?.checked_mul(4)?;
    let expected_len = (THUMB_HDR_BYTES as u64).checked_add(payload_u64)?;
    if meta.len() != expected_len {
        return None;
    }
    let payload_usize = usize::try_from(payload_u64).ok()?;
    let mut rgba = Vec::with_capacity(payload_usize);
    file.take(payload_u64.saturating_add(1))
        .read_to_end(&mut rgba)
        .ok()?;
    if rgba.len() != payload_usize {
        return None;
    }
    build_pixmap(w, h, &rgba, false)
}

impl AssetCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.icons.len() + usize::from(self.thumb.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&mut self) {
        self.icons.clear();
        self.icons.shrink_to_fit();
        self.thumb = None;
    }

    pub fn load_icon(&mut self, path: &str, premultiplied: bool) -> Option<&Pixmap> {
        if path.is_empty() {
            return None;
        }
        let hit = self
            .icons
            .get(path)
            .is_some_and(|e| e.premultiplied == premultiplied);
        if hit {
            self.use_clock = self.use_clock.wrapping_add(1);
            let stamp = self.use_clock;
            let entry = self.icons.get_mut(path)?;
            entry.last_used = stamp;
            return Some(&entry.pixmap);
        }

        let pixmap = read_icon_pixmap(path, premultiplied)?;
        if !self.icons.contains_key(path) && self.icons.len() >= MAX_CACHED_ICONS {
            if let Some(evict_key) = self
                .icons
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
            {
                self.icons.remove(&evict_key);
            }
        }
        self.use_clock = self.use_clock.wrapping_add(1);
        self.icons.insert(
            path.to_owned(),
            CachedIcon {
                premultiplied,
                pixmap,
                last_used: self.use_clock,
            },
        );
        self.icons.get(path).map(|e| &e.pixmap)
    }

    pub fn load_thumb(&mut self, path: &str, max_w: u32, max_h: u32) -> Option<&Pixmap> {
        if path.is_empty() || max_w == 0 || max_h == 0 {
            self.thumb = None;
            return None;
        }
        let hit = self
            .thumb
            .as_ref()
            .is_some_and(|t| t.path == path && t.max_w == max_w && t.max_h == max_h);
        if hit {
            return self.thumb.as_ref().map(|t| &t.pixmap);
        }

        self.thumb = None;
        let pixmap = read_thumb_pixmap(path, max_w, max_h)?;
        self.thumb = Some(CachedThumb {
            path: path.to_owned(),
            max_w,
            max_h,
            pixmap,
        });
        self.thumb.as_ref().map(|t| &t.pixmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hemorrhagic-ui-assets-{}-{}-{}",
            std::process::id(),
            label,
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_icon_file(path: &PathBuf, r: u8, g: u8, b: u8, a: u8) {
        let mut buf = Vec::with_capacity(ICON_RGBA_BYTES);
        for _ in 0..(ICON_PX * ICON_PX) {
            buf.extend_from_slice(&[r, g, b, a]);
        }
        fs::write(path, &buf).unwrap();
    }

    fn build_htm1_bytes(magic: u32, w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(THUMB_HDR_BYTES + rgba.len());
        out.extend_from_slice(&magic.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(rgba);
        out
    }

    #[test]
    fn loads_straight_and_premultiplied_icons_and_clears() {
        let dir = temp_dir("icons");
        let straight_path = dir.join("straight.rgba");
        let premul_path = dir.join("emoji.rgba");

        write_icon_file(&straight_path, 255, 128, 0, 128);
        write_icon_file(&premul_path, 128, 64, 0, 128);

        let mut cache = AssetCache::new();
        {
            let px = cache
                .load_icon(straight_path.to_str().unwrap(), false)
                .expect("straight icon should load");
            assert_eq!(px.width(), ICON_PX);
            assert_eq!(px.height(), ICON_PX);
            assert_eq!(&px.data()[0..4], &[128, 64, 0, 128]);
        }
        // Cache hit remains valid even if backing file is removed
        fs::remove_file(&straight_path).unwrap();
        {
            let px_cached = cache
                .load_icon(straight_path.to_str().unwrap(), false)
                .expect("cached straight icon should hit");
            assert_eq!(&px_cached.data()[0..4], &[128, 64, 0, 128]);
        }
        {
            let px = cache
                .load_icon(premul_path.to_str().unwrap(), true)
                .expect("premultiplied emoji should load without darkening");
            assert_eq!(&px.data()[0..4], &[128, 64, 0, 128]);
        }
        assert_eq!(cache.len(), 2);

        // Corrupt premultiplied channel > alpha must be clamped safely without panicking
        let clamped_path = dir.join("clamped.rgba");
        write_icon_file(&clamped_path, 255, 100, 50, 128);
        {
            let px = cache
                .load_icon(clamped_path.to_str().unwrap(), true)
                .expect("out-of-range premul icon should clamp safely");
            assert_eq!(&px.data()[0..4], &[128, 100, 50, 128]);
        }
        assert_eq!(cache.len(), 3);

        cache.clear();
        assert_eq!(cache.len(), 0);
        assert!(cache.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounds_icon_cache_to_max_capacity() {
        let dir = temp_dir("bounds");
        let mut cache = AssetCache::new();
        for i in 0..(MAX_CACHED_ICONS + 16) {
            let p = dir.join(format!("ic_{i}.rgba"));
            write_icon_file(&p, 10, 20, 30, 255);
            assert!(cache.load_icon(p.to_str().unwrap(), false).is_some());
            assert!(cache.len() <= MAX_CACHED_ICONS);
        }
        assert_eq!(cache.len(), MAX_CACHED_ICONS);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_valid_htm1_thumb_and_caches_at_most_one() {
        let dir = temp_dir("thumb");
        let p1 = dir.join("a.thmb");
        let p2 = dir.join("b.thmb");

        let mut rgba1 = Vec::with_capacity(4 * 3 * 4);
        for _ in 0..(4 * 3) {
            rgba1.extend_from_slice(&[255, 128, 0, 128]);
        }
        fs::write(&p1, build_htm1_bytes(THUMB_MAGIC, 4, 3, &rgba1)).unwrap();

        let mut rgba2 = Vec::with_capacity(2 * 2 * 4);
        for _ in 0..(2 * 2) {
            rgba2.extend_from_slice(&[10, 20, 30, 255]);
        }
        fs::write(&p2, build_htm1_bytes(THUMB_MAGIC, 2, 2, &rgba2)).unwrap();

        let mut cache = AssetCache::new();
        {
            let px = cache
                .load_thumb(p1.to_str().unwrap(), 396, 400)
                .expect("valid HTM1 thumb should load");
            assert_eq!(px.width(), 4);
            assert_eq!(px.height(), 3);
            assert_eq!(&px.data()[0..4], &[128, 64, 0, 128]);
        }
        assert_eq!(cache.len(), 1);
        // Cache hit when path & bounds match
        fs::remove_file(&p1).unwrap();
        assert!(cache.load_thumb(p1.to_str().unwrap(), 396, 400).is_some());

        {
            let px2 = cache
                .load_thumb(p2.to_str().unwrap(), 396, 400)
                .expect("second valid HTM1 thumb should replace first");
            assert_eq!(px2.width(), 2);
            assert_eq!(px2.height(), 2);
            assert_eq!(&px2.data()[0..4], &[10, 20, 30, 255]);
        }
        assert_eq!(cache.len(), 1);

        cache.clear();
        assert_eq!(cache.len(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_corrupt_truncated_oversized_and_directory_assets() {
        let dir = temp_dir("corrupt");
        let mut cache = AssetCache::new();

        // Missing and directory paths
        assert!(cache.load_icon("", false).is_none());
        assert!(cache.load_icon(dir.to_str().unwrap(), false).is_none());
        assert!(cache
            .load_icon(dir.join("missing.rgba").to_str().unwrap(), false)
            .is_none());
        assert!(cache.load_thumb(dir.to_str().unwrap(), 100, 100).is_none());

        // Truncated and oversized .rgba
        let trunc_rgba = dir.join("trunc.rgba");
        fs::write(&trunc_rgba, vec![0u8; ICON_RGBA_BYTES - 1]).unwrap();
        assert!(cache.load_icon(trunc_rgba.to_str().unwrap(), false).is_none());

        let over_rgba = dir.join("over.rgba");
        fs::write(&over_rgba, vec![0u8; ICON_RGBA_BYTES + 1]).unwrap();
        assert!(cache.load_icon(over_rgba.to_str().unwrap(), false).is_none());

        // Bad magic HTM1
        let bad_magic = dir.join("bad_magic.thmb");
        fs::write(&bad_magic, build_htm1_bytes(0xDEADBEEF, 2, 2, &[0u8; 16])).unwrap();
        assert!(cache
            .load_thumb(bad_magic.to_str().unwrap(), 100, 100)
            .is_none());

        // Zero dims
        let zero_dims = dir.join("zero.thmb");
        fs::write(&zero_dims, build_htm1_bytes(THUMB_MAGIC, 0, 2, &[])).unwrap();
        assert!(cache
            .load_thumb(zero_dims.to_str().unwrap(), 100, 100)
            .is_none());

        // Exceeds max_w / max_h
        let too_wide = dir.join("wide.thmb");
        fs::write(&too_wide, build_htm1_bytes(THUMB_MAGIC, 10, 2, &[0u8; 80])).unwrap();
        assert!(cache
            .load_thumb(too_wide.to_str().unwrap(), 8, 100)
            .is_none());

        // Overflowing dims in header
        let overflow = dir.join("overflow.thmb");
        fs::write(
            &overflow,
            build_htm1_bytes(THUMB_MAGIC, u32::MAX, u32::MAX, &[0u8; 16]),
        )
        .unwrap();
        assert!(cache
            .load_thumb(overflow.to_str().unwrap(), u32::MAX, u32::MAX)
            .is_none());

        // Wrong payload byte length
        let bad_len = dir.join("bad_len.thmb");
        fs::write(&bad_len, build_htm1_bytes(THUMB_MAGIC, 2, 2, &[0u8; 12])).unwrap();
        assert!(cache
            .load_thumb(bad_len.to_str().unwrap(), 100, 100)
            .is_none());

        assert_eq!(cache.len(), 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
