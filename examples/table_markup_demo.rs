//! Table cells carrying markup: bold/coloured text, alignment, backgrounds,
//! embedded icons, progress cells, disabled progress cells and per-row heights.
//!
//! The markup lives in the model strings, not the XML: `\u{1}` opens the
//! attribute list, `key=value` pairs are separated by `;`, and `\u{2}` ends it.
//! The fixed-width columns are wider than the window, so the table scrolls
//! horizontally instead of clipping.

use widgetlab::core::{Collection, Scalar, View};

#[derive(Default, View)]
#[view(path = "table_markup_demo.xml")]
struct App {
    rows: Collection<Vec<String>>,
    picked: Scalar<Vec<usize>>,
    status: Scalar<String>,
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        vec![
            "\u{1}bold=1;fg=#1f6feb;icon=icons/dot.png\u{2}Bold title".into(),
            "\u{1}bg=#fff4c2;align=right\u{2}right aligned".into(),
            "\u{1}progress=250\u{2}".into(),
            "\u{1}align=center;fg=#2da44e;bg=#e6ffec\u{2}centered green".into(),
            "\u{1}rowheight=48;bg=#dfe9ff\u{2}tall row".into(),
            "flex cell".into(),
        ],
        vec![
            "\u{1}icon=icons/dot.png;fg=#a40e26\u{2}Icon+red".into(),
            "\u{1}bold=1;align=center\u{2}center bold".into(),
            "\u{1}progress=1000\u{2}".into(),
            "\u{1}bg=#f7f7f7\u{2}grey bg".into(),
            "\u{1}rowheight=36\u{2}medium row".into(),
            "flex cell".into(),
        ],
        vec![
            "\u{1}icon=icons/dot.png;bold=1\u{2}Icon bold".into(),
            "\u{1}align=right;fg=#8250df\u{2}purple right".into(),
            "\u{1}progress=640;disabled=1\u{2}".into(),
            "\u{1}bg=#ffe9e9;fg=#a40e26\u{2}red on pink".into(),
            "\u{1}rowheight=52\u{2}another tall row".into(),
            "flex cell".into(),
        ],
    ]);
    app.status.set(
        "Markup cells and horizontal scrolling: the fixed-width columns are wider than this window."
            .into(),
    );
    widgetlab::runner::run_default(app);
}
