//! Paint every History label explicitly; Rune's generic text defaults to white.
//! The native DiffView still owns its syntax theme and edit/diff colours.
use rune::{Color, TextStyle};
use rune_kit::Kit;

#[derive(Clone,Copy)]
pub(super) struct Ink {
    pub text: Color, pub secondary: Color, pub caption: Color, pub accent: Color,
    pub surface: Color, pub subtle: Color, pub line: Color, pub selected: Color,
    pub saved: Color, pub removed: Color,
}

impl Ink {
    pub(super) fn of(k: &Kit) -> Self {
        let pair = |light:[u8;3], dark:[u8;3]| {
            let [r,g,b]=if k.dark { dark } else { light };
            Color::srgb_u8(r,g,b)
        };
        if let Some(high)=k.forced {
            return Self {text:k.c.text_base, secondary:k.c.text_base,caption:k.c.text_base,
                accent:high,surface:k.c.bg_base,subtle:k.c.bg_base,line:k.c.text_base,
                selected:k.c.bg_base,saved:k.c.text_base,removed:k.c.text_base};
        }
        Self {
            text: pair([30,42,60],[237,241,248]),
            secondary: pair([69,83,104],[201,211,226]),
            caption: pair([80,95,116],[174,189,209]),
            accent: pair([38,82,178],[166,196,255]),
            surface: pair([255,255,255],[30,32,36]),
            subtle: pair([247,248,250],[39,42,48]),
            line: pair([218,224,232],[64,71,83]),
            selected: pair([228,237,254],[48,66,95]),
            saved: pair([26,101,57],[130,211,158]),
            removed:pair([158,43,53],[248,158,166]),
        }
    }
}

/// Respect Rune's UI text scaling and system sans font.
pub(super) fn face(k:&Kit,size:f32,weight:f32,height:f32)->TextStyle {
    TextStyle::new(k.text_size(size),weight).lh(k.text_size(height))
}
