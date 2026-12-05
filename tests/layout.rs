//! What a size policy decides, and nothing else: every widget gets its natural
//! size, then the leftover is split among the ones that expand — or among all of
//! them when none does, since the space has to go somewhere either way.
//!
//! Geometry is asserted to the pixel against `DummyBackend`'s fixed size hints —
//! Button `text*7+20 x 28`, Table `200x150`, TextField `120x24`, Spacer `0x0`,
//! anything else `text*7+4 x 20` — so a change in who takes the surplus shows up
//! here as an arithmetic failure rather than as a screenshot someone has to look at.

use std::collections::HashMap;

use widgetlab::layout::{column_widths, compute_layout, natural_size};
use widgetlab::ports::dummy::DummyBackend;
use widgetlab::ports::Services;
use widgetlab::tree::{EltId, WidgetKind, WidgetTree};
use widgetlab::types::{Placement, Policy, PropKind, PropValue, Rect};

/// The default `spacing_of` when no `<Grid spacing="…">` says otherwise.
const SPACING: i32 = 4;

struct Fixture {
    tree: WidgetTree,
    backend: DummyBackend,
}

impl Fixture {
    fn new() -> Self {
        Fixture { tree: WidgetTree::new(), backend: DummyBackend::new() }
    }

    /// A container laid out as `tag` ("Grid", "HStack", or "VStack").
    fn container(&mut self, parent: Option<EltId>, tag: &str) -> EltId {
        let id = self.tree.add_node(WidgetKind::Container, parent);
        self.tree.set_tag(id, tag.to_string());
        id
    }

    fn leaf(&mut self, parent: EltId, kind: WidgetKind, text: &str) -> EltId {
        let id = self.tree.add_node(kind, Some(parent));
        if !text.is_empty() {
            self.tree.set_prop(id, PropKind::Text, PropValue::Text(text.into()));
        }
        id
    }

    fn at(&mut self, id: EltId, row: usize, column: usize, colspan: usize) -> EltId {
        self.tree.set_placement(id, Placement { row, column, colspan });
        id
    }

    fn layout(&mut self, root: EltId, w: i32, h: i32) -> HashMap<EltId, Rect> {
        self.backend.push_updates(self.tree.pull_updates());
        compute_layout(&self.tree, root, w, h, 0, &self.backend)
            .into_iter()
            .collect()
    }
}

#[test]
fn a_fixed_size_leaf_fills_its_track_by_default() {
    // Historical/default behaviour: width=/height= pin measurement, but the
    // containing layout still hands the child the whole cell.
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let button = f.leaf(root, WidgetKind::Button, "x");
    f.tree.set_fixed_size(button, Some(30), Some(24));

    let r = f.layout(root, 100, 40);

    assert_eq!((r[&button].x, r[&button].y), (0, 0));
    assert_eq!((r[&button].width, r[&button].height), (100, 40));
}

#[test]
fn a_fixed_size_leaf_centres_when_the_container_opts_in() {
    // A 30x24 toolbar button inside a 100x40 row keeps its size and is centred,
    // but only because the containing HStack asked for fixed-align="center".
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    f.tree.set_fixed_align_center(root, true);
    let button = f.leaf(root, WidgetKind::Button, "x");
    f.tree.set_fixed_size(button, Some(30), Some(24));

    let r = f.layout(root, 100, 40);

    assert_eq!((r[&button].x, r[&button].y), (35, 8));
    assert_eq!((r[&button].width, r[&button].height), (30, 24));
}

#[test]
fn a_minimum_size_is_a_floor_for_a_zero_sized_leaf() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let spacer = f.leaf(root, WidgetKind::Spacer, "");
    f.tree.set_min_size(spacer, Some(40), Some(30));

    let (w, h) = natural_size(&f.tree, spacer, 0, &f.backend);
    assert_eq!((w, h), (40, 30));

    let r = f.layout(root, 100, 40);
    assert!(r[&spacer].width >= 40);
    assert!(r[&spacer].height >= 30);
}

#[test]
fn a_fixed_size_still_wins_over_a_minimum_size() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let field = f.leaf(root, WidgetKind::TextField, "x");
    f.tree.set_min_size(field, Some(160), Some(36));
    f.tree.set_fixed_size(field, None, Some(24));

    let (w, h) = natural_size(&f.tree, field, 0, &f.backend);
    assert_eq!((w, h), (160, 24));
}

