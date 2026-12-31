//! The head unit's own screen: one button that leads back to the phone.
//!
//! Responsibilities: where the button lies and what its picture is.
//!
//! Does not own: when this screen is shown (see `thread`).
//!
//! Dependencies: `sdl2`.
//!
//! Constraints: drawn with rectangles only, so that no font or image is needed.
//! The picture, a car on a small screen, is this project's own.

use sdl2::pixels::Color;
use sdl2::rect::{Point, Rect};
use sdl2::render::WindowCanvas;

/// Parts of the button's side that the picture is measured in.
const GRID: u32 = 100;
/// The button's side is the shorter side of the window divided by this.
const BUTTON_PARTS: u32 = 3;
/// Colour of the screen around the button.
const BACKGROUND: Color = Color::RGB(16, 18, 22);
/// Colour of the button.
const BUTTON: Color = Color::RGB(38, 110, 220);
/// Colour of the picture on the button.
const PICTURE: Color = Color::RGB(255, 255, 255);
/// The picture: left, top, width and height of each part, in [`GRID`] parts of
/// the button.
const PARTS: [(u32, u32, u32, u32); 9] = [
    // The frame of the small screen: top, bottom, left and right, and its foot.
    (12, 16, 76, 6),
    (12, 68, 76, 6),
    (12, 16, 6, 58),
    (82, 16, 6, 58),
    (36, 80, 28, 6),
    // The car seen from the front: roof, body and two wheels.
    (36, 30, 28, 14),
    (28, 42, 44, 16),
    (30, 56, 10, 7),
    (60, 56, 10, 7),
];

/// Returns where the button lies in a window of `window` pixels: a square in
/// the middle.
fn button(window: (u32, u32)) -> Rect {
    let side = (window.0.min(window.1) / BUTTON_PARTS).max(1);
    let corner = |length: u32| i32::try_from(length.saturating_sub(side) / 2).unwrap_or(0);
    Rect::new(corner(window.0), corner(window.1), side, side)
}

/// Returns whether `x`, `y` of a window of `window` pixels is on the button.
pub(crate) fn on_button(window: (u32, u32), x: i32, y: i32) -> bool {
    button(window).contains_point(Point::new(x, y))
}

/// Draws the screen on `canvas` of `window` pixels.
///
/// # Errors
///
/// The reason SDL gives.
pub(crate) fn draw(canvas: &mut WindowCanvas, window: (u32, u32)) -> Result<(), String> {
    let button = button(window);
    canvas.set_draw_color(BACKGROUND);
    canvas.clear();
    canvas.set_draw_color(BUTTON);
    canvas.fill_rect(button)?;
    canvas.set_draw_color(PICTURE);
    let scaled = |parts: u32| parts * button.width() / GRID;
    let from = |origin: i32, parts: u32| origin + i32::try_from(scaled(parts)).unwrap_or(0);
    for (left, top, width, height) in PARTS {
        canvas.fill_rect(Rect::new(
            from(button.x(), left),
            from(button.y(), top),
            scaled(width),
            scaled(height),
        ))?;
    }
    canvas.present();
    Ok(())
}
