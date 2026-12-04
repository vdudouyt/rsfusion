use widgetlab::tree::{WidgetKind, WidgetTree};
use widgetlab::types::{PropKind, PropValue, Rect};

fn is_collapsed(tree: &WidgetTree, id: widgetlab::tree::EltId) -> bool {
    matches!(
        tree.get_prop(id, PropKind::Geometry),
        Some(PropValue::Rect(Rect {
            width: 0,
            height: 0,
            ..
        }))
    )
}

#[test]
fn selected_tab_page_hides_the_other_page_subtree() {
    let mut tree = WidgetTree::new();
    let root = tree.add_node(WidgetKind::Window, None);
    let tab_box = tree.add_node(WidgetKind::Container, Some(root));
    tree.set_tag(tab_box, "TabBox".to_string());
    let _tabs = tree.add_node(WidgetKind::TabBar, Some(tab_box));
    let general = tree.add_node(WidgetKind::Container, Some(tab_box));
    tree.set_tag(general, "TabPanel".to_string());
    let general_text = tree.add_node(WidgetKind::Text, Some(general));
    let advanced = tree.add_node(WidgetKind::Container, Some(tab_box));
    tree.set_tag(advanced, "TabPanel".to_string());
    let advanced_text = tree.add_node(WidgetKind::Text, Some(advanced));

    tree.set_prop(tab_box, PropKind::SelectedIndex, PropValue::Int(1));
    tree.sync_tab_box();

    assert_eq!(
        tree.get_prop(general, PropKind::Visible),
        Some(&PropValue::Bool(false))
    );
    assert_eq!(
        tree.get_prop(advanced, PropKind::Visible),
        Some(&PropValue::Bool(true))
    );
    assert!(is_collapsed(&tree, general_text));
    assert!(!is_collapsed(&tree, advanced_text));
}

#[test]
fn a_tab_bar_click_updates_its_parent_tab_box() {
    let mut tree = WidgetTree::new();
    let root = tree.add_node(WidgetKind::Window, None);
    let tab_box = tree.add_node(WidgetKind::Container, Some(root));
    tree.set_tag(tab_box, "TabBox".to_string());
    let tabs = tree.add_node(WidgetKind::TabBar, Some(tab_box));

    tree.select_tab_box(tabs, 1);

    assert_eq!(
        tree.get_prop(tab_box, PropKind::SelectedIndex),
        Some(&PropValue::Int(1))
    );
}

#[test]
fn tab_strip_keeps_its_height_when_the_box_grows() {
    use widgetlab::layout::compute_layout;
    use widgetlab::ports::dummy::DummyBackend;
    use widgetlab::types::Policy;

    let mut tree = WidgetTree::new();
    let root = tree.add_node(WidgetKind::Window, None);
    let tab_box = tree.add_node(WidgetKind::Container, Some(root));
    tree.set_tag(tab_box, "TabBox".to_string());
    let tabs = tree.add_node(WidgetKind::TabBar, Some(tab_box));
    let page = tree.add_node(WidgetKind::Container, Some(tab_box));
    tree.set_tag(page, "TabPanel".to_string());
    tree.set_vert_policy(page, Policy::Expanding);
    tree.node_mut(page).vert_policy_explicit = true;
    tree.set_prop(tab_box, PropKind::SelectedIndex, PropValue::Int(0));
    tree.sync_tab_box();

    let backend = DummyBackend::new();
    let short = compute_layout(&tree, root, 400, 180, 0, &backend);
    let tall = compute_layout(&tree, root, 400, 360, 0, &backend);
    let rect = |rects: &[(widgetlab::tree::EltId, Rect)], id| {
        rects
            .iter()
            .find(|(node, _)| *node == id)
            .map(|(_, rect)| *rect)
            .unwrap()
    };
    let short_tab = rect(&short, tabs);
    let tall_tab = rect(&tall, tabs);
    let short_page = rect(&short, page);
    let tall_page = rect(&tall, page);

    assert_eq!(short_tab.height, tall_tab.height);
    assert!(tall_page.height > short_page.height);
}
