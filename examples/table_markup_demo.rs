//! Styled cells built from ordinary widgets: coloured text, backgrounds and
//! native progress bars. The fixed-width columns are wider than the window, so
//! the table scrolls horizontally instead of clipping.

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::types::Color;

#[derive(Clone, Default)]
struct Row {
    name: String,
    state: String,
    state_bg: Color,
    progress: i64,
    notes: String,
    notes_fg: Color,
    notes_bg: Color,
    extra: String,
    extra_bg: Color,
    flex: String,
}

#[derive(Default, View)]
#[view(path = "table_markup_demo.xml")]
struct App {
    rows: Collection<Row>,
    picked: Scalar<Vec<usize>>,
    status: Scalar<String>,
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        Row {
            name: "Bold title".into(),
            state: "right aligned".into(),
            state_bg: Color::Custom(0xff, 0xf4, 0xc2),
            progress: 250,
            notes: "centered green".into(),
            notes_fg: Color::Custom(0x2d, 0xa4, 0x4e),
            notes_bg: Color::Custom(0xe6, 0xff, 0xec),
            extra: "tall row".into(),
            extra_bg: Color::Custom(0xdf, 0xe9, 0xff),
            flex: "flex cell".into(),
        },
        Row {
            name: "Icon+red".into(),
            state: "center bold".into(),
            state_bg: Color::Custom(0xf7, 0xf7, 0xf7),
            progress: 1000,
            notes: "grey bg".into(),
            notes_fg: Color::Inherit,
            notes_bg: Color::Custom(0xf7, 0xf7, 0xf7),
            extra: "medium row".into(),
            extra_bg: Color::White,
            flex: "flex cell".into(),
        },
        Row {
            name: "Icon bold".into(),
            state: "purple right".into(),
            state_bg: Color::White,
            progress: 640,
            notes: "red on pink".into(),
            notes_fg: Color::Custom(0xa4, 0x0e, 0x26),
            notes_bg: Color::Custom(0xff, 0xe9, 0xe9),
            extra: "another row".into(),
            extra_bg: Color::Custom(0xff, 0xf4, 0xc2),
            flex: "flex cell".into(),
        },
    ]);
    app.status.set(
        "Styled widgets in cells and horizontal scrolling: the fixed-width columns are wider than this window."
            .into(),
    );
    rsfusion::runner::run(app);
}
