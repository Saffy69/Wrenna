//! All GitHub and system keychain work runs on the app's Tokio runtime.
use super::*;
use api::{GitHub, Session};
use std::future::Future;

impl Snapshot {
    fn new(mut data: api::Profile, session: Option<Session>) -> Self {
        let avatar = data.avatar.take().and_then(images::thumbnail);
        Self {
            data,
            avatar,
            session,
        }
    }
}

impl Profile {
    fn begin(&mut self, request: Request, token: api::CancellationToken) -> u64 {
        self.cancel();
        self.token = Some(token);
        self.request = Some(request);
        self.error = None;
        self.selected = None;
        self.scroll = ScrollHandle::new();
        self.generation
    }

    fn current(&self, generation: u64) -> bool {
        self.generation == generation && self.request.is_some()
    }

    fn leave_account(&mut self) -> bool {
        self.replace(None);
        self.storage_notice = None;
        self.forget_after_save = self.storage == Some(Storage::Save);
        std::mem::take(&mut self.saved)
    }

    // Return true only if a save raced with sign-out and requires cleanup.
    fn finish_storage(&mut self, change: Storage, ok: bool) -> bool {
        self.storage = None;
        if std::mem::take(&mut self.forget_after_save) {
            return ok;
        }
        self.removal_failed = change == Storage::Forget && !ok;
        self.storage_notice = Some(match (change, ok) {
            (Storage::Save, true) => {
                self.saved = self.signed_in().is_some();
                "Sign-in saved in the system keychain."
            }
            (Storage::Save, false) => {
                "Couldn’t save to the keychain. You can keep using this session."
            }
            (_, true) => {
                self.saved = false;
                "Saved sign-in removed."
            }
            (_, false) => {
                "Couldn’t remove the saved sign-in. Unlock the keychain and try Forget saved sign-in again."
            }
        });
        false
    }

    fn failed(&mut self, error: GitHubError) {
        self.cancel();
        match error {
            GitHubError::Cancelled => return,
            GitHubError::InvalidSession => {
                self.leave_account();
                self.navigate(Page::Account);
            }
            GitHubError::InvalidClient | GitHubError::DeviceFlowDisabled => {
                self.navigate(Page::Setup)
            }
            _ => (),
        }
        self.error = Some(error);
    }
}

