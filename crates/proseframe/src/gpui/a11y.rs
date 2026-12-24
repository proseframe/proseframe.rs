#[cfg(feature = "gpui")]
use gpui::accesskit;

#[cfg(feature = "gpui")]
pub(crate) fn reading_order(
    elements: &[accesskit::NodeId],
    hosted: &[(usize, usize)],
    runs: &[(accesskit::NodeId, usize)],
) -> Option<Vec<accesskit::NodeId>> {
    if elements.len() != hosted.len() {
        return None;
    }
    let mut after: Vec<(usize, usize, accesskit::NodeId)> = hosted
        .iter()
        .zip(elements)
        .map(|(&(last, level), &id)| (last, level, id))
        .collect();
    after.sort_by_key(|&(last, level, _)| (last, std::cmp::Reverse(level)));
    let mut out = Vec::with_capacity(elements.len() + runs.len());
    let mut next = 0;
    for &(id, block) in runs {
        while let Some(&(last, _, element)) = after.get(next)
            && last < block
        {
            out.push(element);
            next += 1;
        }
        out.push(id);
    }
    out.extend(after[next..].iter().map(|&(_, _, element)| element));
    Some(out)
}

#[cfg(all(target_os = "macos", feature = "gpui"))]
pub(crate) fn install_macos_focus_forwarder() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for name in ["GPUIWindow", "GPUIPanel"] {
            let Some(class) = objc2::runtime::AnyClass::get(name) else {
                continue;
            };
            let sel = objc2::sel!(accessibilityFocusedUIElement);
            if class.instance_methods().iter().any(|m| m.name() == sel) {
                continue;
            }
            // Safety: the class is a subclass of `NSWindow` (GPUI builds
            // both from `NSWindow` / `NSPanel`), this crate is linked into
            // the binary for its lifetime, and the method is added once.
            unsafe { accesskit_macos::add_focus_forwarder_to_window_class(name) };
        }
    });
}

#[cfg(not(all(target_os = "macos", feature = "gpui")))]
pub(crate) fn install_macos_focus_forwarder() {}

#[cfg(all(test, feature = "gpui"))]
mod tests {
    use super::*;

    #[test]
    fn a_hosted_element_reads_after_its_nodes_text() {
        use gpui::accesskit::NodeId;
        let runs: Vec<(NodeId, usize)> = (0..5).map(|b| (NodeId(100 + b as u64), b)).collect();
        let elements = [NodeId(1), NodeId(2)];
        let hosted = [(2, 0), (2, 1)];
        let order = reading_order(&elements, &hosted, &runs).unwrap();
        assert_eq!(
            order,
            [
                NodeId(100),
                NodeId(101),
                NodeId(102),
                NodeId(2),
                NodeId(1),
                NodeId(103),
                NodeId(104),
            ]
        );
        let order = reading_order(&[NodeId(9)], &[(7, 0)], &runs).unwrap();
        assert_eq!(order.last(), Some(&NodeId(9)));
        assert_eq!(reading_order(&[], &hosted, &runs), None);
    }
}
