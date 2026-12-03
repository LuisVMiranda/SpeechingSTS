use image::RgbImage;

pub const PREVIEW_EDGE: u32 = 2048;
pub const MAX_JPEG_BYTES: usize = 1024 * 1024;
pub const CAPTURE_ERROR: &str = "Could not capture the selected display.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    primary: bool,
    device: [u16; 32],
}

#[cfg(test)]
impl Display {
    pub fn synthetic(width: u32, height: u32) -> Self {
        Self {
            x: -1920,
            y: 0,
            width,
            height,
            primary: false,
            device: [0; 32],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Crop {
    pub const FULL: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 1.0,
        bottom: 1.0,
    };

    pub fn between(start: [f32; 2], end: [f32; 2]) -> Option<Self> {
        let [a, b] = start.map(|v| v.clamp(0.0, 1.0));
        let [c, d] = end.map(|v| v.clamp(0.0, 1.0));
        let crop = Self {
            left: a.min(c),
            top: b.min(d),
            right: a.max(c),
            bottom: b.max(d),
        };
        (crop.right - crop.left >= 0.01 && crop.bottom - crop.top >= 0.01).then_some(crop)
    }

    fn rect(self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let left = (self.left * width as f32).floor() as u32;
        let top = (self.top * height as f32).floor() as u32;
        let right = ((self.right * width as f32).ceil() as u32).min(width);
        let bottom = ((self.bottom * height as f32).ceil() as u32).min(height);
        (
            left,
            top,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        )
    }

    pub fn output_size(self, width: u32, height: u32, max_edge: u32) -> (u32, u32) {
        let (_, _, w, h) = self.rect(width, height);
        fit(w, h, max_edge)
    }
}

fn fit(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let scale = f64::from(max_edge) / f64::from(w.max(h).max(1));
    let scale = scale.min(1.0);
    (
        ((f64::from(w) * scale).round() as u32).max(1),
        ((f64::from(h) * scale).round() as u32).max(1),
    )
}

pub fn encode(image: &RgbImage) -> Result<Vec<u8>, &'static str> {
    let mut output = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 82)
        .encode_image(image)
        .map_err(|_| CAPTURE_ERROR)?;
    if output.len() > MAX_JPEG_BYTES {
        return Err("Screen frame is too large. Choose a smaller output size.");
    }
    Ok(output)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        mem::size_of,
        ptr::{null, null_mut},
    };
    use windows_sys::core::BOOL;
    use windows_sys::Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
            GdiFlush, GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, SetStretchBltMode,
            StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE,
            HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFOEXW, SRCCOPY,
        },
    };

    pub fn displays() -> Vec<Display> {
        unsafe extern "system" fn read(
            monitor: HMONITOR,
            _: HDC,
            _: *mut RECT,
            data: LPARAM,
        ) -> BOOL {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } != 0 {
                let r = info.monitorInfo.rcMonitor;
                if r.right > r.left && r.bottom > r.top {
                    let list = unsafe { &mut *(data as *mut Vec<Display>) };
                    list.push(Display {
                        x: r.left,
                        y: r.top,
                        width: (r.right - r.left) as u32,
                        height: (r.bottom - r.top) as u32,
                        primary: info.monitorInfo.dwFlags & 1 != 0,
                        device: info.szDevice,
                    });
                }
            }
            1
        }
        let mut list = Vec::<Display>::new();
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(read),
                &mut list as *mut _ as LPARAM,
            )
        };
        list.sort_by_key(|d| (!d.primary, d.x, d.y, d.device));
        list
    }

    struct Capture {
        source: HDC,
        target: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            unsafe {
                if !self.previous.is_null() {
                    SelectObject(self.target, self.previous);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                if !self.target.is_null() {
                    DeleteDC(self.target);
                }
                if !self.source.is_null() {
                    ReleaseDC(null_mut(), self.source);
                }
            }
        }
    }

    pub fn capture(display: Display, crop: Crop, max_edge: u32) -> Result<RgbImage, &'static str> {
        if !displays().contains(&display) {
            return Err("The selected display changed. Open screen sharing again.");
        }
        let (x, y, w, h) = crop.rect(display.width, display.height);
        let (out_w, out_h) = fit(w, h, max_edge.min(PREVIEW_EDGE));
        if w == 0 || h == 0 {
            return Err(CAPTURE_ERROR);
        }
        let mut dc = Capture {
            source: null_mut(),
            target: null_mut(),
            bitmap: null_mut(),
            previous: null_mut(),
        };
        unsafe {
            dc.source = GetDC(null_mut());
            if dc.source.is_null() {
                return Err(CAPTURE_ERROR);
            }
            dc.target = CreateCompatibleDC(dc.source);
            if dc.target.is_null() {
                return Err(CAPTURE_ERROR);
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: out_w as i32,
                    biHeight: -(out_h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = null_mut();
            dc.bitmap =
                CreateDIBSection(dc.source, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dc.bitmap.is_null() || bits.is_null() {
                return Err(CAPTURE_ERROR);
            }
            let previous = SelectObject(dc.target, dc.bitmap);
            if previous.is_null() || previous as isize == -1 {
                return Err(CAPTURE_ERROR);
            }
            dc.previous = previous;
            SetStretchBltMode(dc.target, HALFTONE);
            if StretchBlt(
                dc.target,
                0,
                0,
                out_w as i32,
                out_h as i32,
                dc.source,
                display.x + x as i32,
                display.y + y as i32,
                w as i32,
                h as i32,
                SRCCOPY | CAPTUREBLT,
            ) == 0
                || GdiFlush() == 0
            {
                return Err(CAPTURE_ERROR);
            }
            let pixels =
                std::slice::from_raw_parts(bits.cast::<u8>(), out_w as usize * out_h as usize * 4);
            let rgb = pixels
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
                .collect();
            RgbImage::from_raw(out_w, out_h, rgb).ok_or(CAPTURE_ERROR)
        }
    }
}

#[cfg(windows)]
pub use windows::{capture, displays};

#[cfg(not(windows))]
pub fn displays() -> Vec<Display> {
    Vec::new()
}
#[cfg(not(windows))]
pub fn capture(_: Display, _: Crop, _: u32) -> Result<RgbImage, &'static str> {
    Err(CAPTURE_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resized_frames_keep_the_requested_source_area_and_aspect_ratio() {
        assert_eq!(Crop::FULL.rect(1920, 1080), (0, 0, 1920, 1080));
        assert_eq!(Crop::FULL.output_size(1920, 1080, 1280), (1280, 720));
        let crop = Crop::between([1.2, 1.0], [0.5, -0.1]).unwrap();
        assert_eq!(crop.rect(1920, 1080), (960, 0, 960, 1080));
        assert_eq!(crop.output_size(1920, 1080, 540), (480, 540));
    }
}
