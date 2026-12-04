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
    let panels = tree.add_node(WidgetKind::Container, Some(root));
    tree.set_tag(panels, "TabPanels".to_string());
    let general = tree.add_node(WidgetKind::Container, Some(panels));
    tree.set_tag(general, "TabPanel".to_string());
    let general_text = tree.add_node(WidgetKind::Text, Some(general));
    let advanced = tree.add_node(WidgetKind::Container, Some(panels));
    tree.set_tag(advanced, "TabPanel".to_string());
    let advanced_text = tree.add_node(WidgetKind::Text, Some(advanced));

    tree.set_prop(panels, PropKind::SelectedIndex, PropValue::Int(1));
    tree.sync_tab_panels();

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
fn a_tab_bar_click_updates_its_sibling_panels() {
    let mut tree = WidgetTree::new();
    let root = tree.add_node(WidgetKind::Window, None);
    let tab_box = tree.add_node(WidgetKind::Container, Some(root));
    tree.set_tag(tab_box, "TabBox".to_string());
    let tabs = tree.add_node(WidgetKind::TabBar, Some(tab_box));
    let panels = tree.add_node(WidgetKind::Container, Some(tab_box));
    tree.set_tag(panels, "TabPanels".to_string());

    tree.select_tab_panels(tabs, 1);

    assert_eq!(
        tree.get_prop(panels, PropKind::SelectedIndex),
        Some(&PropValue::Int(1))
    );
}
