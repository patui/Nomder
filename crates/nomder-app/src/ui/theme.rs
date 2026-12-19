use rune::Color;

pub(super) fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

pub(super) struct Palette {
    pub reading: Color,
    pub top: Color,
    pub sidebar: Color,
    pub divider: Color,
    pub chrome: Color,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        let pair = |a: [u8; 3], b: [u8; 3]| {
            let [r, g, b] = if dark { b } else { a };
            rgb(r, g, b)
        };
        Self {
            reading: pair([255, 255, 255], [30, 31, 34]),
            top: pair([253, 253, 253], [43, 45, 48]),
            sidebar: pair([247, 248, 250], [43, 45, 48]),
            divider: pair([228, 230, 235], [60, 63, 65]),
            chrome: pair([106, 114, 130], [176, 183, 193]),
        }
    }
}