#[test]
fn a_minimum_height_leaf_still_fills_a_taller_track() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let field = f.leaf(root, WidgetKind::TextField, "x");
    f.tree.set_min_size(field, None, Some(30));

    let r = f.layout(root, 100, 40);

    // A minimum is a floor, not a pin: the leaf grows with the track.
    assert_eq!((r[&field].x, r[&field].y), (0, 0));
    assert_eq!(r[&field].height, 40);
}

#[test]
fn fixed_align_centres_a_minimum_constrained_leaf_at_its_measured_size() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    f.tree.set_fixed_align_center(root, true);
    let field = f.leaf(root, WidgetKind::TextField, "x");
    f.tree.set_min_size(field, None, Some(30));

    let r = f.layout(root, 100, 40);

    // The measured size is already floored at 30; centre mode keeps that size
    // so a style-provided natural height can be larger than the floor.
    assert_eq!((r[&field].x, r[&field].y), (0, 5));
    assert_eq!(r[&field].height, 30);
}

#[test]
fn only_the_row_that_expands_grows() {
    // The shape rstorrent's main window has: a toolbar, a central area, a status
    // bar. Neither bar holds anything that expands vertically, so all 194px of
    // surplus belong to the middle row.
    let mut f = Fixture::new();
    let root = f.container(None, "Grid");

    let toolbar = f.container(Some(root), "HStack");
    f.at(toolbar, 0, 0, 1);
    f.leaf(toolbar, WidgetKind::Button, "Add");
    f.leaf(toolbar, WidgetKind::Spacer, "");

    let central = f.container(Some(root), "VStack");
    f.at(central, 1, 0, 1);
    let table = f.leaf(central, WidgetKind::Table, "");

    let status = f.container(Some(root), "HStack");
    f.at(status, 2, 0, 1);
    f.leaf(status, WidgetKind::Text, "Ready");
    f.leaf(status, WidgetKind::Spacer, "");

    let r = f.layout(root, 400, 400);

    assert_eq!(r[&toolbar].y, 0);
    assert_eq!(r[&toolbar].height, 28, "toolbar keeps a button's height");
    assert_eq!(r[&central].y, 28 + SPACING);
    assert_eq!(r[&central].height, 150 + 194, "central row takes every spare pixel");
    assert_eq!(r[&table].height, 344, "and passes them on to the table inside it");
    assert_eq!(r[&status].y, 380);
    assert_eq!(r[&status].height, 20, "status bar keeps a label's height");
    assert_eq!(r[&status].y + r[&status].height, 400, "content ends flush");
}

#[test]
fn a_spacer_takes_the_surplus_width() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let left = f.leaf(root, WidgetKind::Button, "A");
    let spacer = f.leaf(root, WidgetKind::Spacer, "");
    let right = f.leaf(root, WidgetKind::Button, "B");

    let r = f.layout(root, 400, 100);

    assert_eq!((r[&left].x, r[&left].width), (0, 27));
    assert_eq!((r[&spacer].x, r[&spacer].width), (31, 338));
    assert_eq!((r[&right].x, r[&right].width), (373, 27));
    assert_eq!(r[&right].x + r[&right].width, 400);
}

#[test]
fn a_fixed_width_takes_no_surplus() {
    // `width=` pins the axis the way setFixedWidth does, even on a Table, whose
    // kind default is Expanding.
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let sidebar = f.leaf(root, WidgetKind::Table, "");
    f.tree.set_fixed_size(sidebar, Some(170), None);
    let main = f.leaf(root, WidgetKind::Table, "");

    let r = f.layout(root, 600, 200);

    assert_eq!(r[&sidebar].width, 170);
    assert_eq!(r[&main].width, 600 - 170 - SPACING);
}

#[test]
fn an_explicit_stretch_beats_a_fixed_size() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let pinned = f.leaf(root, WidgetKind::Table, "");
    f.tree.set_fixed_size(pinned, Some(170), None);
    f.tree.set_hor_policy(pinned, Policy::Expanding);
    let other = f.leaf(root, WidgetKind::Button, "Go");

    let r = f.layout(root, 600, 200);

    assert_eq!(r[&pinned].width, 600 - 34 - SPACING, "the declared policy wins");
    assert_eq!(r[&other].width, 34);
}

