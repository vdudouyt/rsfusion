//! PNG decoding for the embedded icon table.
//!
//! Win32 has no PNG decoder of its own and the framework's icons are PNG bytes
//! compiled into the binary, so the port decodes them with the `png` crate and
//! builds a 32-bpp DIB. Icons become `HICON`s through `CreateIconIndirect`; the
//! image widget keeps the DIB and alpha-blends it.

use windows::Win32::Foundation::TRUE;
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

/// A decoded image, always 8-bit BGRA.
pub struct Rgba {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

impl Rgba {
    /// Decode a PNG, normalising palette/grey/16-bit input to 8-bit RGBA and
    /// then swapping to the BGRA byte order GDI expects.
    pub fn from_png(bytes: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        if info.width == 0 || info.height == 0 {
            return None;
        }
        let pixels = match info.color_type {
            png::ColorType::Rgba => {
                let mut out = buf[..info.buffer_size()].to_vec();
                for px in out.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                out
            }
            png::ColorType::Rgb => {
                let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
                for px in buf[..info.buffer_size()].chunks_exact(3) {
                    out.extend_from_slice(&[px[2], px[1], px[0], 0xff]);
                }
                out
            }
            png::ColorType::GrayscaleAlpha => {
                let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
                for px in buf[..info.buffer_size()].chunks_exact(2) {
                    let g = px[0];
                    out.extend_from_slice(&[g, g, g, px[1]]);
                }
                out
            }
            png::ColorType::Grayscale => {
                let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
                for &g in &buf[..info.buffer_size()] {
                    out.extend_from_slice(&[g, g, g, 0xff]);
                }
                out
            }
            png::ColorType::Indexed => return None,
        };
        Some(Self {
            width: info.width as i32,
            height: info.height as i32,
            pixels,
        })
    }

    /// A top-down 32-bpp DIB holding the pixels. The caller owns the bitmap.
    pub fn to_dib(&self) -> Option<HBITMAP> {
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width,
            biHeight: -self.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (self.width * self.height * 4) as u32,
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap =
            unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()? };
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
            return None;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(self.pixels.as_ptr(), bits as *mut u8, self.pixels.len());
        }
        Some(bitmap)
    }

    /// A DIB with premultiplied alpha, the form GDI's `AlphaBlend` expects.
    pub fn to_premultiplied_dib(&self) -> Option<HBITMAP> {
        let mut pixels = self.pixels.clone();
        for px in pixels.chunks_exact_mut(4) {
            let a = px[3] as u16;
            px[0] = (px[0] as u16 * a / 255) as u8;
            px[1] = (px[1] as u16 * a / 255) as u8;
            px[2] = (px[2] as u16 * a / 255) as u8;
        }
        let copy = Rgba {
            width: self.width,
            height: self.height,
            pixels,
        };
        copy.to_dib()
    }

    /// An `HICON` with alpha. The caller owns it and destroys it with
    /// [`destroy_icon`].
    pub fn to_icon(&self) -> Option<HICON> {
        let color = self.to_dib()?;
        // A monochrome mask is still required by the API. An all-zero mask plus
        // an alpha channel makes the icon use its alpha, which is what the PNGs
        // carry.
        let mask = unsafe { CreateBitmap(self.width, self.height, 1, 1, None) };
        if mask.0.is_null() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(color.0));
            }
            return None;
        }
        let info = ICONINFO {
            fIcon: TRUE,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = unsafe { CreateIconIndirect(&info) }.ok();
        unsafe {
            let _ = DeleteObject(HGDIOBJ(mask.0));
            let _ = DeleteObject(HGDIOBJ(color.0));
        }
        icon
    }
}

pub unsafe fn destroy_icon(icon: HICON) {
    if !icon.0.is_null() {
        let _ = DestroyIcon(icon);
    }
}

pub unsafe fn destroy_bitmap(bitmap: HBITMAP) {
    if !bitmap.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
    }
}
