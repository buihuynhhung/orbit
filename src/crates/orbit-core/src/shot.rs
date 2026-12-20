//! One display's picture and the pure operations on it (crop, shrink, PNG). Shared by the Windows and Linux layers.

/// One display's picture in real pixels, RGBA.
#[derive(Clone)]
pub struct Shot {
    /// Position and size of the display on the virtual screen, physical pixels.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub rgba: Vec<u8>,
}

impl Shot {
    /// The area (in image pixels) as a new picture. None if it is empty or outside the image.
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Option<Shot> {
        if w == 0 || h == 0 || x + w > self.width || y + h > self.height {
            return None;
        }
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let start = ((row * self.width + x) * 4) as usize;
            out.extend_from_slice(&self.rgba[start..start + (w * 4) as usize]);
        }
        Some(Shot {
            x: self.x + x as i32,
            y: self.y + y as i32,
            width: w,
            height: h,
            scale: self.scale,
            rgba: out,
        })
    }

    pub fn to_png(&self) -> Option<Vec<u8>> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut out,
            &self.rgba,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .ok()?;
        Some(out.into_inner())
    }
}

impl Shot {
    /// Shrinks to `max_side` on the longest side, aspect kept, for sending to a model. A smaller picture is returned unchanged.
    pub fn shrink(&self, max_side: u32) -> Shot {
        let (w, h) = (self.width, self.height);
        let k = (max_side as f64 / w.max(h) as f64).min(1.0);
        if k >= 1.0 {
            return self.clone();
        }
        let (nw, nh) = (
            ((w as f64 * k).round() as u32).max(1),
            ((h as f64 * k).round() as u32).max(1),
        );
        let Some(img) = image::RgbaImage::from_raw(w, h, self.rgba.clone()) else {
            return self.clone();
        };
        let small = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
        Shot {
            x: self.x,
            y: self.y,
            width: nw,
            height: nh,
            scale: self.scale,
            rgba: small.into_raw(),
        }
    }
}

/// A rectangle on the virtual screen, physical pixels: left, top, right, bottom.
pub type Area = (i32, i32, i32, i32);

/// Fork (FK-10): the picture of one window for the companion panel. Takes the display that holds most of `window` (the
/// first display when the window is unknown), keeps only the window's part of it, paints Orbit's own windows in `hide`
/// grey so the panel and the character never reach the model, and shrinks it to `max_side`. None when nothing is left.
pub fn window_shot(
    shots: &[Shot],
    window: Option<Area>,
    hide: &[Area],
    max_side: u32,
) -> Option<Shot> {
    let bounds = |s: &Shot| -> Area { (s.x, s.y, s.x + s.width as i32, s.y + s.height as i32) };
    let overlap = |a: Area, b: Area| -> Option<Area> {
        let r = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
        (r.0 < r.2 && r.1 < r.3).then_some(r)
    };
    let size = |r: Area| (r.2 - r.0) as i64 * (r.3 - r.1) as i64;
    let (shot, part) = match window {
        Some(w) => shots
            .iter()
            .filter_map(|s| overlap(bounds(s), w).map(|r| (s, r)))
            .max_by_key(|(_, r)| size(*r))?,
        None => shots.first().map(|s| (s, bounds(s)))?,
    };
    let mut out = shot.crop(
        (part.0 - shot.x) as u32,
        (part.1 - shot.y) as u32,
        (part.2 - part.0) as u32,
        (part.3 - part.1) as u32,
    )?;
    for h in hide {
        if let Some(r) = overlap(part, *h) {
            for y in (r.1 - out.y)..(r.3 - out.y) {
                let row = (y as u32 * out.width) as usize;
                for x in (r.0 - out.x)..(r.2 - out.x) {
                    let i = (row + x as usize) * 4;
                    out.rgba[i..i + 4].copy_from_slice(&[128, 128, 128, 255]);
                }
            }
        }
    }
    Some(out.shrink(max_side))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot() -> Shot {
        // 4x2 image, pixel value = index
        let rgba: Vec<u8> = (0..8u8).flat_map(|i| [i, i, i, 255]).collect();
        Shot {
            x: 100,
            y: 50,
            width: 4,
            height: 2,
            scale: 1.0,
            rgba,
        }
    }

    #[test]
    fn crop_takes_the_requested_pixels_and_moves_the_origin() {
        let c = shot().crop(1, 1, 2, 1).unwrap();
        assert_eq!((c.x, c.y, c.width, c.height), (101, 51, 2, 1));
        assert_eq!(c.rgba, vec![5, 5, 5, 255, 6, 6, 6, 255]);
    }

    #[test]
    fn crop_outside_the_image_is_refused() {
        assert!(shot().crop(3, 0, 2, 1).is_none());
        assert!(shot().crop(0, 0, 0, 1).is_none());
    }

    #[test]
    fn shrinking_keeps_the_aspect_and_never_enlarges() {
        let big = Shot {
            x: 0,
            y: 0,
            width: 400,
            height: 200,
            scale: 1.0,
            rgba: vec![255; 400 * 200 * 4],
        };
        let s = big.shrink(100);
        assert_eq!((s.width, s.height), (100, 50));
        assert_eq!(s.rgba.len(), 100 * 50 * 4);
        assert_eq!(big.shrink(1000).width, 400);
    }

    fn display(x: i32, w: u32) -> Shot {
        Shot {
            x,
            y: 0,
            width: w,
            height: 10,
            scale: 1.0,
            rgba: vec![9; (w * 10 * 4) as usize],
        }
    }

    #[test]
    fn window_shot_keeps_the_window_on_the_display_that_holds_most_of_it() {
        let shots = [display(0, 20), display(20, 20)];
        let s = window_shot(&shots, Some((15, 2, 35, 8)), &[], 1600).unwrap();
        assert_eq!((s.x, s.y, s.width, s.height), (20, 2, 15, 6));
        // Off every display, or nothing captured: no picture.
        assert!(window_shot(&shots, Some((50, 0, 60, 5)), &[], 1600).is_none());
        assert!(window_shot(&[], None, &[], 1600).is_none());
        // Unknown window: the first display, whole.
        assert_eq!(window_shot(&shots, None, &[], 1600).unwrap().width, 20);
    }

    #[test]
    fn window_shot_paints_orbit_windows_grey() {
        let s = window_shot(
            &[display(0, 20)],
            Some((0, 0, 10, 10)),
            &[(8, 8, 30, 30)],
            1600,
        )
        .unwrap();
        let px = |x: u32, y: u32| s.rgba[((y * s.width + x) * 4) as usize];
        assert_eq!(px(9, 9), 128);
        assert_eq!(px(8, 8), 128);
        assert_eq!(px(7, 9), 9);
        assert_eq!(px(9, 7), 9);
    }

    #[test]
    fn png_has_the_png_signature() {
        let p = shot().to_png().unwrap();
        assert_eq!(&p[..4], &[0x89, b'P', b'N', b'G']);
    }
}