#[test]
fn a_spanning_child_does_not_widen_a_pinned_column() {
    // A toolbar across both columns is wider than they are and wants to expand;
    // neither fact may reach the sidebar column, which is pinned to 170.
    let mut f = Fixture::new();
    let root = f.container(None, "Grid");

    let toolbar = f.container(Some(root), "HStack");
    f.at(toolbar, 0, 0, 2);
    for _ in 0..8 {
        f.leaf(toolbar, WidgetKind::Button, "Button");
    }
    f.leaf(toolbar, WidgetKind::Spacer, "");

    let sidebar = f.leaf(root, WidgetKind::Table, "");
    f.at(sidebar, 1, 0, 1);
    f.tree.set_fixed_size(sidebar, Some(170), None);
    let main = f.leaf(root, WidgetKind::Table, "");
    f.at(main, 1, 1, 1);

    let r = f.layout(root, 900, 400);

    assert_eq!(r[&sidebar].width, 170);
    assert_eq!(r[&main].x, 170 + SPACING);
    assert_eq!(r[&main].width, 900 - 170 - SPACING);
    assert_eq!(r[&toolbar].width, 900, "the toolbar still spans both columns");
}

#[test]
fn a_container_expands_when_something_inside_it_does() {
    let mut f = Fixture::new();
    let root = f.container(None, "VStack");

    let buttons = f.container(Some(root), "HStack");
    f.leaf(buttons, WidgetKind::Button, "OK");

    // Two levels deep: the policy has to come up through both containers.
    let outer = f.container(Some(root), "VStack");
    let inner = f.container(Some(outer), "VStack");
    f.leaf(inner, WidgetKind::Table, "");

    let r = f.layout(root, 300, 400);

    assert_eq!(r[&buttons].height, 28, "a row of buttons stays a row of buttons");
    assert_eq!(r[&outer].height, 400 - 28 - SPACING);
    assert_eq!(r[&inner].height, r[&outer].height, "and hands it down");
}

#[test]
fn a_declared_stretch_overrides_what_the_children_want() {
    let mut f = Fixture::new();
    let root = f.container(None, "VStack");

    let stretched = f.container(Some(root), "HStack");
    f.tree.set_vert_policy(stretched, Policy::Expanding);
    f.leaf(stretched, WidgetKind::Button, "OK");

    let plain = f.container(Some(root), "HStack");
    f.leaf(plain, WidgetKind::Button, "Cancel");

    let r = f.layout(root, 300, 400);

    assert_eq!(r[&stretched].height, 400 - 28 - SPACING);
    assert_eq!(r[&plain].height, 28);
}

#[test]
fn a_containers_fixed_height_outranks_its_contents() {
    // The detail pane in rstorrent: `height="150"` around one short label.
    let mut f = Fixture::new();
    let root = f.container(None, "VStack");
    let table = f.leaf(root, WidgetKind::Table, "");
    let pane = f.container(Some(root), "VStack");
    f.tree.set_fixed_size(pane, None, Some(150));
    f.leaf(pane, WidgetKind::Text, "Select a torrent");

    let r = f.layout(root, 400, 500);

    assert_eq!(r[&pane].height, 150, "not the 20px its label needs");
    assert_eq!(r[&table].height, 500 - 150 - SPACING, "the table takes the rest");
}

#[test]
fn nothing_expanding_means_everything_shares() {
    // 400 - 4 spacing - two 28px buttons leaves 340 to split down the middle.
    // Dropping it instead is what made a window of nothing but `Minimum` widgets
    // ignore its own size, and a resize of it change nothing on screen.
    let mut f = Fixture::new();
    let root = f.container(None, "VStack");
    let a = f.leaf(root, WidgetKind::Button, "A");
    let b = f.leaf(root, WidgetKind::Button, "B");

    let r = f.layout(root, 300, 400);

    assert_eq!(r[&a].height, 28 + 170);
    assert_eq!(r[&b].height, 28 + 170);
    assert_eq!(r[&b].y, 198 + SPACING);
    assert_eq!(r[&b].y + r[&b].height, 400, "content ends flush");
}

#[test]
fn the_shared_surplus_works_on_the_other_axis_too() {
    // The same layout turned sideways: 300 - 4 spacing - two 27px buttons.
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let a = f.leaf(root, WidgetKind::Button, "A");
    let b = f.leaf(root, WidgetKind::Button, "B");

    let r = f.layout(root, 300, 100);

    assert_eq!(r[&a].width, 27 + 121);
    assert_eq!(r[&b].width, 27 + 121);
    assert_eq!(r[&b].x, 148 + SPACING);
    assert_eq!(r[&b].x + r[&b].width, 300, "content ends flush");
}

