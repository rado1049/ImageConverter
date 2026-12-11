use gif::{Encoder as GifEncoder, Frame as GifFrame};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::{
    DynamicImage, ExtendedColorType, GenericImageView, ImageEncoder, ImageReader, Limits, RgbaImage,
};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[serde(rename = "jpg", alias = "jpeg")]
    Jpeg,
    Png,
    Gif,
    Ico,
    Webp,
}

impl OutputFormat {
    pub const ALL: [Self; 5] = [Self::Jpeg, Self::Png, Self::Gif, Self::Ico, Self::Webp];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Gif => "gif",
            Self::Ico => "ico",
            Self::Webp => "webp",
        }
    }
}

pub struct ConversionOptions {
    pub format: OutputFormat,
    pub jpeg_quality: u8,
    pub png_compression: u8,
    pub gif_colors: usize,
    pub ico_sizes: Vec<u16>,
    pub crop: Option<CropOptions>,
    pub resize: Option<ResizeOptions>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropOptions {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizeOptions {
    pub width: u32,
    pub height: u32,
}

pub fn output_path(
    input: &Path,
    destination: &Path,
    template: &str,
    format: OutputFormat,
    index: usize,
    total: usize,
) -> PathBuf {
    let input_stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("image");
    let stem = if template.contains("{name}") {
        template.replace("{name}", input_stem)
    } else if total > 1 && index > 0 {
        format!("{template}_{:02}", index + 1)
    } else {
        template.to_string()
    };
    destination.join(format!("{stem}.{}", format.extension()))
}

pub fn available_output_path(requested: &Path) -> PathBuf {
    if !requested.exists() {
        return requested.to_path_buf();
    }

    let parent = requested.parent().unwrap_or_else(|| Path::new("."));
    let stem = requested
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("image");
    let extension = requested
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("img");
    for suffix in 2u32.. {
        let candidate = parent.join(format!("{stem} ({suffix}).{extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

#[allow(dead_code)]
pub fn convert_file(
    input: &Path,
    output: &Path,
    options: &ConversionOptions,
) -> Result<(), String> {
    let image = decode_file(input)?;
    let image = process_image(image, options)?;
    encode_processed_image(image, output, options)
}

pub fn decode_file(input: &Path) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::open(input)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|error| error.to_string())?;
    reader.limits(Limits::no_limits());
    reader.decode().map_err(|error| error.to_string())
}

pub fn encode_processed_image(
    image: DynamicImage,
    output: &Path,
    options: &ConversionOptions,
) -> Result<(), String> {
    let parent = output
        .parent()
        .ok_or_else(|| "出力先フォルダがありません".to_string())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .map_err(|error| error.to_string())?;

    let result = match options.format {
        OutputFormat::Jpeg => {
            encode_jpeg(image, file, options.jpeg_quality).map_err(|error| error.to_string())
        }
        OutputFormat::Png => {
            encode_png(image, file, options.png_compression).map_err(|error| error.to_string())
        }
        OutputFormat::Gif => {
            encode_gif(image, file, options.gif_colors).map_err(|error| error.to_string())
        }
        OutputFormat::Ico => {
            encode_ico(image, file, &options.ico_sizes).map_err(|error| error.to_string())
        }
        OutputFormat::Webp => encode_webp(image, file).map_err(|error| error.to_string()),
    };
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}

fn process_image(
    mut image: DynamicImage,
    options: &ConversionOptions,
) -> Result<DynamicImage, String> {
    image = crop_image(image, options.crop)?;
    resize_image(image, options.resize)
}

fn crop_image(image: DynamicImage, crop: Option<CropOptions>) -> Result<DynamicImage, String> {
    let mut image = image;
    if let Some(crop) = crop {
        let (source_width, source_height) = image.dimensions();
        if crop.width == 0
            || crop.height == 0
            || crop
                .x
                .checked_add(crop.width)
                .is_none_or(|right| right > source_width)
            || crop
                .y
                .checked_add(crop.height)
                .is_none_or(|bottom| bottom > source_height)
        {
            return Err(format!(
                "トリミング範囲（{}×{}、位置 {}:{}）が画像サイズ {}×{} の範囲外です",
                crop.width, crop.height, crop.x, crop.y, source_width, source_height
            ));
        }
        image = image.crop_imm(crop.x, crop.y, crop.width, crop.height);
    }
    Ok(image)
}

fn resize_image(
    mut image: DynamicImage,
    resize: Option<ResizeOptions>,
) -> Result<DynamicImage, String> {
    if let Some(resize) = resize {
        if resize.width == 0 && resize.height == 0 {
            return Ok(image);
        }
        let (source_width, source_height) = image.dimensions();
        let (width, height) = match (resize.width, resize.height) {
            (0, height) => (
                ((f64::from(source_width) * f64::from(height) / f64::from(source_height))
                    .round()
                    .max(1.0)) as u32,
                height,
            ),
            (width, 0) => (
                width,
                ((f64::from(source_height) * f64::from(width) / f64::from(source_width))
                    .round()
                    .max(1.0)) as u32,
            ),
            (width, height) => (width, height),
        };
        image = image.resize_exact(width, height, image::imageops::FilterType::Lanczos3);
    }

    Ok(image)
}

fn encode_jpeg(image: DynamicImage, output: File, quality: u8) -> image::ImageResult<()> {
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    let rgb_capacity = rgba
        .as_raw()
        .len()
        .checked_div(4)
        .and_then(|pixels| pixels.checked_mul(3))
        .ok_or_else(|| {
            image::ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::Other,
                "JPEG image is too large",
            ))
        })?;
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(rgb_capacity).map_err(|error| {
        image::ImageError::IoError(std::io::Error::new(std::io::ErrorKind::Other, error))
    })?;
    for pixel in rgba.pixels() {
        let alpha = u32::from(pixel[3]);
        for channel in &pixel.0[..3] {
            rgb.push(((u32::from(*channel) * alpha + 255 * (255 - alpha)) / 255) as u8);
        }
    }
    JpegEncoder::new_with_quality(output, quality.clamp(1, 100)).write_image(
        &rgb,
        width,
        height,
        ExtendedColorType::Rgb8,
    )
}

fn encode_png(image: DynamicImage, output: File, compression: u8) -> image::ImageResult<()> {
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    PngEncoder::new_with_quality(
        output,
        CompressionType::Level(compression.min(9)),
        FilterType::Adaptive,
    )
    .write_image(rgba.as_raw(), width, height, ExtendedColorType::Rgba8)
}

fn encode_gif(
    image: DynamicImage,
    output: File,
    colors: usize,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let rgba_image = image.into_rgba8();
    let (image_width, image_height) = rgba_image.dimensions();
    let width = u16::try_from(image_width).map_err(|_| "GIFの幅が大きすぎます")?;
    let height = u16::try_from(image_height).map_err(|_| "GIFの高さが大きすぎます")?;
    let mut rgba = rgba_image.into_raw();
    quantize_rgb(&mut rgba, colors);
    let frame = GifFrame::from_rgba_speed(width, height, &mut rgba, 10);
    let mut encoder = GifEncoder::new(output, width, height, &[])?;
    encoder.write_frame(&frame)?;
    Ok(())
}

fn quantize_rgb(rgba: &mut [u8], colors: usize) {
    let has_transparency = rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0);
    let opaque_color_limit = if has_transparency {
        colors.saturating_sub(1).max(2)
    } else {
        colors.max(2)
    };
    let total_bits = (usize::BITS - opaque_color_limit.leading_zeros() - 1).min(8);
    let bits = [total_bits.div_ceil(3), (total_bits + 1) / 3, total_bits / 3];
    for pixel in rgba.as_chunks_mut::<4>().0 {
        for (channel, channel_bits) in pixel[..3].iter_mut().zip(bits) {
            if channel_bits == 0 {
                *channel = 0;
            } else {
                let levels = (1u16 << channel_bits) - 1;
                let value = u16::from(*channel);
                *channel = (((value * levels + 127) / 255) * 255 / levels) as u8;
            }
        }
    }
}

fn encode_ico(image: DynamicImage, output: File, sizes: &[u16]) -> image::ImageResult<()> {
    let mut sizes = sizes
        .iter()
        .copied()
        .filter(|size| (1..=256).contains(size))
        .collect::<Vec<_>>();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        return Err(image::ImageError::Parameter(
            image::error::ParameterError::from_kind(image::error::ParameterErrorKind::Generic(
                "ICOには1〜256pxのサイズを1つ以上指定してください".to_string(),
            )),
        ));
    }

