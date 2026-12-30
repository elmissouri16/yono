//! Yono's face in the menu bar: the cloud of the app icon, drawn small.

use rune::TrayIcon;
use std::f32::consts::TAU;

/// Two pixels to a point, the height of the menu bar.
const SIZE: usize = 44;
/// The cloud is these circles together: x, y and radius.
const PUFFS: [(f32, f32, f32); 7] =
    [CURL, (9.5, 28.0, 8.5), (34.5, 28.0, 8.5), (16.0, 33.5, 8.5), (28.0, 33.5, 8.5), (13.0, 21.5, 7.0), (22.0, 30.0, 12.0)];
/// The one on top, with the swirl.
const CURL: (f32, f32, f32) = (27.0, 11.5, 10.5);
const LINE: f32 = 2.8;
const EYES: [f32; 2] = [15.5, 28.0];
const EYES_Y: f32 = 28.0;
const MOUTH: (f32, f32) = (22.0, 31.8);

/// `pill::VOICE`, in sRGB as the others.
const VOICE: [f32; 3] = [88.0, 216.0, 174.0];
/// From the app icon.
const WHITE: [f32; 3] = [255.0; 3];
const INK: [f32; 3] = [22.0, 26.0, 40.0];

/// An outline that macOS tints for the menu bar. While listening, the cloud opens its mouth, in colour, on a bright badge
/// that can't be missed.
pub fn icon(listening: bool) -> TrayIcon {
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels(listening)).template(!listening)
}

fn pixels(listening: bool) -> Vec<u8> {
    let middle = SIZE as f32 / 2.0;
    // Smaller, to leave some green around it.
    let scale = if listening { 0.84 } else { 1.0 };
    let covered = |distance: f32| (0.5 - distance * scale).clamp(0.0, 1.0);
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % SIZE) as f32 + 0.5 - middle, (i / SIZE) as f32 + 0.5 - middle);
        let (cloud, line) = distances(x / scale + middle, y / scale + middle, listening);
        let line = covered(line);
        if listening {
            let mut color = VOICE;
            for (paint, amount) in [(WHITE, covered(cloud)), (INK, line)] {
                for (value, paint) in color.iter_mut().zip(paint) {
                    *value += (paint - *value) * amount;
                }
            }
            for (value, color) in pixel.iter_mut().zip(color) {
                *value = color as u8;
            }
            let badge = (x.abs() - 11.0).max(0.0).hypot((y.abs() - 11.0).max(0.0)) - 11.0;
            pixel[3] = ((0.5 - badge).clamp(0.0, 1.0) * 255.0) as u8;
        } else {
            pixel[3] = (line * 255.0) as u8;
        }
    }
    pixels
}

/// How far this point is outside the cloud, and outside its lines. Negative: inside.
fn distances(x: f32, y: f32, talking: bool) -> (f32, f32) {
    let circle = |(cx, cy, radius): (f32, f32, f32)| (x - cx).hypot(y - cy) - radius;
    let cloud = PUFFS.map(circle).into_iter().fold(f32::MAX, f32::min);
    // About right near the edge, and that is what counts.
    let oval = |(cx, cy): (f32, f32), (w, h): (f32, f32)| (((x - cx) / w).hypot((y - cy) / h) - 1.0) * w.min(h);
    let mouth = oval(MOUTH, if talking { (4.0, 5.0) } else { (3.6, 3.8) }).max(MOUTH.1 - y);
    let eyes = EYES.map(|eye| oval((eye, EYES_Y), (2.1, 3.2)));
    let mut line = cloud.max(-LINE - cloud).min(mouth).min(eyes[0]).min(eyes[1]);
    if circle(CURL) < 0.0 {
        const STEPS: u8 = 48;
        for step in 0..=STEPS {
            let along = f32::from(step) / f32::from(STEPS);
            let (angle, radius) = (0.9 + 1.05 * TAU * along, 9.0 - 8.1 * along.powf(0.7));
            line = line.min((x - CURL.0 - radius * angle.cos()).hypot(y - CURL.1 - radius * angle.sin()) - 1.2);
        }
    }
    (cloud, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_has_a_face_and_a_badge_while_listening() {
        let at = |pixels: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&pixels[(y * SIZE + x) * 4..][..4]).unwrap();
        let (resting, listening) = (pixels(false), pixels(true));
        // An eye, the cheek beside it, and the badge.
        assert_eq!([at(&resting, 15, 27)[3], at(&resting, 9, 28)[3], at(&resting, 1, 1)[3]], [255, 0, 0]);
        assert_eq!(at(&listening, 11, 27), [255; 4]);
        assert_eq!(at(&listening, 22, 1), [88, 216, 174, 255]);
        assert_eq!(at(&listening, 0, 0)[3], 0);
    }
}
