//! What a texture read from a file is as it's used, for tools (the editor's Texture tab;
//! Unreal: the Texture Editor's details): its size as its file has it and as it's used
//! after its import settings' Largest Side, its smaller copies, how much memory it takes
//! on the graphics card, and the pixels of each copy. Textures are prepared as they load
//! ([`super::mipmap`]); these say what that made of them.

use std::{borrow::Cow, collections::HashMap};

use bevy::{prelude::*, render::render_resource::TextureFormat};

/// What's known of each texture read from a file, since it was prepared.
#[derive(Resource, Default)]
pub struct TextureFiles(HashMap<AssetId<Image>, TextureFile>);

/// What's known of one texture read from a file ([`TextureFiles::of`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureFile {
    /// Its size as its file has it: before Largest Side.
    pub as_read: UVec2,
    /// Another number each time it's prepared again, as its file or its settings changed.
    pub prepared: u32,
}

impl TextureFiles {
    /// That of the texture `id`, once it's prepared.
    pub fn of(&self, id: impl Into<AssetId<Image>>) -> Option<TextureFile> {
        self.0.get(&id.into()).copied()
    }

    /// `id` was prepared again, from a file of the size `as_read` (by the engine, and by
    /// tests of tools).
    pub fn prepared(&mut self, id: AssetId<Image>, as_read: UVec2) {
        let file = self.0.entry(id).or_default();
        (file.as_read, file.prepared) = (as_read, file.prepared.wrapping_add(1));
    }

    pub(super) fn forget(&mut self, id: AssetId<Image>) {
        self.0.remove(&id);
    }
}

/// What a texture is as it's used.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureFacts {
    /// As its file has it (as used, if that isn't known).
    pub as_read: UVec2,
    /// As it's used.
    pub size: UVec2,
    /// The size of each of its copies: itself first, then each smaller one.
    pub levels: Vec<UVec2>,
    /// What all of them take on the graphics card, in bytes.
    pub bytes: u64,
    /// How its pixels are kept on the graphics card (8 bits a channel, packed, ...).
    pub format: TextureFormat,
    /// Some pixel of it isn't wholly opaque.
    pub see_through: bool,
}

impl TextureFacts {
    /// Those of `image`, prepared from a file as `file` says (`None`: made otherwise).
    pub fn of(image: &Image, file: Option<TextureFile>) -> Self {
        let descriptor = &image.texture_descriptor;
        let size = UVec2::new(descriptor.size.width, descriptor.size.height);
        let levels: Vec<UVec2> = (0..descriptor.mip_level_count.max(1)).map(|level| level_size(size, level as usize)).collect();
        let format = descriptor.format;
        let layers = u64::from(descriptor.size.depth_or_array_layers.max(1));
        let bytes = levels.iter().map(|level| level_bytes(format, *level)).sum::<u64>() * layers;
        let see_through = match level_pixels(image, 0) {
            Some((_, pixels)) => pixels.chunks_exact(4).any(|pixel| pixel[3] < 255),
            None => false,
        };
        Self { as_read: file.map_or(size, |file| file.as_read), size, levels, bytes, format, see_through }
    }
}

/// The size of the `level`th copy of a picture of `size`: halved that many times, at
/// least a pixel.
pub fn level_size(size: UVec2, level: usize) -> UVec2 {
    let level = level.min(31) as u32;
    UVec2::new((size.x >> level).max(1), (size.y >> level).max(1))
}

/// What a copy of `size` takes in `format`, in bytes; 4 a pixel where that isn't known.
fn level_bytes(format: TextureFormat, size: UVec2) -> u64 {
    let (width, height) = format.block_dimensions();
    let blocks = |side: u32, block: u32| u64::from(side.div_ceil(block.max(1)));
    let block = format.block_copy_size(None).unwrap_or(4);
    blocks(size.x, width) * blocks(size.y, height) * u64::from(block)
}

