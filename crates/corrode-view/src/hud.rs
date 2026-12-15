//! The bars around the picture: the timeline, the buttons and the words.
//!
//! Everything is drawn into an ordinary picture with the same letters the
//! animatic's burn-in uses, so it looks the same on every platform and
//! needs no fonts.

use corrode_core::frame::Frame;
use corrode_film::burnin::{draw_text, text_width};

use crate::player::{Action, Block, Card, Readout};

/// A rectangle of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && y >= f64::from(self.y)
            && x < f64::from(self.x + self.width)
            && y < f64::from(self.y + self.height)
    }
}

/// A button and what pressing it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub place: Rect,
    pub action: Action,
    pub label: &'static str,
}

/// What a press at some point of the window is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Button(Action),
    /// On the timeline, at this frame.
    Timeline(u64),
    Picture,
    Nothing,
}

/// Where everything is in a window of some size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    /// Pixels to each dot of a letter.
    pub scale: u32,
    /// Where the picture goes.
    pub picture: Rect,
    /// The bars, when they are shown.
    pub top: Option<Rect>,
    pub bottom: Option<Rect>,
    pub timeline: Option<Rect>,
    /// The line of words under the timeline.
    pub words: Option<Rect>,
    pub buttons: Vec<Button>,
}

const BUTTONS: [(&str, Action); 8] = [
    ("PREV", Action::PreviousShot),
    ("PLAY", Action::PlayPause),
    ("NEXT", Action::NextShot),
    ("CAM", Action::Camera),
    ("REF", Action::Overlay),
    ("RENDER", Action::Renderer),
    ("NOTE", Action::Note),
    ("OPEN", Action::Open),
];

/// The largest rectangle of a shape that fits in another, in its middle.
fn fitted(room: Rect, aspect: Option<f32>) -> Rect {
    let Some(aspect) = aspect.filter(|aspect| *aspect > 0.0) else {
        return room;
    };
    if room.width == 0 || room.height == 0 {
        return room;
    }
    let (mut width, mut height) = (room.width, room.height);
    if room.width as f32 > room.height as f32 * aspect {
        width = ((room.height as f32 * aspect).round() as u32).clamp(1, room.width);
    } else {
        height = ((room.width as f32 / aspect).round() as u32).clamp(1, room.height);
    }
    Rect {
        x: room.x + (room.width - width) / 2,
        y: room.y + (room.height - height) / 2,
        width,
        height,
    }
}

impl Layout {
    /// Lay out a window. `aspect` is the picture's shape, if it has one;
    /// `timeline` says whether there is more than one frame to move
    /// through; with `bars` false the picture has the window to itself.
    pub fn new(width: u32, height: u32, aspect: Option<f32>, timeline: bool, bars: bool) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let whole = Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let scale = (width.min(height) / 270).clamp(1, 8);
        let margin = 3 * scale;
        let line = 7 * scale + 2 * margin;
        let button_height = 17 * scale;
        let strip = if timeline { 12 * scale + margin } else { 0 };

        // Buttons as wide as their words, in a row or in as many as it
        // takes.
        let shown: Vec<_> = BUTTONS
            .iter()
            .filter(|(_, action)| {
                timeline
                    || !matches!(
                        action,
                        Action::PreviousShot
                            | Action::PlayPause
                            | Action::NextShot
                            | Action::Overlay
                            | Action::Note
                    )
            })
            .collect();
        let wide = |label: &str| text_width(label, scale) + 4 * margin;
        let widest = shown.iter().map(|(label, _)| wide(label)).max();
        let needed = widest.unwrap_or(0) + 2 * margin;
        // Where each goes: how far along, and in which row.
        let (mut x, mut row) = (margin, 0);
        let mut places = Vec::new();
        for (label, _) in &shown {
            if x > margin && x + wide(label) + margin > width {
                (x, row) = (margin, row + 1);
            }
            places.push((x, row));
            x += wide(label) + margin;
        }
        let bottom_height = strip + line + (row + 1) * (button_height + margin);

        // Too small a window for the bars keeps just the picture.
        if !bars || height < line + bottom_height + 40 || width < needed {
            return Self {
                width,
                height,
                scale,
                picture: fitted(whole, aspect),
                top: None,
                bottom: None,
                timeline: None,
                words: None,
                buttons: Vec::new(),
            };
        }