    let source = image.into_rgba8();
    let mut frames = Vec::with_capacity(sizes.len());
    for size in sizes {
        let (width, height) = source.dimensions();
        let scale = (f64::from(size) / f64::from(width)).min(f64::from(size) / f64::from(height));
        let resized_width = (f64::from(width) * scale).round().max(1.0) as u32;
        let resized_height = (f64::from(height) * scale).round().max(1.0) as u32;
        let resized = image::imageops::resize(
            &source,
            resized_width,
            resized_height,
            image::imageops::FilterType::Lanczos3,
        );
        let mut canvas = RgbaImage::new(u32::from(size), u32::from(size));
        image::imageops::overlay(
            &mut canvas,
            &resized,
            i64::from((u32::from(size) - resized_width) / 2),
            i64::from((u32::from(size) - resized_height) / 2),
        );
        frames.push(IcoFrame::as_png(
            canvas.as_raw(),
            u32::from(size),
            u32::from(size),
            ExtendedColorType::Rgba8,
        )?);
    }
    IcoEncoder::new(output).encode_images(&frames)
}

fn encode_webp(image: DynamicImage, output: File) -> image::ImageResult<()> {
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    WebPEncoder::new_lossless(output).write_image(
        rgba.as_raw(),
        width,
        height,
        ExtendedColorType::Rgba8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_name_uses_input_stem_by_default() {
        let output = output_path(
            Path::new("source/photo.jpeg"),
            Path::new("converted"),
            "{name}",
            OutputFormat::Webp,
            0,
            1,
        );
        assert_eq!(output, PathBuf::from("converted/photo.webp"));
    }

    #[test]
    fn output_name_numbers_a_custom_batch_template() {
        let output = output_path(
            Path::new("source/photo.png"),
            Path::new("converted"),
            "export",
            OutputFormat::Png,
            1,
            3,
        );
        assert_eq!(output, PathBuf::from("converted/export_02.png"));
    }

    #[test]
    fn gif_quantization_respects_selected_palette_limit() {
        let mut pixels = vec![12, 72, 198, 255, 249, 159, 32, 255];
        quantize_rgb(&mut pixels, 16);
        let palette = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect::<std::collections::HashSet<_>>();
        assert!(palette.len() <= 16);
    }

    #[test]
    fn gif_quantization_reserves_a_palette_entry_for_transparency() {
        let mut pixels = vec![0; 16 * 4];
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[0] = (index * 17) as u8;
            pixel[1] = (index * 31) as u8;
            pixel[2] = (index * 47) as u8;
            pixel[3] = if index == 0 { 0 } else { 255 };
        }
        quantize_rgb(&mut pixels, 16);
        let frame = GifFrame::from_rgba_speed(4, 4, &mut pixels, 10);
        assert!(frame.palette.unwrap().len() / 3 <= 16);
    }

    #[test]
    fn existing_output_gets_a_non_overwriting_name() {
        let directory =
            std::env::temp_dir().join(format!("image-converter-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let existing = directory.join("photo.png");
        fs::write(&existing, b"preserve").unwrap();

        assert_eq!(
            available_output_path(&existing),
            directory.join("photo (2).png")
        );
        assert_eq!(fs::read(&existing).unwrap(), b"preserve");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn encodes_all_supported_formats_and_keeps_multiple_ico_sizes() {
        let directory =
            std::env::temp_dir().join(format!("image-converter-formats-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let input = directory.join("source.png");
        let source = RgbaImage::from_pixel(32, 24, image::Rgba([120, 40, 200, 255]));
        DynamicImage::ImageRgba8(source).save(&input).unwrap();

        for format in OutputFormat::ALL {
            let output = directory.join(format!("result.{}", format.extension()));
            let options = ConversionOptions {
                format,
                jpeg_quality: 88,
                png_compression: 6,
                gif_colors: 64,
                ico_sizes: vec![16, 32, 64],
                crop: None,
                resize: None,
            };
            convert_file(&input, &output, &options).unwrap();
            image::open(&output).unwrap();
        }
        let ico = fs::read(directory.join("result.ico")).unwrap();
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 3);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn crops_and_resizes_while_preserving_aspect_ratio_when_one_dimension_is_zero() {
        let directory =
            std::env::temp_dir().join(format!("image-converter-crop-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let input = directory.join("source.png");
        let output = directory.join("result.png");
        RgbaImage::from_pixel(20, 10, image::Rgba([120, 40, 200, 255]))
            .save(&input)
            .unwrap();
        let options = ConversionOptions {
            format: OutputFormat::Png,
            jpeg_quality: 90,
            png_compression: 6,
            gif_colors: 256,
            ico_sizes: vec![16],
            crop: Some(CropOptions {
                x: 2,
                y: 1,
                width: 8,
                height: 5,
            }),
            resize: Some(ResizeOptions {
                width: 16,
                height: 0,
            }),
        };

        convert_file(&input, &output, &options).unwrap();
        assert_eq!(image::image_dimensions(&output).unwrap(), (16, 10));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn rejects_a_crop_outside_the_source_image() {
        let image = DynamicImage::ImageRgba8(RgbaImage::new(10, 10));
        let options = ConversionOptions {
            format: OutputFormat::Png,
            jpeg_quality: 90,
            png_compression: 6,
            gif_colors: 256,
            ico_sizes: vec![16],
            crop: Some(CropOptions {
                x: 8,
                y: 0,
                width: 4,
                height: 4,
            }),
            resize: None,
        };

        assert!(process_image(image, &options).is_err());
    }
}
