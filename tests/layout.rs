//! What a size policy decides, and nothing else: every widget gets its natural
//! size, then the leftover is split among the ones that expand — or among all of
//! them when none does, since the space has to go somewhere either way.
//!
//! Geometry is asserted to the pixel against `DummyBackend`'s fixed size hints —
//! Button `text*7+20 x 28`, Table `200x150`, TextField `120x24`, Spacer `0x0`,
//! anything else `text*7+4 x 20` — so a change in who takes the surplus shows up
//! here as an arithmetic failure rather than as a screenshot someone has to look at.

use std::collections::HashMap;

use rsfusion::canvas::{mount_self_drawn, Canvas, SelfDrawn};
use rsfusion::layout::{column_widths, compute_layout, minimum_size, natural_size};
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::ports::Services;
use rsfusion::tree::{EltId, WidgetKind, WidgetTree};
use rsfusion::types::{Placement, Policy, PropKind, PropValue, Rect};

/// The default `spacing_of` when no `<Grid spacing="…">` says otherwise.
const SPACING: i32 = 4;

struct Fixture {
    tree: WidgetTree,
    backend: DummyBackend,
}

impl Fixture {
    fn new() -> Self {
        Fixture {
            tree: WidgetTree::new(),
            backend: DummyBackend::new(),
        }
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
            self.tree
                .set_prop(id, PropKind::Text, PropValue::Text(text.into()));
        }
        id
    }

    fn at(&mut self, id: EltId, row: usize, column: usize, colspan: usize) -> EltId {
        self.tree.set_placement(
            id,
            Placement {
                row,
                column,
                colspan,
            },
        );
        id
    }

    fn self_drawn(&mut self, parent: EltId, size: (i32, i32)) -> EltId {
        struct Probe(i32, i32);
        impl SelfDrawn for Probe {
            fn size(&self) -> (i32, i32) {
                (self.0, self.1)
            }
            fn draw(&mut self, _canvas: &mut Canvas) {}
        }
        let id = self.tree.add_node(WidgetKind::SelfDrawn, Some(parent));
        self.tree.node_mut(id).self_drawn = Some(mount_self_drawn(Probe(size.0, size.1)));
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
    assert_eq!(
        r[&central].height,
        150 + 194,
        "central row takes every spare pixel"
    );
    assert_eq!(
        r[&table].height, 344,
        "and passes them on to the table inside it"
    );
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

    assert_eq!(
        r[&pinned].width,
        600 - 34 - SPACING,
        "the declared policy wins"
    );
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
    assert_eq!(
        r[&toolbar].width, 900,
        "the toolbar still spans both columns"
    );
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

    assert_eq!(
        r[&buttons].height, 28,
        "a row of buttons stays a row of buttons"
    );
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
    assert_eq!(
        r[&table].height,
        500 - 150 - SPACING,
        "the table takes the rest"
    );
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
    assert_eq!(
        r[&c].width, 98,
        "the odd pixel rather than a 1px short fall"
    );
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

// ── Mobile layout semantics ───────────────────────────────────────────────

#[test]
fn mobile_layout_without_expanding_children_keeps_natural_sizes_at_top_left() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let a = f.leaf(root, WidgetKind::Button, "A");
    let b = f.leaf(root, WidgetKind::Button, "B");

    let r = f.layout(root, 300, 400);

    assert_eq!((r[&a].x, r[&a].y), (0, 0));
    assert_eq!((r[&a].width, r[&a].height), (27, 28));
    assert_eq!((r[&b].x, r[&b].y), (0, 28 + SPACING));
    assert_eq!((r[&b].width, r[&b].height), (27, 28));
}

#[test]
fn mobile_layout_shrinks_overflowing_children_toward_min_hints() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let long_text = f.leaf(root, WidgetKind::Text, &"x".repeat(60));
    let button = f.leaf(root, WidgetKind::Button, "Long button label");

    let r = f.layout(root, 200, 200);

    assert_eq!(r[&long_text].x, 0);
    assert_eq!(
        r[&long_text].width, 200,
        "the label stays inside the viewport"
    );
    assert_eq!(r[&button].x, 0);
    assert_eq!(r[&button].width, 200, "the button follows the same column");
    assert!(r[&button].x + r[&button].width <= 200);
    assert_eq!(r[&button].height, 28, "heights stay natural");
}

