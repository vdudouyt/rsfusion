
pub struct ImageData<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a mut [u8],
}

pub struct ImageBuffer {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    dirty: bool,
}

impl ImageBuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![0u8; (width as usize) * (height as usize) * 4],
            dirty: true,
        }
    }

    pub fn update(&mut self, f: impl FnOnce(&mut ImageData)) {
        let mut data = ImageData {
            width: self.width,
            height: self.height,
            rgba: &mut self.rgba,
        };
        f(&mut data);
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

impl Default for ImageBuffer {
    fn default() -> Self {
        Self::new(1, 1)
    }
}
