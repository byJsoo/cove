use std::fs;
use std::path::Path;

use libwebp_sys::{VP8StatusCode, WEBP_CSP_MODE, WebPDecode, WebPDecoderConfig, WebPFreeDecBuffer};

pub fn decode_scaled_width_rgba(
    path: &Path,
    target_width: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;

    unsafe {
        let mut config =
            WebPDecoderConfig::new().map_err(|()| "init decoder config".to_string())?;
        config.options.use_scaling = 1;
        config.options.scaled_width = target_width as i32;
        config.options.scaled_height = 0;
        config.output.colorspace = WEBP_CSP_MODE::MODE_RGBA;

        let status = WebPDecode(bytes.as_ptr(), bytes.len(), &mut config);
        if status != VP8StatusCode::VP8_STATUS_OK {
            WebPFreeDecBuffer(&mut config.output);
            return Err(format!("webp decode {}: {status:?}", path.display()));
        }

        let width = config.output.width.max(0) as u32;
        let height = config.output.height.max(0) as u32;
        let rgba = config.output.u.RGBA;
        if rgba.rgba.is_null() || width == 0 || height == 0 || rgba.stride <= 0 {
            WebPFreeDecBuffer(&mut config.output);
            return Err(format!("webp decode {} produced no pixels", path.display()));
        }

        let row_len = width as usize * 4;
        let stride = rgba.stride as usize;
        let required = (height as usize - 1) * stride + row_len;
        if rgba.size < required {
            WebPFreeDecBuffer(&mut config.output);
            return Err(format!(
                "webp decode {} produced a short pixel buffer",
                path.display()
            ));
        }
        let mut pixels = vec![0_u8; row_len * height as usize];
        for row in 0..height as usize {
            let source = rgba.rgba.add(row * stride);
            let destination = pixels[row * row_len..(row + 1) * row_len].as_mut_ptr();
            std::ptr::copy_nonoverlapping(source, destination, row_len);
        }
        WebPFreeDecBuffer(&mut config.output);

        Ok((width, height, pixels))
    }
}