        let top = Rect {
            height: line,
            ..whole
        };
        let bottom = Rect {
            y: height - bottom_height,
            height: bottom_height,
            ..whole
        };
        let timeline = timeline.then_some(Rect {
            x: margin,
            y: bottom.y + margin,
            width: width - 2 * margin,
            height: 12 * scale,
        });
        let words = Rect {
            x: margin,
            y: bottom.y + strip,
            width: width - 2 * margin,
            height: line,
        };
        let buttons = shown
            .iter()
            .zip(places)
            .map(|(&&(label, action), (x, row))| Button {
                place: Rect {
                    x,
                    y: words.y + line + row * (button_height + margin),
                    width: wide(label),
                    height: button_height,
                },
                action,
                label,
            })
            .collect();
        let room = Rect {
            x: 0,
            y: line,
            width,
            height: height - line - bottom_height,
        };
        Self {
            width,
            height,
            scale,
            picture: fitted(room, aspect),
            top: Some(top),
            bottom: Some(bottom),
            timeline,
            words: Some(words),
            buttons,
        }
    }

    /// The frame under a point of the timeline, or nearest to it.
    pub fn frame_at(&self, x: f64, total: u64) -> u64 {
        let Some(bar) = self.timeline else {
            return 0;
        };
        let along = ((x - f64::from(bar.x)) / f64::from(bar.width.max(1))).clamp(0.0, 1.0);
        ((along * total as f64) as u64).min(total.saturating_sub(1))
    }

    /// Where a card goes: at the foot of the room between the bars. Also
    /// the first of its lines to show, and how many there is room for.
    fn card_place(&self, card: &Card) -> Option<(Rect, usize, usize)> {
        let (top, bottom) = (self.top?, self.bottom?);
        let margin = 3 * self.scale;
        let line = 11 * self.scale;
        let room = bottom.y - top.height;
        let extra = 1 + u32::from(!card.help.is_empty());
        let fits = (room.saturating_sub(4 * margin) / line).saturating_sub(extra) as usize;
        let count = card.lines.len().min(fits);
        if count == 0 {
            return None;
        }
        let first = card
            .chosen
            .map_or(0, |chosen| chosen.saturating_sub(count / 2))
            .min(card.lines.len() - count);
        let height = (count as u32 + extra) * line + 2 * margin;
        let place = Rect {
            x: margin,
            y: bottom.y - margin - height,
            width: self.width - 2 * margin,
            height,
        };
        Some((place, first, count))
    }

    /// The line of a list at a point. `None` if the point is off the list.
    pub fn line_at(&self, card: &Card, x: f64, y: f64) -> Option<usize> {
        let (place, first, count) = self.card_place(card)?;
        if card.chosen.is_none() || !place.contains(x, y) {
            return None;
        }
        let down = (y as u32).checked_sub(place.y + (3 + 11) * self.scale)?;
        let line = (down / (11 * self.scale)) as usize;
        (line < count).then_some(first + line)
    }

    /// What is at a point of the window.
    pub fn hit(&self, x: f64, y: f64, total: u64) -> Hit {
        if let Some(button) = self.buttons.iter().find(|b| b.place.contains(x, y)) {
            return Hit::Button(button.action);
        }
        if let Some(bar) = self.timeline {
            // Easier to catch than it is tall.
            let reach = f64::from(2 * self.scale);
            if x >= f64::from(bar.x)
                && x < f64::from(bar.x + bar.width)
                && y >= f64::from(bar.y) - reach
                && y < f64::from(bar.y + bar.height) + reach
            {
                return Hit::Timeline(self.frame_at(x, total));
            }
        }
        let on_bar = |bar: &Option<Rect>| bar.is_some_and(|bar| bar.contains(x, y));
        if on_bar(&self.top) || on_bar(&self.bottom) {
            return Hit::Nothing;
        }
        if self.picture.contains(x, y) {
            Hit::Picture
        } else {
            Hit::Nothing
        }
    }
}

const BAR: [u8; 3] = [24, 25, 28];
const WORDS: [u8; 3] = [225, 225, 225];
const QUIET: [u8; 3] = [150, 152, 158];
const BUTTON: [u8; 3] = [58, 60, 68];
const LIT: [u8; 3] = [214, 150, 50];
const WARNING: [u8; 3] = [240, 170, 80];