#[test]
fn the_shared_remainder_goes_to_the_last_taker() {
    // 300 - 8 spacing - three 27px buttons leaves 211, which thirds unevenly.
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let a = f.leaf(root, WidgetKind::Button, "A");
    let b = f.leaf(root, WidgetKind::Button, "B");
    let c = f.leaf(root, WidgetKind::Button, "C");

    let r = f.layout(root, 300, 100);

    assert_eq!((r[&a].width, r[&b].width), (97, 97));
    assert_eq!(r[&c].width, 98, "the odd pixel rather than a 1px short fall");
    assert_eq!(r[&c].x + r[&c].width, 300, "content ends flush");
}

#[test]
fn one_expanding_sibling_stops_the_sharing() {
    // The guard on the rule above: `Minimum` shares only when nothing expands, so
    // a button next to a table keeps a button's height.
    let mut f = Fixture::new();
    let root = f.container(None, "VStack");
    let button = f.leaf(root, WidgetKind::Button, "OK");
    let table = f.leaf(root, WidgetKind::Table, "");

    let r = f.layout(root, 400, 500);

    assert_eq!(r[&button].height, 28);
    assert_eq!(r[&table].height, 500 - 28 - SPACING);
}

// ── Table columns ─────────────────────────────────────────────────────────
//
// A `<Column weight="…">` is a share of the table's whole width, not of a surplus
// left after fitting the text, so a column's width says nothing about what is in it.
// Every case below also asserts the property the feature rests on: the widths add up
// to exactly the width there was. A table that came to less would leave a gap on the
// right; one that came to more would raise the horizontal scrollbar it exists to
// avoid — the two failures the C++ original and the first port each had in turn.

#[test]
fn equal_weights_divide_evenly() {
    assert_eq!(column_widths(&[1, 1, 1, 1], 1000), vec![250, 250, 250, 250]);
}

#[test]
fn the_odd_pixel_goes_to_the_last_column() {
    // 1000/3 leaves one over. Same rule as `distribute`: the content ends flush.
    let w = column_widths(&[1, 1, 1], 1000);
    assert_eq!(w, vec![333, 333, 334]);
    assert_eq!(w.iter().sum::<i32>(), 1000);
}

#[test]
fn weight_is_a_share_of_the_whole_not_of_a_surplus() {
    // 3:1 of 800 is 600:200 whatever the columns hold — the distinction from the
    // stretch-the-last-one behavior this replaced.
    assert_eq!(column_widths(&[3, 1], 800), vec![600, 200]);
}

#[test]
fn a_column_asking_for_nothing_gets_nothing() {
    // Including the remainder: it goes to the last column actually taking space, so
    // a trailing zero stays zero rather than being handed the rounding error.
    let w = column_widths(&[0, 1, 0], 901);
    assert_eq!(w, vec![0, 901, 0]);
}

#[test]
fn a_table_nobody_weighted_still_fills_itself() {
    // All-zero is a table whose view declared nothing. The width has to go somewhere,
    // so it is shared — the same choice `distribute` makes when no track expands.
    assert_eq!(column_widths(&[0, 0, 0, 0], 100), vec![25, 25, 25, 25]);
}

#[test]
fn a_negative_weight_reads_as_none() {
    assert_eq!(column_widths(&[-5, 1], 300), vec![0, 300]);
}

#[test]
fn a_lopsided_weight_does_not_overflow() {
    // `weight * usable` leaves an i32 long before either factor does; the ratio it
    // stands for is ordinary, and the answer must be too.
    let w = column_widths(&[i32::MAX, i32::MAX], 1000);
    assert_eq!(w, vec![500, 500]);
}

#[test]
fn nothing_to_divide_divides_into_nothing() {
    assert_eq!(column_widths(&[], 500), Vec::<i32>::new());
    // Before the window is on screen there is no width yet, and no widths to give.
    assert_eq!(column_widths(&[1, 2], 0), vec![0, 0]);
    assert_eq!(column_widths(&[1, 2], -40), vec![0, 0]);
}

#[test]
fn the_widths_always_come_to_the_width_there_was() {
    // The invariant, over the shapes the cases above pin individually.
    for weights in [
        vec![1],
        vec![1, 1],
        vec![3, 1, 5, 4, 1, 2, 2, 1], // qhostman-rs's eight columns
        vec![7, 7, 7],
        vec![0, 3, 0, 11],
        vec![1, 1, 1, 1, 1, 1, 1],
    ] {
        for usable in [1, 2, 37, 100, 641, 983, 1000, 1920] {
            let w = column_widths(&weights, usable);
            assert_eq!(
                w.iter().sum::<i32>(),
                usable,
                "weights {weights:?} across {usable}px came to {w:?}"
            );
            assert_eq!(w.len(), weights.len());
            assert!(w.iter().all(|&x| x >= 0), "no column may be given away: {w:?}");
        }
    }
}