/// The pixels of the `level`th copy of `image` (0: itself) and its size, 4 bytes a pixel
/// in the order red, green, blue, opacity, as they're kept (colours sRGB-coded, data as
/// it is). One channel is shown as grey, two as grey and opacity. `None` for a kind of
/// picture that isn't kept so (packed for the graphics card, 16 or 32 bits a channel),
/// or a copy it hasn't got.
pub fn level_pixels(image: &Image, level: usize) -> Option<(UVec2, Cow<'_, [u8]>)> {
    let descriptor = &image.texture_descriptor;
    if level >= descriptor.mip_level_count.max(1) as usize || descriptor.size.depth_or_array_layers > 1 {
        return None;
    }
    let channels = match descriptor.format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm => 4,
        TextureFormat::Rg8Unorm => 2,
        TextureFormat::R8Unorm => 1,
        _ => return None,
    };
    let size = UVec2::new(descriptor.size.width, descriptor.size.height);
    let count = |level: usize| {
        let at = level_size(size, level);
        at.x as usize * at.y as usize * channels
    };
    let from: usize = (0..level).map(count).sum();
    let data = image.data.as_deref()?.get(from..from + count(level))?;
    let at = level_size(size, level);
    let pixels = match channels {
        4 => Cow::Borrowed(data),
        2 => Cow::Owned(data.chunks_exact(2).flat_map(|grey| [grey[0], grey[0], grey[0], grey[1]]).collect()),
        _ => Cow::Owned(data.iter().flat_map(|grey| [*grey, *grey, *grey, 255]).collect()),
    };
    Some((at, pixels))
}

#[cfg(test)]
mod tests {
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{Extent3d, TextureDimension},
    };

    use super::*;

    fn picture(width: u32, height: u32, format: TextureFormat, data: Vec<u8>) -> Image {
        let size = Extent3d { width, height, depth_or_array_layers: 1 };
        Image::new(size, TextureDimension::D2, data, format, RenderAssetUsages::default())
    }

    #[test]
    fn a_texture_with_copies_tells_each_and_its_memory() {
        // 4 × 2, one pixel half see-through, with its copies (2 × 1, 1 × 1).
        let mut data = [9u8, 8, 7, 255].repeat(8);
        data[4 * 5 + 3] = 128;
        let mut image = picture(4, 2, TextureFormat::Rgba8UnormSrgb, data);
        assert!(super::super::mipmap::add_mipmaps(&mut image));
        let file = TextureFile { as_read: UVec2::new(16, 8), prepared: 1 };
        let facts = TextureFacts::of(&image, Some(file));
        assert_eq!((facts.as_read, facts.size), (UVec2::new(16, 8), UVec2::new(4, 2)));
        assert_eq!(facts.levels, [UVec2::new(4, 2), UVec2::new(2, 1), UVec2::ONE]);
        assert_eq!(facts.bytes, (8 + 2 + 1) * 4);
        assert!(facts.see_through);
        let (size, pixels) = level_pixels(&image, 1).unwrap();
        assert_eq!((size, pixels.len()), (UVec2::new(2, 1), 8));
        // Its first pixel is the first four's average: one of them half see-through.
        assert_eq!(u32::from(pixels[3]), (255 * 3 + 128) / 4);
        assert_eq!(level_pixels(&image, 2).unwrap().0, UVec2::ONE);
        assert!(level_pixels(&image, 3).is_none(), "no fourth copy");
        // Not known how it was read: as it is.
        assert_eq!(TextureFacts::of(&image, None).as_read, UVec2::new(4, 2));
    }

    #[test]
    fn grey_pictures_are_shown_grey_and_packed_ones_not_at_all() {
        let grey = picture(2, 1, TextureFormat::R8Unorm, vec![10, 200]);
        assert_eq!(&*level_pixels(&grey, 0).unwrap().1, &[10, 10, 10, 255, 200, 200, 200, 255]);
        let facts = TextureFacts::of(&grey, None);
        assert_eq!((facts.bytes, facts.see_through), (2, false));
        let with_opacity = picture(1, 1, TextureFormat::Rg8Unorm, vec![50, 20]);
        assert_eq!(&*level_pixels(&with_opacity, 0).unwrap().1, &[50, 50, 50, 20]);
        assert!(TextureFacts::of(&with_opacity, None).see_through);
        // A block of 4 × 4 in 8 bytes: what a .ktx2 for the graphics card may hold.
        let mut packed = picture(8, 4, TextureFormat::R8Unorm, vec![0; 32]);
        (packed.texture_descriptor.format, packed.data) = (TextureFormat::Bc1RgbaUnormSrgb, Some(vec![0; 16]));
        assert!(level_pixels(&packed, 0).is_none());
        assert_eq!(TextureFacts::of(&packed, None).bytes, 16);
        assert_eq!(level_size(UVec2::new(1024, 4), 5), UVec2::new(32, 1));
    }
}
