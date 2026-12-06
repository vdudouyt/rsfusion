//! Builds one view containing every built-in widget and checks what reaches the
//! backend. The examples only exercise a handful of elements, so this is what keeps
//! the rest of `src/widgets/` honest: a widget whose declaration names the wrong
//! `WidgetKind` or the wrong `message` shows up here rather than at run time.

use std::collections::HashSet;
use widgetlab::core::{Collection, Scalar, View};
use widgetlab::runner::IntoView;
use widgetlab::tree::{InboundUpdate, WidgetKind};
use widgetlab::types::{PropKind, PropValue, SelRange};

#[derive(Default, View)]
#[view(path = "widget_smoke.xml")]
struct Smoke {
    name: Scalar<String>,
    notes: Scalar<String>,
    flag: Scalar<bool>,
    choice: Scalar<String>,
    items: Scalar<Vec<String>>,
    picked: Scalar<Vec<usize>>,
    tab: Scalar<i64>,
    amount: Scalar<i64>,
    day: Scalar<String>,
    picture: Scalar<String>,
    rows2: Collection<Vec<String>>,
}

impl Smoke {
    fn noop(&mut self) {}
    fn pick(&mut self, _index: usize) {}
}

fn build() -> (Vec<WidgetKind>, Vec<(WidgetKind, PropKind, PropValue)>) {
    let mut view = IntoView::into_view(Smoke::default());
    let mut tree = view.view();

    let mut kinds: std::collections::HashMap<usize, WidgetKind> = Default::default();
    let mut created = Vec::new();
    let mut props = Vec::new();
    for update in tree.pull_updates() {
        match update {
            InboundUpdate::Create { id, kind, .. } => {
                kinds.insert(id.raw(), kind);
                created.push(kind);
            }
            InboundUpdate::SetProp { id, prop: (kind, value) } => {
                if let Some(&wk) = kinds.get(&id.raw()) {
                    props.push((wk, kind, value));
                }
            }
            _ => {}
        }
    }
    (created, props)
}

#[test]
fn every_declared_widget_creates_its_node() {
    let (created, _) = build();
    let seen: HashSet<WidgetKind> = created.into_iter().collect();
    for expected in [
        WidgetKind::Window,
        WidgetKind::Container,
        WidgetKind::Text,
        WidgetKind::Button,
        WidgetKind::TextField,
        WidgetKind::TextArea,
        WidgetKind::CheckBox,
        WidgetKind::RadioButton,
        WidgetKind::ComboBox,
        WidgetKind::ListBox,
        WidgetKind::TabBar,
        WidgetKind::Slider,
        WidgetKind::SpinBox,
        WidgetKind::ProgressBar,
        WidgetKind::DatePicker,
        WidgetKind::Hyperlink,
        WidgetKind::Image,
        WidgetKind::GroupBox,
        WidgetKind::Spacer,
        WidgetKind::HLine,
        WidgetKind::Table,
    ] {
        assert!(seen.contains(&expected), "no node created for {expected:?}");
    }
}

fn has(
    props: &[(WidgetKind, PropKind, PropValue)],
    widget: WidgetKind,
    prop: PropKind,
    value: PropValue,
) -> bool {
    props
        .iter()
        .any(|(w, k, v)| *w == widget && *k == prop && *v == value)
}

