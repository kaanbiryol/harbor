use crate::gpui_component::input::Textarea;

use super::*;
use crate::async_updates::SessionUpdateExt;
use crate::icons::Octicon;
use crate::pull_request_detail::panels::render_review_markdown_state;
use crate::widgets::palette_overlay::render_key_hint;

impl PullRequestDetailView {
    pub(super) fn render_description_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let editing = self.description_editing();

        div()
            .debug_selector(|| "pull-request-overview-description".to_string())
            .w_full()
            .min_w_0()
            .pb_2()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(color::text_primary())
                    .child("Description"),
            )
            .when(!editing, |element| {
                element.child(
                    Button::new("edit-pull-request-description")
                        .accessibility_label("Edit description")
                        .icon(Octicon::Pencil)
                        .xsmall()
                        .ghost()
                        .tooltip("Edit description if your GitHub permissions allow it")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.start_pull_request_description_edit(window, cx);
                        })),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_description_block(
        &self,
        index: usize,
        is_last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.overview_state.description_block_state(index) else {
            return div().into_any_element();
        };
        let selector = format!("pull-request-overview-description-block-{index}");
        let view = cx.entity().downgrade();
        let content = div()
            .min_w_0()
            .text_sm()
            .text_color(color::text_secondary())
            .child(
                render_review_markdown_state(&state).on_task_toggle(move |event, window, cx| {
                    view.update_or_log(cx, "failed to toggle description task", |view, cx| {
                        view.toggle_pull_request_description_task(
                            index,
                            event.marker_range(),
                            event.checked(),
                            window,
                            cx,
                        );
                    });
                }),
            )
            .into_any_element();

        render_description_body(selector, content, is_last)
    }

    pub(super) fn render_empty_description(&self) -> AnyElement {
        let content = div()
            .text_sm()
            .text_color(color::text_muted())
            .child("No description")
            .into_any_element();
        render_description_body(
            "pull-request-overview-description-empty".to_string(),
            content,
            true,
        )
    }

    pub(super) fn render_description_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let saving = self
            .action_runtime
            .pull_request_description_action_running();
        let description_input = self.pull_request_editor.description_input.clone();
        let content = div()
            .w_full()
            .min_w_0()
            // Styled like the comment box: one bordered field with its actions inside it.
            .child(
                div()
                    .rounded_lg()
                    .border_1()
                    .border_color(color::border())
                    .bg(color::input_background())
                    .px_1()
                    .child(
                        Textarea::new(&description_input)
                            .w_full()
                            .appearance(false)
                            .bordered(false),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_1()
                            .pb_1p5()
                            .pr_1()
                            .child(
                                Button::new("cancel-pull-request-description")
                                    .label("Cancel")
                                    .xsmall()
                                    .ghost()
                                    .disabled(saving)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.cancel_pull_request_description_edit(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("save-pull-request-description")
                                    .xsmall()
                                    .ghost()
                                    .loading(saving)
                                    .disabled(saving)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child("Save")
                                            .child(render_key_hint("⌘"))
                                            .child(render_key_hint("↵")),
                                    )
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.save_pull_request_description(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element();

        render_description_body(
            "pull-request-overview-description-editor".to_string(),
            content,
            true,
        )
    }
}

fn render_description_body(selector: String, content: AnyElement, is_last: bool) -> AnyElement {
    let body = div()
        .debug_selector(move || selector.clone())
        .w_full()
        .min_w_0()
        .when(!is_last, |element| element.pb_2())
        .child(content);

    div().w_full().child(body).into_any_element()
}