#[test]
fn mobile_layout_expanding_table_fills_while_compact_siblings_stay_natural() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let title = f.leaf(root, WidgetKind::Text, "Title");
    let table = f.leaf(root, WidgetKind::Table, "");

    let r = f.layout(root, 300, 400);

    assert_eq!((r[&title].x, r[&title].y), (0, 0));
    assert_eq!(r[&title].height, 20);
    assert_eq!(r[&table].x, 0);
    assert_eq!(r[&table].y, 20 + SPACING);
    assert_eq!(r[&table].width, 300);
    assert_eq!(r[&table].height, 400 - 20 - SPACING);
}

#[test]
fn mobile_layout_long_title_and_expanding_table_both_stay_in_viewport() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let title = f.leaf(
        root,
        WidgetKind::Text,
        &"Styled widgets in cells and horizontal scrolling: fixed-width columns ".repeat(2),
    );
    let table = f.leaf(root, WidgetKind::Table, "");

    let r = f.layout(root, 320, 500);

    assert_eq!((r[&title].x, r[&title].width), (0, 320));
    assert_eq!((r[&table].x, r[&table].width), (0, 320));
    assert!(r[&title].x + r[&title].width <= 320);
    assert_eq!(r[&table].height, 500 - 20 - SPACING);
}

#[test]
fn mobile_layout_shrinks_unexpanded_tracks_after_expanding_ones_hit_their_floor() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "HStack");
    let table = f.leaf(root, WidgetKind::Table, "");
    let first = f.leaf(root, WidgetKind::Button, "First long label");
    let second = f.leaf(root, WidgetKind::Button, "Second long label");

    let r = f.layout(root, 200, 100);

    // The table gives up space down to its 80px min hint first; the two
    // buttons then absorb the remaining overflow down toward their hints.
    assert_eq!(r[&table].width, 80);
    assert!(r[&first].width < 90 && r[&first].width >= 40);
    assert!(r[&second].width < 90 && r[&second].width >= 40);
    assert_eq!(
        r[&second].x + r[&second].width,
        200,
        "content ends flush inside the viewport"
    );
}

#[test]
fn mobile_layout_splitter_fills_available_space_and_shares_default_panes() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let splitter = f.tree.add_node(WidgetKind::Splitter, Some(root));
    f.tree.set_tag(splitter, "Splitter".to_string());
    f.tree
        .set_prop(splitter, PropKind::Orientation, PropValue::Bool(true));
    let left = f.leaf(splitter, WidgetKind::Text, "Left");
    let right = f.leaf(splitter, WidgetKind::Text, "Right");

    let r = f.layout(root, 320, 480);

    assert_eq!((r[&splitter].x, r[&splitter].y), (0, 0));
    assert_eq!(
        (r[&splitter].width, r[&splitter].height),
        (320, 480),
        "a splitter fills the mobile viewport"
    );
    assert_eq!(r[&left].x, 0);
    assert_eq!(r[&right].x, r[&left].x + r[&left].width + SPACING);
    assert_eq!(
        r[&left].width + r[&right].width + SPACING,
        r[&splitter].width,
        "the panes share the splitter's full width"
    );
    assert!(r[&left].width > 4 * 7 + 4, "left pane grows past its text");
    assert!(
        r[&right].width > 5 * 7 + 4,
        "right pane grows past its text"
    );
    assert!(r[&left].width > 0 && r[&right].width > 0);
}

