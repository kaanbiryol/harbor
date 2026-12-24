use std::ops::Range;

use gpui::{ListOffset, ListState};

/// The smallest splice that turns `previous` into `next`: the replaced range of `previous`
/// and how many items replace it, or `None` when the slices are equal.
fn list_splice<T: PartialEq>(previous: &[T], next: &[T]) -> Option<(Range<usize>, usize)> {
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

/// Turns the rows of `list_state` from `previous` into `next`. The row at the top of the view
/// stays there if it is still one of them: a splice alone moves a position inside the replaced
/// range to its start.
pub(crate) fn sync_list_rows<T: PartialEq>(list_state: &ListState, previous: &[T], next: &[T]) {
    let Some((replaced, inserted_count)) = list_splice(previous, next) else {
        return;
    };
    let top = list_state.logical_scroll_top();
    let inserted = &next[replaced.start..replaced.start + inserted_count];
    let kept_top = replaced
        .contains(&top.item_ix)
        .then(|| {
            inserted
                .iter()
                .position(|row| *row == previous[top.item_ix])
        })
        .flatten();

    list_state.splice(replaced.clone(), inserted_count);
    if let Some(index) = kept_top {
        list_state.scroll_to(ListOffset {
            item_ix: replaced.start + index,
            offset_in_item: top.offset_in_item,
        });
    }
}

/// Adds or removes rows at the end, so the rows being read stay in place.
pub(crate) fn sync_virtual_list_item_count(list_state: &ListState, item_count: usize) {
    let current_item_count = list_state.item_count();
    if current_item_count == item_count {
        return;
    }

    if current_item_count == 0 {
        list_state.reset(item_count);
    } else {
        let kept = current_item_count.min(item_count);
        list_state.splice(kept..current_item_count, item_count - kept);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{ListAlignment, px};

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
    fn rows_changing_above_and_below_keep_the_top_row() {
        let previous = [1, 2, 3, 4, 5];
        let list_state = ListState::new(previous.len(), ListAlignment::Top, px(160.0));
        list_state.scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(7.0),
        });

        sync_list_rows(&list_state, &previous, &[1, 9, 9, 2, 3, 4, 8, 5]);

        let top = list_state.logical_scroll_top();
        assert_eq!((top.item_ix, top.offset_in_item), (4, px(7.0)));
        assert_eq!(list_state.item_count(), 8);
    }

    #[test]
    fn loading_more_rows_keeps_the_place() {
        let list_state = ListState::new(100, ListAlignment::Top, px(160.0));
        list_state.scroll_to(ListOffset {
            item_ix: 50,
            offset_in_item: px(7.0),
        });

        sync_virtual_list_item_count(&list_state, 150);

        let top = list_state.logical_scroll_top();
        assert_eq!((top.item_ix, top.offset_in_item), (50, px(7.0)));
        assert_eq!(list_state.item_count(), 150);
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