#[test]
fn content_props_reach_the_backend() {
    let (_, props) = build();

    // `#[prop(text, …)]` fields.
    assert!(has(&props, WidgetKind::Text, PropKind::Text, PropValue::Text("plain".into())));
    assert!(has(&props, WidgetKind::Button, PropKind::Text, PropValue::Text("press".into())));
    assert!(has(&props, WidgetKind::CheckBox, PropKind::Text, PropValue::Text("agree".into())));
    assert!(has(
        &props,
        WidgetKind::Hyperlink,
        PropKind::Text,
        PropValue::Text("a link".into())
    ));
    assert!(has(
        &props,
        WidgetKind::Hyperlink,
        PropKind::Href,
        PropValue::Text("https://example.invalid".into())
    ));

    // `#[items]` fields: `<Option>`/`<Tab>` text and `<Column name=…>`.
    assert!(has(
        &props,
        WidgetKind::ComboBox,
        PropKind::Options,
        PropValue::Options(vec!["one".into(), "two".into()])
    ));
    assert!(has(
        &props,
        WidgetKind::TabBar,
        PropKind::Tabs,
        PropValue::Options(vec!["first".into(), "second".into()])
    ));
    // A column carries its weight beside its name, under the same message. The
    // second column declares none, and arrives as the 1 that divides evenly.
    assert!(has(
        &props,
        WidgetKind::Table,
        PropKind::Tabs,
        PropValue::Rows(vec![
            vec!["Name".into(), "3".into()],
            vec!["Size".into(), "1".into()],
        ])
    ));

    // `#[model]` initial values, typed by the *view* field via `ToPropValue`.
    assert!(has(&props, WidgetKind::CheckBox, PropKind::Checked, PropValue::Bool(false)));
    assert!(has(&props, WidgetKind::ProgressBar, PropKind::Progress, PropValue::Int(0)));
    assert!(has(&props, WidgetKind::Table, PropKind::Rows, PropValue::Rows(vec![])));

    // Title travels under its own message, and reaches the GroupBox as well.
    assert!(has(&props, WidgetKind::Window, PropKind::Title, PropValue::Text("Smoke".into())));
    assert!(has(
        &props,
        WidgetKind::GroupBox,
        PropKind::Title,
        PropValue::Text("grouped".into())
    ));
}

#[test]
fn optional_props_are_pushed_only_when_the_template_asks() {
    let (_, props) = build();

    assert!(has(
        &props,
        WidgetKind::TextField,
        PropKind::Placeholder,
        PropValue::Text("who?".into())
    ));
    assert!(has(&props, WidgetKind::TextField, PropKind::Password, PropValue::Bool(true)));
    // A literal spelling reaches the backend as the value it names, not as its text.
    assert!(has(
        &props,
        WidgetKind::TextField,
        PropKind::SelRange,
        PropValue::SelRange(SelRange::All)
    ));
    assert!(has(&props, WidgetKind::Button, PropKind::Default, PropValue::Bool(true)));
    assert!(has(&props, WidgetKind::Slider, PropKind::Min, PropValue::Int(0)));
    assert!(has(&props, WidgetKind::Slider, PropKind::Max, PropValue::Int(50)));

    // <TextArea> declares no placeholder-free variant here, but it also never asked
    // for an icon or a password — an undeclared prop must not be pushed at all.
    assert!(!props
        .iter()
        .any(|(w, k, _)| *w == WidgetKind::TextArea && *k == PropKind::Password));
    assert!(!props
        .iter()
        .any(|(w, k, _)| *w == WidgetKind::Text && *k == PropKind::Icon));
    // <SpinBox> shares the `amount` model with the slider but declares no icon.
    assert!(!props
        .iter()
        .any(|(w, k, _)| *w == WidgetKind::SpinBox && *k == PropKind::Icon));
}

#[test]
fn spacing_reaches_each_container_that_declares_it() {
    let (_, props) = build();
    let spacings: Vec<&PropValue> = props
        .iter()
        .filter(|(w, k, _)| *w == WidgetKind::Container && *k == PropKind::Spacing)
        .map(|(_, _, v)| v)
        .collect();
    // VStack spacing=6, Grid spacing=3, HStack spacing=1.
    assert!(spacings.contains(&&PropValue::Int(6)), "{spacings:?}");
    assert!(spacings.contains(&&PropValue::Int(3)), "{spacings:?}");
    assert!(spacings.contains(&&PropValue::Int(1)), "{spacings:?}");
}

/// A container's tag is what `cell_placements` in `src/layout.rs` reads to choose
/// between a column, a row and a grid, and it is derived from the widget's struct
/// name rather than declared. No example lays out an `<HStack>` or a `<Grid>`, so
/// this is the only thing standing between a bad tag and silently wrong layout.
#[test]
fn containers_are_tagged_with_their_element_name() {
    let (_, props) = build();
    let tags: Vec<&PropValue> = props
        .iter()
        .filter(|(_, k, _)| *k == PropKind::Tag)
        .map(|(_, _, v)| v)
        .collect();

    for expected in ["VStack", "HStack", "Grid", "GroupBox"] {
        assert!(
            tags.contains(&&PropValue::Text(expected.into())),
            "no tag for <{expected}>: {tags:?}"
        );
    }

    // Only widgets that lay out children carry one — a tag on anything else would be
    // a message no backend reads.
    assert_eq!(
        tags.len(),
        4,
        "a widget that lays out nothing was tagged: {tags:?}"
    );
}