#[test]
fn mobile_layout_splitter_preserves_fixed_and_explicit_minimum_panes() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let splitter = f.tree.add_node(WidgetKind::Splitter, Some(root));
    f.tree.set_tag(splitter, "Splitter".to_string());
    f.tree
        .set_prop(splitter, PropKind::Orientation, PropValue::Bool(true));
    let fixed = f.leaf(splitter, WidgetKind::Text, "Fixed");
    f.tree.set_fixed_size(fixed, Some(80), None);
    let pinned = f.leaf(splitter, WidgetKind::Text, "Pinned");
    f.tree.set_hor_policy(pinned, Policy::Minimum);
    let flexible = f.leaf(splitter, WidgetKind::Text, "Flexible");

    let r = f.layout(root, 320, 480);
    let pinned_natural = natural_size(&f.tree, pinned, 0, &f.backend).0;

    assert_eq!(
        (r[&splitter].width, r[&splitter].height),
        (320, 480),
        "the splitter still fills the mobile viewport"
    );
    assert_eq!(r[&fixed].width, 80, "an explicit width is preserved");
    assert_eq!(
        r[&pinned].width, pinned_natural,
        "an explicit non-expanding policy keeps its natural width"
    );
    assert_eq!(
        r[&flexible].width,
        320 - 80 - pinned_natural - 2 * SPACING,
        "only the default pane takes the remaining splitter space"
    );
    assert_eq!(r[&flexible].x + r[&flexible].width, 320);

    let mut v = Fixture::new();
    v.backend.set_mobile_layout(true);
    let vroot = v.container(None, "VStack");
    let vsplitter = v.tree.add_node(WidgetKind::Splitter, Some(vroot));
    v.tree.set_tag(vsplitter, "Splitter".to_string());
    v.tree
        .set_prop(vsplitter, PropKind::Orientation, PropValue::Bool(false));
    let fixed_height = v.leaf(vsplitter, WidgetKind::Text, "Top");
    v.tree.set_fixed_size(fixed_height, None, Some(60));
    let bottom = v.leaf(vsplitter, WidgetKind::Text, "Bottom");

    let vr = v.layout(vroot, 300, 400);
    assert_eq!(
        (vr[&vsplitter].width, vr[&vsplitter].height),
        (300, 400),
        "the vertical splitter fills the mobile viewport"
    );
    assert_eq!(
        vr[&fixed_height].height, 60,
        "an explicit height is preserved"
    );
    assert_eq!(
        vr[&bottom].height,
        400 - 60 - SPACING,
        "the default pane takes the remaining height"
    );
}

#[test]
fn desktop_splitter_keeps_its_minimum_width_policy() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let splitter = f.tree.add_node(WidgetKind::Splitter, Some(root));
    f.tree.set_tag(splitter, "Splitter".to_string());
    f.tree
        .set_prop(splitter, PropKind::Orientation, PropValue::Bool(true));
    f.leaf(splitter, WidgetKind::Text, "Left");
    f.leaf(splitter, WidgetKind::Text, "Right");
    let table = f.leaf(root, WidgetKind::Table, "");

    assert_eq!(f.tree.node(splitter).hor_policy, Policy::Minimum);
    let _ = f.layout(root, 500, 100);
    let (splitter_w, _) = natural_size(&f.tree, splitter, 0, &f.backend);
    let r = f.layout(root, 500, 100);

    assert_eq!(
        r[&splitter].width, splitter_w,
        "on desktop a splitter stays at its natural width next to an expanding sibling"
    );
    assert_eq!(r[&table].x, splitter_w + SPACING);
    assert_eq!(
        r[&table].x + r[&table].width,
        500,
        "the expanding sibling takes the surplus"
    );
}

#[test]
fn mobile_minimum_size_clamps_self_drawn_and_leaf_hints_to_natural_size() {
    let mut f = Fixture::new();
    f.backend.set_mobile_layout(true);
    let root = f.container(None, "VStack");
    let icon = f.self_drawn(root, (16, 12));
    let short = f.leaf(root, WidgetKind::Text, "x");
    let large = f.self_drawn(root, (300, 200));
    let _ = f.layout(root, 320, 480);

    assert_eq!(natural_size(&f.tree, icon, 0, &f.backend), (16, 12));
    assert_eq!(
        minimum_size(&f.tree, icon, 0, &f.backend),
        (16, 12),
        "a small SelfDrawn widget's floor is its MinSizeHint clamped to its drawn size"
    );
    assert_eq!(natural_size(&f.tree, short, 0, &f.backend), (11, 20));
    assert_eq!(
        minimum_size(&f.tree, short, 0, &f.backend),
        (11, 20),
        "MinSizeHint may not exceed a leaf's natural size"
    );
    assert_eq!(natural_size(&f.tree, large, 0, &f.backend), (300, 200));
    assert_eq!(
        minimum_size(&f.tree, large, 0, &f.backend),
        (40, 20),
        "a large SelfDrawn canvas shrinks to its MinSizeHint instead of its natural size"
    );
    assert_eq!(
        minimum_size(&f.tree, root, 0, &f.backend),
        (40, 12 + SPACING + 20 + SPACING + 20)
    );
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
            assert!(
                w.iter().all(|&x| x >= 0),
                "no column may be given away: {w:?}"
            );
        }
    }
}

