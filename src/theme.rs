use ratatui::style::Color;

#[derive(Clone, Copy)]
pub struct Theme {
    pub base: Color,
    pub raised: Color,
    pub line: Color,
    pub text: Color,
    pub bright: Color,
    pub muted: Color,
    pub accent: Color,
    pub red: Color,
    pub green: Color,
    pub yellow: Color,
    pub blue: Color,
    pub magenta: Color,
}

const DARK: Theme = Theme {
    base: Color::Rgb(0x13, 0x15, 0x18),
    raised: Color::Rgb(0x22, 0x25, 0x29),
    line: Color::Rgb(0x2c, 0x30, 0x35),
    text: Color::Rgb(0x9c, 0x98, 0x8f),
    bright: Color::Rgb(0xdd, 0xd6, 0xc6),
    muted: Color::Rgb(0x5c, 0x5f, 0x65),
    accent: Color::Rgb(0x8e, 0xa5, 0xa6),
    red: Color::Rgb(0xc4, 0x8b, 0x82),
    green: Color::Rgb(0x95, 0xa8, 0x8c),
    yellow: Color::Rgb(0xc4, 0xab, 0x7c),
    blue: Color::Rgb(0x8a, 0x9f, 0xb6),
    magenta: Color::Rgb(0xa8, 0x95, 0xae),
};

const LIGHT: Theme = Theme {
    base: Color::Rgb(0xff, 0xff, 0xff),
    raised: Color::Rgb(0xdf, 0xe1, 0xe5),
    line: Color::Rgb(0xeb, 0xec, 0xf0),
    text: Color::Rgb(0x6c, 0x70, 0x7e),
    bright: Color::Rgb(0x08, 0x08, 0x08),
    muted: Color::Rgb(0xa8, 0xad, 0xbd),
    accent: Color::Rgb(0x35, 0x74, 0xf0),
    red: Color::Rgb(0xc7, 0x22, 0x2d),
    green: Color::Rgb(0x06, 0x7d, 0x17),
    yellow: Color::Rgb(0x9e, 0x88, 0x0d),
    blue: Color::Rgb(0x00, 0x33, 0xb3),
    magenta: Color::Rgb(0x87, 0x10, 0x94),
};

pub fn load() -> Theme {
    let path = std::env::var("HOME").unwrap_or_default() + "/.local/state/kuan-theme/mode";
    match std::fs::read_to_string(path) {
        Ok(s) if s.trim() == "light" => LIGHT,
        _ => DARK,
    }
}

pub fn rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (128, 128, 128),
    }
}
