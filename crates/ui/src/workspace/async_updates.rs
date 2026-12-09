use std::future::Future;

use gpui::{AppContext, Context, Task, WeakEntity, Window};

use crate::workspace::{AppView, log_entity_update_error};

pub(crate) trait AppViewAsyncUpdateExt {
    fn update_in_session_or_log<C, R>(
        &self,
        cx: &mut C,
        generation: u64,
        context: &'static str,
        update: impl FnOnce(&mut AppView, &mut Context<AppView>) -> R,
    ) -> Option<R>
    where
        C: AppContext,
    {
        self.update_or_log(cx, context, |view, cx| {
            (view.auth_generation == generation).then(|| update(view, cx))
        })
        .flatten()
    }

    fn update_window_in_session_or_log<C, R>(
        &self,
        cx: &mut C,
        generation: u64,
        context: &'static str,
        update: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> Option<R>
    where
        C: AppContext,
    {
        self.update_in_or_log(cx, context, |view, window, cx| {
            (view.auth_generation == generation).then(|| update(view, window, cx))
        })
        .flatten()
    }

    fn update_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut AppView, &mut Context<AppView>) -> R,
    ) -> Option<R>
    where
        C: AppContext;

    fn update_in_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> Option<R>
    where
        C: AppContext;
}

impl AppViewAsyncUpdateExt for WeakEntity<AppView> {
    fn update_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut AppView, &mut Context<AppView>) -> R,
    ) -> Option<R>
    where
        C: AppContext,
    {
        match self.update(cx, update) {
            Ok(result) => Some(result),
            Err(error) => {
                log_entity_update_error(context, error);
                None
            }
        }
    }

    fn update_in_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> Option<R>
    where
        C: AppContext,
    {
        match self.update_in(cx, update) {
            Ok(result) => Some(result),
            Err(error) => {
                log_entity_update_error(context, error);
                None
            }
        }
    }
}

impl AppView {
    /// Runs `work` off the UI thread, then hands its output to `apply` if the auth session
    /// that started it is still current. Callers keep their own staleness checks inside
    /// `apply` and decide where to store or detach the returned task.
    pub(crate) fn spawn_in_session<T: Send + 'static>(
        &self,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut AppView, T, &mut Context<AppView>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let auth_generation = self.auth_generation;
        cx.spawn(async move |this, cx| {
            let output = cx.background_spawn(work).await;
            this.update_in_session_or_log(cx, auth_generation, context, move |view, cx| {
                apply(view, output, cx);
                cx.notify();
            });
        })
    }
}
