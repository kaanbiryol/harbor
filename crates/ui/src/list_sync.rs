use std::ops::Range;

use gpui::ListState;

/// The smallest splice that turns `previous` into `next`: the replaced range of `previous`
/// and how many items replace it, or `None` when the slices are equal.
pub(crate) fn list_splice<T: PartialEq>(
    previous: &[T],
    next: &[T],
) -> Option<(Range<usize>, usize)> {
    let prefix_len = previous
        .iter()
        .zip(next)
        .take_while(|(previous, next)| previous == next)
        .count();

    if prefix_len == previous.len() && prefix_len == next.len() {
        return None;
    }

    let mut previous_suffix_start = previous.len();
    let mut next_suffix_start = next.len();
    while previous_suffix_start > prefix_len
        && next_suffix_start > prefix_len
        && previous[previous_suffix_start - 1] == next[next_suffix_start - 1]
    {
        previous_suffix_start -= 1;
        next_suffix_start -= 1;
    }

    Some((
        prefix_len..previous_suffix_start,
        next_suffix_start - prefix_len,
    ))
}

pub(crate) fn sync_virtual_list_item_count(list_state: &ListState, item_count: usize) {
    let current_item_count = list_state.item_count();
    if current_item_count == item_count {
        return;
    }

    if current_item_count == 0 {
        list_state.reset(item_count);
    } else {
        list_state.splice(0..current_item_count, item_count);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{ListAlignment, ListOffset, px};

    use super::*;

    #[test]
    fn splice_covers_only_the_changed_middle() {
        assert_eq!(
            list_splice(&[1, 2, 3, 4], &[1, 2, 9, 3, 4]),
            Some((2..2, 1))
        );
        assert_eq!(list_splice(&[1, 2, 3], &[1, 3]), Some((1..2, 0)));
        assert_eq!(list_splice(&[1, 2], &[1, 2]), None);
    }

    #[test]
    fn sync_virtual_list_item_count_keeps_empty_list_at_top_when_items_arrive() {
        let list_state = ListState::new(0, ListAlignment::Top, px(160.0));
        list_state.scroll_to(ListOffset::default());

        sync_virtual_list_item_count(&list_state, 6);

        let scroll_top = list_state.logical_scroll_top();
        assert_eq!(scroll_top.item_ix, 0);
        assert_eq!(scroll_top.offset_in_item, px(0.0));
    }
}
