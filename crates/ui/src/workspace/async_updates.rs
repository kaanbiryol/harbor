use std::future::Future;

use gpui::{AppContext, Context, Task, WeakEntity, Window};

use crate::{
    pull_request_detail::PullRequestDetailView,
    workspace::{AppView, log_entity_update_error},
};

/// An entity whose async results belong to one GitHub sign-in. Results that arrive after the
/// session changed are dropped.
pub(crate) trait SessionEntity: Sized + 'static {
    fn session_generation(&self) -> u64;
}

impl SessionEntity for AppView {
    fn session_generation(&self) -> u64 {
        self.auth_generation
    }
}

impl SessionEntity for PullRequestDetailView {
    fn session_generation(&self) -> u64 {
        self.auth_generation
    }
}

pub(crate) trait SessionUpdateExt<T: SessionEntity> {
    fn update_in_session_or_log<C, R>(
        &self,
        cx: &mut C,
        generation: u64,
        context: &'static str,
        update: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> Option<R>
    where
        C: AppContext,
    {
        self.update_or_log(cx, context, |view, cx| {
            (view.session_generation() == generation).then(|| update(view, cx))
        })
        .flatten()
    }

    fn update_window_in_session_or_log<C, R>(
        &self,
        cx: &mut C,
        generation: u64,
        context: &'static str,
        update: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
    ) -> Option<R>
    where
        C: AppContext,
    {
        self.update_in_or_log(cx, context, |view, window, cx| {
            (view.session_generation() == generation).then(|| update(view, window, cx))
        })
        .flatten()
    }

    fn update_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> Option<R>
    where
        C: AppContext;

    fn update_in_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
    ) -> Option<R>
    where
        C: AppContext;
}

impl<T: SessionEntity> SessionUpdateExt<T> for WeakEntity<T> {
    fn update_or_log<C, R>(
        &self,
        cx: &mut C,
        context: &'static str,
        update: impl FnOnce(&mut T, &mut Context<T>) -> R,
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
        update: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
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

/// Runs `work` off the UI thread, then hands its output to `apply` if the auth session that
/// started it is still current. Callers keep their own staleness checks inside `apply` and
/// decide where to store or detach the returned task.
fn spawn_in_session<V: SessionEntity, T: Send + 'static>(
    view: &V,
    context: &'static str,
    work: impl Future<Output = T> + Send + 'static,
    apply: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Task<()> {
    let generation = view.session_generation();
    cx.spawn(async move |this, cx| {
        let output = cx.background_spawn(work).await;
        this.update_in_session_or_log(cx, generation, context, move |view, cx| {
            apply(view, output, cx);
            cx.notify();
        });
    })
}

impl AppView {
    pub(crate) fn spawn_in_session<T: Send + 'static>(
        &self,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut AppView, T, &mut Context<AppView>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        spawn_in_session(self, context, work, apply, cx)
    }
}

impl PullRequestDetailView {
    pub(crate) fn spawn_in_session<T: Send + 'static>(
        &self,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut PullRequestDetailView, T, &mut Context<PullRequestDetailView>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        spawn_in_session(self, context, work, apply, cx)
    }
}
