use std::{future::Future, sync::Arc};

use gpui::{AppContext, Context, Task, WeakEntity, Window};
use harbor_github::GitHubApi;

/// Pins a request to the credentials in use now, so work that makes several requests does
/// not change accounts partway through.
pub(crate) fn github_api_for_request(github_api: &Arc<dyn GitHubApi>) -> Arc<dyn GitHubApi> {
    github_api.snapshot().unwrap_or_else(|| github_api.clone())
}

pub(crate) fn log_entity_update_error(context: &'static str, error: impl std::fmt::Display) {
    tracing::warn!(%error, "{}", context);
}

/// An entity whose async results belong to one GitHub sign-in. Results that arrive after the
/// session changed are dropped.
pub(crate) trait SessionEntity: Sized + 'static {
    fn session_generation(&self) -> u64;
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
/// `spawn_in_session` for results that need the window, such as ones that reset an input.
pub(crate) fn spawn_in_window_session<V: SessionEntity, T: Send + 'static>(
    view: &V,
    context: &'static str,
    work: impl Future<Output = T> + Send + 'static,
    apply: impl FnOnce(&mut V, T, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Task<()> {
    let generation = view.session_generation();
    cx.spawn_in(window, async move |this, cx| {
        let output = cx.background_spawn(work).await;
        this.update_window_in_session_or_log(cx, generation, context, move |view, window, cx| {
            apply(view, output, window, cx);
            cx.notify();
        });
    })
}

pub(crate) fn spawn_in_session<V: SessionEntity, T: Send + 'static>(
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
