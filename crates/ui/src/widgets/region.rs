use gpui::{
    AnyElement, Context, Entity, IntoElement, Render, Subscription, WeakEntity, Window, div,
    prelude::*,
};

use crate::async_updates::log_entity_update_error;

/// A cached slice of a view rendered as its own view. Scrolling a list notifies the view
/// that renders it, so keeping each scrollable area in its own view means a scroll frame
/// only rebuilds that area instead of the whole window.
pub(crate) struct WorkspaceRegion<V: 'static> {
    source: WeakEntity<V>,
    render: fn(&mut V, &mut Context<V>) -> AnyElement,
    _subscription: Subscription,
}

impl<V: 'static> WorkspaceRegion<V> {
    pub(crate) fn new(
        source: &Entity<V>,
        render: fn(&mut V, &mut Context<V>) -> AnyElement,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            source: source.downgrade(),
            render,
            _subscription: cx.observe(source, |_, _, cx| cx.notify()),
        }
    }
}

impl<V: 'static> Render for WorkspaceRegion<V> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.source.update(cx, self.render) {
            Ok(content) => Some(content),
            Err(error) => {
                log_entity_update_error("failed to render workspace region", error);
                None
            }
        };

        div().size_full().flex().flex_col().children(content)
    }
}