// ── Resize / shrinking ────────────────────────────────────────────────────

#[test]
fn a_self_drawn_widget_measures_its_intrinsic_size_not_its_last_canvas() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let drawn = f.self_drawn(root, (760, 520));
    f.tree.set_fixed_size(drawn, None, None);

    assert_eq!(natural_size(&f.tree, root, 0, &f.backend), (760, 520));

    // A fixed geometry from a previous frame (the old canvas props) must not
    // feed back into the next layout pass's natural size.
    let r1 = f.layout(root, 1240, 820);
    assert_eq!((r1[&drawn].width, r1[&drawn].height), (1240, 820));
    let r2 = f.layout(root, 920, 600);
    assert_eq!((r2[&drawn].width, r2[&drawn].height), (920, 600));
    assert_eq!(natural_size(&f.tree, root, 0, &f.backend), (760, 520));
}

#[test]
fn minimum_size_fixed_container_wins_over_content_floor() {
    let mut f = Fixture::new();
    let outer = f.container(None, "HStack");
    let root = f.container(Some(outer), "VStack");
    let child = f.leaf(root, WidgetKind::Table, "");
    f.tree.set_min_size(child, Some(200), Some(120));
    f.tree.set_fixed_size(root, Some(80), Some(60));

    let (w, h) = minimum_size(&f.tree, root, 0, &f.backend);
    assert_eq!(
        (w, h),
        (80, 60),
        "fixed container size must override child floors"
    );
    assert_eq!(natural_size(&f.tree, outer, 0, &f.backend), (80, 60));
}

#[test]
fn minimum_size_keeps_non_expanding_children_at_their_natural_size() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let button = f.leaf(root, WidgetKind::Button, "Save");
    let table = f.leaf(root, WidgetKind::Table, "");
    f.tree.set_hor_policy(table, Policy::Expanding);

    let (bw, _) = natural_size(&f.tree, button, 0, &f.backend);
    let (min_w, _) = minimum_size(&f.tree, root, 0, &f.backend);
    assert!(
        min_w >= bw + SPACING,
        "non-expanding button must keep its natural width in the floor: {min_w} vs {bw}"
    );
}

#[test]
fn minimum_size_honors_fixed_leaf_floors_and_allows_zero_floors() {
    let mut f = Fixture::new();
    let root = f.container(None, "HStack");
    let fixed_leaf = f.leaf(root, WidgetKind::Table, "");
    f.tree.set_hor_policy(fixed_leaf, Policy::Expanding);
    f.tree.set_vert_policy(fixed_leaf, Policy::Expanding);
    f.tree.set_min_size(fixed_leaf, Some(80), Some(60));
    f.tree.set_fixed_size(fixed_leaf, Some(160), Some(48));
    // Fixed wins over minimum exactly like measure().
    assert_eq!(minimum_size(&f.tree, fixed_leaf, 0, &f.backend), (160, 48));
    assert_eq!(minimum_size(&f.tree, root, 0, &f.backend), (160, 48));

    let mut f2 = Fixture::new();
    let root2 = f2.container(None, "HStack");
    let elastic = f2.self_drawn(root2, (300, 200));
    f2.tree.set_hor_policy(elastic, Policy::Expanding);
    f2.tree.set_vert_policy(elastic, Policy::Expanding);
    assert_eq!(minimum_size(&f2.tree, elastic, 0, &f2.backend), (0, 0));
    assert_eq!(minimum_size(&f2.tree, root2, 0, &f2.backend), (0, 0));

    let native = f2.leaf(root2, WidgetKind::TextField, "");
    assert_eq!(minimum_size(&f2.tree, native, 0, &f2.backend), (0, 0));

    let mut f3 = Fixture::new();
    let root3 = f3.container(None, "HStack");
    let fixed_drawn = f3.self_drawn(root3, (300, 200));
    f3.tree.set_hor_policy(fixed_drawn, Policy::Expanding);
    f3.tree.set_vert_policy(fixed_drawn, Policy::Expanding);
    f3.tree.set_fixed_size(fixed_drawn, Some(220), Some(110));
    assert_eq!(
        minimum_size(&f3.tree, fixed_drawn, 0, &f3.backend),
        (220, 110)
    );
}