fn fill(frame: &mut Frame, place: Rect, color: [u8; 3]) {
    let right = (place.x + place.width).min(frame.width);
    let bottom = (place.y + place.height).min(frame.height);
    for y in place.y.min(bottom)..bottom {
        let row = y as usize * frame.width as usize;
        for x in place.x.min(right)..right {
            let at = (row + x as usize) * 4;
            frame.rgba[at..at + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
}

/// Text broken into lines that fit a width, between words where it can be.
fn wrapped(text: &str, scale: u32, width: u32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let fits = fitting(rest, scale, width);
        if fits.is_empty() {
            break;
        }
        let end = match fits.rfind(' ') {
            Some(space) if fits.len() < rest.len() && !rest[fits.len()..].starts_with(' ') => {
                space + 1
            }
            _ => fits.len(),
        };
        lines.push(rest[..end].trim_end().to_owned());
        rest = rest[end..].trim_start();
    }
    lines
}

/// Draw words in a box over the picture.
fn draw_card(frame: &mut Frame, layout: &Layout, card: &Card) {
    let scale = layout.scale;
    let margin = 3 * scale;
    let width = layout.width.saturating_sub(4 * margin);
    let mut card = card.clone();
    if card.chosen.is_none() {
        // Words to read go onto as many lines as they need.
        card.lines = card
            .lines
            .iter()
            .flat_map(|line| wrapped(line, scale, width))
            .collect();
    }
    let Some((place, first, count)) = layout.card_place(&card) else {
        return;
    };
    fill(frame, place, BAR);
    let x = i64::from(place.x + margin);
    let y = |line: usize| place.y + margin + line as u32 * 11 * scale;
    let title = fitting(&card.title, scale, width);
    draw_text(frame, x, i64::from(y(0)), scale, title, LIT);
    // The end of what is being written matters more than its start.
    let first = if card.chosen.is_none() && !card.help.is_empty() {
        card.lines.len() - count
    } else {
        first
    };
    for (row, line) in card.lines[first..first + count].iter().enumerate() {
        let is_chosen = card.chosen == Some(first + row);
        if is_chosen {
            let lit = Rect {
                y: y(row + 1) - 2 * scale,
                height: 11 * scale,
                ..place
            };
            fill(frame, lit, BUTTON);
        }
        let color = if is_chosen || card.chosen.is_none() {
            WORDS
        } else {
            QUIET
        };
        let line = fitting(line, scale, width);
        draw_text(frame, x, i64::from(y(row + 1)), scale, line, color);
    }
    let help = fitting(card.help, scale, width);
    draw_text(frame, x, i64::from(y(count + 1)), scale, help, QUIET);
}

/// Text cut short to fit a width.
fn fitting(text: &str, scale: u32, width: u32) -> &str {
    let mut end = text.len();
    while end > 0 && text_width(&text[..end], scale) > width {
        end -= 1;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
    }
    &text[..end]
}

/// Draw the bars. The picture's own area, and anything else not drawn on,
/// is left see-through.
pub fn draw(layout: &Layout, readout: &Readout, blocks: &[Block]) -> Frame {
    let mut frame = Frame::filled(layout.width, layout.height, [0, 0, 0]);
    frame.rgba.fill(0);
    let (Some(top), Some(bottom), Some(words)) = (layout.top, layout.bottom, layout.words) else {
        return frame;
    };
    let scale = layout.scale;
    let margin = 3 * scale;
    fill(&mut frame, top, BAR);
    fill(&mut frame, bottom, BAR);

    // Along the top: what this is, and anything wrong with it.
    let text_y = i64::from(top.y + margin);
    let title = fitting(&readout.title, scale, top.width / 2);
    draw_text(&mut frame, i64::from(margin), text_y, scale, title, WORDS);
    let renderer = if readout.reference_renderer {
        "REFERENCE"
    } else {
        "PREVIEW"
    };
    let right = top.width - margin - text_width(renderer, scale);
    draw_text(&mut frame, i64::from(right), text_y, scale, renderer, QUIET);
    let room = right.saturating_sub(text_width(title, scale) + 5 * margin);
    let note = fitting(&readout.note, scale, room);
    if !note.is_empty() {
        let x = right - 2 * margin - text_width(note, scale);
        draw_text(&mut frame, i64::from(x), text_y, scale, note, WARNING);
    }

    // The timeline: a block for each shot, and a line for where we are.
    if let Some(bar) = layout.timeline {
        fill(&mut frame, bar, [40, 42, 48]);
        let total = readout.total.max(1) as f64;
        let across = |at: u64| bar.x + (at as f64 / total * f64::from(bar.width)).round() as u32;
        for (index, block) in blocks.iter().enumerate() {
            let left = across(block.start);
            let right = across(block.start + u64::from(block.frames));
            let current = index == readout.block;
            let color = match (block.stub, current, index % 2 == 0) {
                (true, true, _) => [150, 104, 58],
                (true, false, _) => [96, 70, 46],
                (false, true, _) => [92, 122, 170],
                (false, false, true) => [66, 70, 80],
                (false, false, false) => [52, 55, 63],
            };
            let place = Rect {
                x: left,
                y: bar.y,
                // A hair of the bar shows between shots.
                width: right.saturating_sub(left + 1).max(1),
                height: bar.height,
            };
            fill(&mut frame, place, color);
            if text_width(&block.id, scale) + 2 * scale <= place.width {
                let y = bar.y + (bar.height - 7 * scale) / 2;
                let color = if current { WORDS } else { QUIET };
                draw_text(
                    &mut frame,
                    i64::from(left + scale),
                    i64::from(y),
                    scale,
                    &block.id,
                    color,
                );
            }
        }
        for mark in &readout.marks {
            let place = Rect {
                x: across(*mark).min(bar.x + bar.width - 3 * scale),
                y: bar.y,
                width: 3 * scale,
                height: 3 * scale,
            };
            fill(&mut frame, place, LIT);
        }
        let head = Rect {
            x: across(readout.frame).min(bar.x + bar.width - scale),
            y: bar.y.saturating_sub(scale),
            width: scale.max(2),
            height: bar.height + 2 * scale,
        };
        fill(&mut frame, head, [255, 255, 255]);
    }

    // Under it: the shot and its lens on the left, the time on the right.
    let text_y = i64::from(words.y + margin);
    let time = if readout.timecode.is_empty() {
        String::new()
    } else {
        format!("{}  F{}", readout.timecode, readout.frame)
    };
    let time_x = words.x + words.width - text_width(&time, scale);
    draw_text(&mut frame, i64::from(time_x), text_y, scale, &time, WORDS);
    let mut left = readout.shot.clone();
    if !readout.camera.is_empty() {
        if !left.is_empty() {
            left.push_str("  ");
        }
        left.push_str(&readout.camera);
    }
    if let Some(percent) = readout.overlay {
        left.push_str(&format!("  REF {percent}%"));
    }
    let room = words
        .width
        .saturating_sub(text_width(&time, scale) + 2 * margin);
    let left = fitting(&left, scale, room);
    draw_text(&mut frame, i64::from(words.x), text_y, scale, left, WORDS);

    for button in &layout.buttons {
        let lit = match button.action {
            Action::PlayPause => readout.playing,
            Action::Camera => readout.free,
            Action::Overlay => readout.overlay.is_some(),
            Action::Renderer => readout.reference_renderer,
            _ => false,
        };
        // A button with nothing to act on is drawn faint.
        let idle = button.action == Action::Overlay && !readout.has_reference;
        fill(&mut frame, button.place, if lit { LIT } else { BUTTON });
        let label = match button.action {
            Action::PlayPause if readout.playing => "STOP",
            _ => button.label,
        };
        let x = button.place.x + (button.place.width - text_width(label, scale)) / 2;
        let y = button.place.y + (button.place.height - 7 * scale) / 2;
        let color = match (lit, idle) {
            (true, _) => [20, 20, 20],
            (false, true) => [110, 112, 118],
            (false, false) => WORDS,
        };
        draw_text(&mut frame, i64::from(x), i64::from(y), scale, label, color);
    }
    if let Some(card) = &readout.card {
        draw_card(&mut frame, layout, card);
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_keeps_its_shape_between_the_bars() {
        let layout = Layout::new(1280, 720, Some(2.39), true, true);
        assert_eq!(layout.scale, 2);
        let (top, bottom) = (layout.top.unwrap(), layout.bottom.unwrap());
        let picture = layout.picture;
        assert!(picture.y >= top.height && picture.y + picture.height <= bottom.y);
        assert!((picture.width as f32 / picture.height as f32 - 2.39).abs() < 0.01);
        assert_eq!(picture.width, 1280);

        // A tall window: the picture is as wide as the window and sits
        // in the middle of the room left.
        let tall = Layout::new(1080, 2200, Some(1.5), true, true);
        assert_eq!(tall.picture.width, 1080);
        assert_eq!(tall.picture.height, 720);
        let room = tall.bottom.unwrap().y - tall.top.unwrap().height;
        assert_eq!(tall.picture.y, tall.top.unwrap().height + (room - 720) / 2);

        // No shape of its own: it fills the room.
        let scene = Layout::new(800, 600, None, false, true);
        assert_eq!(scene.picture.width, 800);
        assert_eq!(scene.picture.y, scene.top.unwrap().height);
        assert!(scene.timeline.is_none());
        assert_eq!(
            scene.buttons.iter().map(|b| b.label).collect::<Vec<_>>(),
            ["CAM", "RENDER", "OPEN"]
        );

        // Without bars, or with no room for them, it has the window.
        for layout in [
            Layout::new(1280, 720, Some(2.0), true, false),
            Layout::new(300, 90, Some(2.0), true, true),
        ] {
            assert!(layout.top.is_none() && layout.buttons.is_empty());
            assert_eq!(layout.picture.height * 2, layout.picture.width);
        }
        // Never a size of nothing.
        let none = Layout::new(0, 0, Some(2.0), true, true);
        assert!(none.picture.width >= 1 && none.picture.height >= 1);
    }

    #[test]
    fn presses_land_on_buttons_the_timeline_or_the_picture() {
        let layout = Layout::new(1280, 720, Some(2.39), true, true);
        let middle = |place: Rect| {
            (
                f64::from(place.x + place.width / 2),
                f64::from(place.y + place.height / 2),
            )
        };
        for button in &layout.buttons {
            let (x, y) = middle(button.place);
            assert_eq!(layout.hit(x, y, 100), Hit::Button(button.action));
        }
        assert_eq!(layout.buttons.len(), 8);
        // Buttons do not overlap and stay inside the window.
        for pair in layout.buttons.windows(2) {
            assert!(pair[0].place.x + pair[0].place.width < pair[1].place.x);
        }
        let last = layout.buttons[7].place;
        assert!(last.x + last.width <= 1280 && last.y + last.height <= 720);

        let bar = layout.timeline.unwrap();
        let y = f64::from(bar.y + 2);
        assert_eq!(layout.hit(f64::from(bar.x), y, 100), Hit::Timeline(0));
        assert_eq!(
            layout.hit(f64::from(bar.x + bar.width / 2), y, 100),
            Hit::Timeline(50)
        );
        assert_eq!(
            layout.hit(f64::from(bar.x + bar.width) - 0.5, y, 100),
            Hit::Timeline(99)
        );
        // Dragging off either end holds the first or last frame.
        assert_eq!(layout.frame_at(-50.0, 100), 0);
        assert_eq!(layout.frame_at(5000.0, 100), 99);

        let (x, y) = middle(layout.picture);
        assert_eq!(layout.hit(x, y, 100), Hit::Picture);
        assert_eq!(layout.hit(4.0, 4.0, 100), Hit::Nothing);
        assert_eq!(layout.hit(-1.0, 300.0, 100), Hit::Nothing);
    }

    #[test]
    fn draws_bars_and_leaves_the_picture_clear() {
        let layout = Layout::new(960, 540, Some(1.85), true, true);
        let blocks = [
            Block {
                id: "1A".into(),
                start: 0,
                frames: 60,
                stub: false,
            },
            Block {
                id: "1B".into(),
                start: 60,
                frames: 40,
                stub: true,
            },
        ];
        let readout = Readout {
            title: "DINER / SCENE 1".into(),
            shot: "1A  50MM T2.8".into(),
            timecode: "01:00:01:06".into(),
            frame: 30,
            total: 100,
            camera: "SHOT".into(),
            ..Readout::default()
        };
        let hud = draw(&layout, &readout, &blocks);
        assert_eq!((hud.width, hud.height), (960, 540));
        let alpha = |x: u32, y: u32| hud.pixel(x, y)[3];
        let picture = layout.picture;
        assert_eq!(
            alpha(
                picture.x + picture.width / 2,
                picture.y + picture.height / 2
            ),
            0
        );
        assert_eq!(alpha(picture.x, picture.y), 0);
        assert_eq!(alpha(5, 2), 255);
        assert_eq!(alpha(5, 538), 255);

        // The playhead is white, 30 frames in 100 along the bar.
        let bar = layout.timeline.unwrap();
        let head = bar.x + (0.3 * f64::from(bar.width)).round() as u32;
        assert_eq!(
            hud.pixel(head, bar.y + bar.height - 1),
            [255, 255, 255, 255]
        );
        // The current shot is blue, the stub after it brown.
        let [r, _, b, _] = hud.pixel(bar.x + bar.width / 10, bar.y + bar.height - 1);
        assert!(b > r + 40);
        let [r, _, b, _] = hud.pixel(bar.x + bar.width * 9 / 10, bar.y + bar.height - 1);
        assert!(r > b + 30);

        // What changes shows: playing lights the button.
        let playing = draw(
            &layout,
            &Readout {
                playing: true,
                ..readout.clone()
            },
            &blocks,
        );
        let play = layout.buttons[1].place;
        assert_eq!(hud.pixel(play.x + 1, play.y + 1), [58, 60, 68, 255]);
        assert_eq!(playing.pixel(play.x + 1, play.y + 1), [214, 150, 50, 255]);

        // With the bars hidden nothing is drawn at all.
        let bare = draw(
            &Layout::new(960, 540, Some(1.85), true, false),
            &readout,
            &blocks,
        );
        assert!(bare.rgba.iter().all(|value| *value == 0));
    }

    #[test]
    fn buttons_go_onto_more_rows_where_a_window_is_narrow() {
        // A phone held upright.
        let layout = Layout::new(1080, 2200, Some(2.39), true, true);
        assert_eq!(layout.buttons.len(), 8);
        let rows: Vec<u32> = layout.buttons.iter().map(|b| b.place.y).collect();
        assert!(rows[7] > rows[0]);
        for button in &layout.buttons {
            let place = button.place;
            assert!(place.x + place.width < 1080 && place.y + place.height < 2200);
        }
    }

    #[test]
    fn a_list_keeps_its_chosen_line_in_sight_and_says_what_is_pressed() {
        let layout = Layout::new(960, 540, Some(1.85), true, true);
        let card = Card {
            title: "FILES".into(),
            lines: (0..100).map(|n| format!("file {n}")).collect(),
            chosen: Some(60),
            help: "HELP",
        };
        let (place, first, count) = layout.card_place(&card).unwrap();
        assert!(first < 60 && 60 < first + count);
        assert!(place.y >= layout.top.unwrap().height);
        // Press the middle of each line shown.
        let x = f64::from(place.x + 10);
        for row in 0..count {
            let y = f64::from(place.y + (3 + 11 + 11 * row as u32 + 4) * layout.scale);
            assert_eq!(layout.line_at(&card, x, y), Some(first + row));
        }
        assert_eq!(layout.line_at(&card, x, f64::from(place.y + 4)), None);
        assert_eq!(layout.line_at(&card, x, 2.0), None);
        let short = Card {
            lines: vec!["only".into()],
            chosen: Some(0),
            ..card
        };
        assert_eq!(layout.card_place(&short).unwrap().1, 0);
    }

    #[test]
    fn words_to_read_are_broken_between_words() {
        let width = text_width("HOLD THIS", 1);
        assert_eq!(
            wrapped("HOLD THIS LONGER", 1, width),
            ["HOLD THIS", "LONGER"]
        );
        assert_eq!(wrapped("ABCDEFGHIJKL", 1, width), ["ABCDEFGHI", "JKL"]);
        assert!(wrapped("ABC", 1, 0).is_empty());
    }

    #[test]
    fn long_words_are_cut_to_fit() {
        assert_eq!(fitting("ABCDEFGH", 2, 1000), "ABCDEFGH");
        // Six dots a letter at scale 2: three letters need 34 pixels.
        assert_eq!(fitting("ABCDEFGH", 2, 34), "ABC");
        assert_eq!(fitting("ABCDEFGH", 2, 0), "");
        assert_eq!(fitting("ÅÅÅÅ", 1, 11), "ÅÅ");
    }
}