impl ForgeShell {
    fn github_job<T, F>(
        &mut self,
        request: Request,
        work: impl FnOnce(api::CancellationToken) -> F,
        success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        F: Future<Output = Result<T, GitHubError>> + Send + 'static,
    {
        let token = self.runtime.child_token();
        let generation = self.profile.begin(request, token.clone());
        self.ui.field = None;
        let task = self.runtime.spawn(work(token));
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or(Err(GitHubError::Response));
            let _ = this.update(cx, |s, cx| {
                if request == Request::Restore {
                    s.profile.storage = None;
                    cx.notify();
                }
                if !s.profile.current(generation) {
                    return;
                }
                match result {
                    Ok(value) => success(s, value, cx),
                    Err(error) => s.profile.failed(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_github(&mut self, snapshot: Snapshot) {
        self.profile.replace(Some(snapshot));
        self.profile_page(Page::GitHub);
    }

    pub(super) fn lookup_github(&mut self, login: String, cx: &mut Context<Self>) {
        if self.profile.signed_in().is_some() {
            return;
        }
        self.github_job(
            Request::Lookup,
            move |cancel| async move {
                let profile = GitHub::new(cancel)?.lookup(&login).await?;
                Ok(Snapshot::new(profile, None))
            },
            |s, snapshot, _| s.show_github(snapshot),
            cx,
        );
    }

    pub(super) fn start_device_flow(&mut self, id: String, cx: &mut Context<Self>) {
        if self.profile.snapshot.is_some() {
            return;
        }
        self.device_flow(id, false, cx);
    }
    pub(super) fn start_repository_flow(&mut self, id: String, cx: &mut Context<Self>) {
        self.profile.replace(None);
        self.ui.stop_chat();
        self.ui.hub = Default::default();
        self.device_flow(id, true, cx);
    }
    fn device_flow(&mut self, id: String, repositories: bool, cx: &mut Context<Self>) {
        self.github_job(
            Request::Code,
            move |cancel| async move {
                let api = GitHub::new(cancel)?;
                if repositories {
                    api.begin_repository_sign_in(&id).await
                } else {
                    api.begin_sign_in(&id).await
                }
            },
            |s, prompt, cx| {
                let code = Prompt {
                    code: prompt.user_code().to_string(),
                    expires: Instant::now() + prompt.remaining(),
                    copied: false,
                };
                s.github_job(
                    Request::Authorize,
                    move |cancel| async move { GitHub::new(cancel)?.authorize(prompt).await },
                    |s, session, cx| s.fetch_account(session, Some(false), cx),
                    cx,
                );
                s.profile.prompt = Some(code);
                // Refresh only the visible countdown, never log or persist the code.
                let generation = s.profile.generation;
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        if this
                            .update(cx, |s, cx| {
                                if !s.profile.current(generation) {
                                    return false;
                                }
                                cx.notify();
                                true
                            })
                            .ok()
                            != Some(true)
                        {
                            break;
                        }
                    }
                })
                .detach();
            },
            cx,
        );
    }

    fn fetch_account(&mut self, session: Session, saved: Option<bool>, cx: &mut Context<Self>) {
        self.github_job(
            Request::Refresh,
            move |cancel| async move {
                let data = GitHub::new(cancel)?.me(&session).await?;
                Ok(Snapshot::new(data, Some(session)))
            },
            move |s, snapshot, _| {
                // A save or forget may have completed during a refresh.
                if let Some(saved) = saved {
                    s.profile.saved = saved;
                }
                s.show_github(snapshot)
            },
            cx,
        );
    }

    pub(super) fn refresh_github(&mut self, cx: &mut Context<Self>) {
        if let Some(snapshot) = &self.profile.snapshot {
            if let Some(session) = &snapshot.session {
                self.fetch_account(session.clone(), None, cx);
            } else {
                self.lookup_github(snapshot.data.login.clone(), cx);
            }
        }
    }

    pub(super) fn restore_github(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.profile;
        if p.storage.is_some() || p.snapshot.is_some() {
            return;
        }
        p.storage = Some(Storage::Restore);
        p.storage_notice = None;
        let store = p.store.clone();
        self.github_job(
            Request::Restore,
            move |_| async move { store.restore().await },
            |s, session, cx| {
                if let Some(session) = session {
                    s.fetch_account(session, Some(true), cx);
                } else {
                    s.profile.cancel();
                    s.profile.storage_notice = Some("No sign-in is saved on this device.");
                }
            },
            cx,
        );
    }

    pub(super) fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.ui.stop_chat();
        self.ui.hub = Default::default();
        let forget = self.profile.leave_account();
        self.profile_page(Page::Workspace);
        if forget {
            self.change_saved_login(Storage::Forget, cx);
        }
    }

    // A keychain write cannot be recalled once the OS starts it. Keep its
    // lifetime separate from navigation, and honor sign-out during a save.
    pub(super) fn change_saved_login(&mut self, change: Storage, cx: &mut Context<Self>) {
        let p = &mut self.profile;
        if p.storage.is_some() {
            return;
        }
        let session = p.signed_in().and_then(|s| s.session.clone());
        if change == Storage::Save && session.is_none() {
            return;
        }
        p.storage = Some(change);
        p.storage_notice = None;
        let store = p.store.clone();
        let task = self.runtime.spawn(async move {
            match (change, session) {
                (Storage::Save, Some(session)) => store.save(&session).await,
                (Storage::Forget, _) => store.forget().await,
                _ => Err(GitHubError::Keychain),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or(Err(GitHubError::Keychain));
            let _ = this.update(cx, |s, cx| {
                let p = &mut s.profile;
                if p.finish_storage(change, result.is_ok()) {
                    s.change_saved_login(Storage::Forget, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending() -> Profile {
        let mut p = Profile::default();
        p.begin(Request::Authorize, api::CancellationToken::new());
        p.prompt = Some(Prompt {
            code: "TEST-CODE".into(),
            expires: Instant::now() + Duration::from_secs(30),
            copied: false,
        });
        p
    }

    #[test]
    fn only_the_active_request_can_complete() {
        let mut p = pending();
        let old = p.generation;
        let cancel = p.token.clone().unwrap();
        let current = p.begin(Request::Lookup, api::CancellationToken::new());
        assert!(cancel.is_cancelled());
        assert!(p.prompt.is_none());
        assert!(!p.current(old) && p.current(current));
        p.reset();
        assert!(!p.current(current));
        assert!(p.token.is_none());
    }

    #[test]
    fn authorization_errors_clear_the_prompt_and_return_to_a_safe_page() {
        for error in [
            GitHubError::Denied,
            GitHubError::Expired,
            GitHubError::Cancelled,
            GitHubError::InvalidClient,
            GitHubError::InvalidSession,
        ] {
            let mut p = pending();
            p.failed(error);
            assert!(p.prompt.is_none() && p.request.is_none() && p.token.is_none());
            assert_eq!(p.error, (error != GitHubError::Cancelled).then_some(error));
            if error == GitHubError::InvalidClient {
                assert_eq!(p.page, Page::Setup);
            }
            if error == GitHubError::InvalidSession {
                assert_eq!(p.page, Page::Account);
            }
        }
    }

    #[test]
    fn sign_out_during_save_cleans_up_only_the_new_entry() {
        for succeeded in [true, false] {
            let mut p = pending();
            p.storage = Some(Storage::Save);
            assert!(!p.leave_account());
            p.reset();
            assert_eq!(p.finish_storage(Storage::Save, succeeded), succeeded);
            assert!(p.storage.is_none() && !p.saved && !p.forget_after_save);
            assert!(!p.finish_storage(Storage::Forget, false));
            assert!(p.storage_notice.unwrap().contains("Couldn’t remove"));
        }
    }

    #[test]
    fn public_snapshots_do_not_become_shell_identity() {
        let snapshot = Snapshot::new(
            api::Profile {
                source: Source::Public,
                repository_access: api::RepositoryAccess::Profile,
                login: "sample".into(),
                name: None,
                bio: None,
                location: None,
                joined: None,
                public_repos: None,
                public_gists: None,
                followers: Some(0),
                following: None,
                avatar: Some(vec![1, 2, 3]),
                events: Ok(vec![]),
                repositories: Err(GitHubError::RateLimited),
                fetched_at: chrono::Utc::now(),
            },
            None,
        );
        assert!(snapshot.avatar.is_none());
        let mut p = Profile::default();
        p.replace(Some(snapshot));
        p.navigate(Page::GitHub);
        p.failed(GitHubError::Timeout);
        assert!(p.snapshot.is_some() && p.signed_in().is_none());
        p.reset();
        assert_eq!(p.page, Page::Workspace);
        assert!(p.snapshot.is_none());
    }
}