#[test]
fn resizing_shrinks_expanding_tracks_through_nested_splitter_and_stack() {
    let mut f = Fixture::new();
    let root = f.container(None, "VStack");
    f.tree.set_prop(root, PropKind::Spacing, PropValue::Int(0));
    let splitter = f.tree.add_node(WidgetKind::Splitter, Some(root));
    f.tree.set_tag(splitter, "Splitter".to_string());
    f.tree
        .set_prop(splitter, PropKind::Orientation, PropValue::Bool(true));
    f.tree
        .set_prop(splitter, PropKind::Spacing, PropValue::Int(4));
    f.tree.set_hor_policy(splitter, Policy::Expanding);
    f.tree.set_vert_policy(splitter, Policy::Expanding);

    let sidebar = f.container(Some(splitter), "VStack");
    f.tree.set_fixed_size(sidebar, Some(252), None);
    f.tree.set_min_size(sidebar, Some(210), None);
    f.tree.set_vert_policy(sidebar, Policy::Expanding);
    let table = f.leaf(sidebar, WidgetKind::Table, "");
    f.tree.set_fixed_size(table, None, Some(112));

    let right = f.container(Some(splitter), "VStack");
    f.tree.set_hor_policy(right, Policy::Expanding);
    f.tree.set_vert_policy(right, Policy::Expanding);
    f.tree.set_prop(right, PropKind::Spacing, PropValue::Int(0));
    let header = f.container(Some(right), "HStack");
    f.leaf(header, WidgetKind::Text, "Title");
    f.leaf(header, WidgetKind::Button, "Theme");
    f.leaf(right, WidgetKind::HLine, "");
    let drawn = f.self_drawn(right, (760, 520));
    f.tree.set_hor_policy(drawn, Policy::Expanding);
    f.tree.set_vert_policy(drawn, Policy::Expanding);
    f.leaf(right, WidgetKind::HLine, "");
    let composer = f.container(Some(right), "HStack");
    let input = f.leaf(composer, WidgetKind::TextArea, "");
    f.tree.set_fixed_size(input, None, Some(84));
    let footer = f.container(Some(right), "HStack");
    f.leaf(footer, WidgetKind::Text, "status");

    let (min_w, min_h) = minimum_size(&f.tree, root, 0, &f.backend);
    assert!(
        min_w <= 920,
        "minimum width must allow the declared floor: {min_w}"
    );
    assert!(
        min_h <= 600,
        "minimum height must allow the declared floor: {min_h}"
    );

    let big = f.layout(root, 1240, 820);
    assert_eq!(big[&splitter].width, 1240);
    assert_eq!(big[&splitter].height, 820);
    // The right pane absorbs all surplus beside the fixed sidebar.
    assert_eq!(big[&right].x, 252 + 4);
    assert_eq!(big[&right].width, 1240 - 252 - 4);
    assert_eq!(big[&drawn].width, big[&right].width);
    assert_eq!(
        big[&drawn].x + big[&drawn].width,
        big[&right].x + big[&right].width
    );
    assert!(big[&drawn].y + big[&drawn].height < big[&right].y + big[&right].height);

    let small = f.layout(root, 920, 600);
    assert_eq!(small[&splitter].width, 920);
    assert_eq!(small[&splitter].height, 600);
    assert_eq!(small[&sidebar].width, 252);
    assert_eq!(small[&right].x, 252 + 4);
    assert_eq!(small[&right].width, 920 - 252 - 4);
    assert_eq!(small[&drawn].width, small[&right].width);
    assert_eq!(small[&right].x + small[&right].width, 920);
    // The expanding self-drawn pane shrank vertically, and the footer stays in
    // the window instead of being pushed below the bottom edge.
    assert!(small[&drawn].height < big[&drawn].height);
    assert!(small[&footer].y + small[&footer].height <= 600);
    assert_eq!(small[&footer].y + small[&footer].height, 600);
    assert!(small[&drawn].height > 0);
    // And the same widget still measures its intrinsic preferred size.
    assert_eq!(natural_size(&f.tree, drawn, 0, &f.backend), (760, 520));
}
