//! Apply scoped owner authorization and credential lifetime.
use super::*;
use std::{sync::TryLockError, time::Instant};

const CREDENTIAL_IDLE_SECONDS: u64 = 7_200;

pub struct ArtifactFrameGrant {
    generation: Arc<()>,
    valid_until: u64,
}

impl Service {
    pub fn owner(&self) -> Context {
        Context {
            principal: format!("owner-{}", self.store.root_id()),
            profile: None,
        }
    }
    #[cfg(test)]
    pub(super) fn preflight_started(&self) {
        let hook = self.preflight_hook.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
    }
    pub(super) fn refresh_acceptance(
        &self,
        context: &Context,
        request: &Request,
        cancellation: &CancellationToken,
        _guard: &std::sync::MutexGuard<'_, ()>,
    ) -> Result<Option<Response>> {
        let policy = self.policy(context)?;
        if let Some(response) = self
            .store
            .replay_with_clock(&context.principal, request, || self.clock.now())?
        {
            return self.replay_view(context, request, response).map(Some);
        }
        if policy
            .as_ref()
            .is_some_and(|profile| !profile.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Current command authority was revoked during preflight",
            ));
        }
        if cancellation.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Request cancelled before fresh acceptance",
            ));
        }
        Ok(None)
    }
    pub fn client_lease_allowed(&self, context: &Context) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && !profile.client_sessions
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "This profile does not admit editor-client leases",
            ));
        }
        Ok(())
    }
    pub fn busy(&self) -> bool {
        self.pending.load(Ordering::Acquire) != 0
            || self.dispatch_recovery_active()
            || self.requests.available_permits() < 16
    }
    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.events.subscribe()
    }
    pub fn profile_context(&self, name: &str) -> Result<Context> {
        let profile: AccessProfile =
            self.store.get(&named("profile", name)?)?.ok_or_else(|| {
                DomainError::new(
                    "PROFILE_NOT_FOUND",
                    "Explicit access profile does not exist",
                )
            })?;
        if !profile.enabled {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Access profile is revoked",
            ));
        }
        Ok(Context {
            principal: profile.principal,
            profile: Some(profile.id),
        })
    }
    pub(super) fn policy(&self, context: &Context) -> Result<Option<AccessProfile>> {
        match &context.profile {
            None if context.principal == self.owner().principal => Ok(None),
            Some(name) => {
                let profile: AccessProfile =
                    self.store.get(&named("profile", name)?)?.ok_or_else(|| {
                        DomainError::new("PERMISSION_DENIED", "Access profile is missing")
                    })?;
                if !profile.enabled || profile.principal != context.principal {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Access profile is revoked or mismatched",
                    ));
                }
                Ok(Some(profile))
            }
            None => Err(DomainError::new(
                "PERMISSION_DENIED",
                "Owner authority cannot be selected by a caller",
            )),
        }
    }
    pub(super) fn object(&self, context: &Context, id: &str, creator: &str) -> Result<()> {
        if let Some(profile) = self.policy(context)?
            && !profile.allows_asset(creator)
        {
            tracing::warn!(target: crate::runtime::LOG_TARGET, principal=%context.principal, object_id=id, creator, policy_revision=profile.revision, "Creator-scoped asset access denied");
            return Err(DomainError::object_not_found());
        }
        Ok(())
    }
    pub(super) fn object_action(
        &self,
        context: &Context,
        kind: ObjectKind,
        id: &str,
        creator: &str,
        action: ObjectAction,
    ) -> Result<()> {
        Self::require_object_action(
            context,
            self.policy(context)?.as_ref(),
            kind,
            id,
            creator,
            action,
        )
    }
    pub(super) fn require_object_action(
        context: &Context,
        policy: Option<&AccessProfile>,
        kind: ObjectKind,
        id: &str,
        creator: &str,
        action: ObjectAction,
    ) -> Result<()> {
        if let Some(profile) = policy
            && !profile.allows_object(kind, id, creator, action)
        {
            tracing::warn!(target: crate::runtime::LOG_TARGET, principal=%context.principal, object_id=id, creator, kind=?kind, action=?action, policy_revision=profile.revision, "Object action denied under current policy");
            return Err(DomainError::object_not_found());
        }
        Ok(())
    }
    pub(super) fn engine(&self) -> Result<&Engine> {
        self.engine
            .get()
            .map(|configured| &configured.engine)
            .ok_or_else(|| {
                DomainError::new(
                    "COMPONENT_UNAVAILABLE",
                    "No admitted FFmpeg/ffprobe component profile is installed",
                )
            })
    }
    pub fn authenticate(&self, token: &str) -> Result<Context> {
        self.authenticate_at(token, None, true)
    }
    pub fn authenticate_at(
        &self,
        token: &str,
        origin: Option<&str>,
        active: bool,
    ) -> Result<Context> {
        let _admission = self.ordinary_admission()?;
        let _guard = self.credentials.lock().map_err(|_| lock_error())?;
        let now = self.clock.now()?;
        let (key, mut credential) = self.validated_credential_locked(token, origin, now)?;
        if active && now > credential.last_active {
            credential.last_active = now;
            self.store.put(&key, &credential)?;
        }
        Ok(credential.context)
    }

    /// Authenticate an already selected scoped downloader without refreshing its activity.
    pub fn authenticate_artifact_frame(
        &self,
        token: &str,
        origin: Option<&str>,
        expected: &Context,
    ) -> Result<ArtifactFrameGrant> {
        let _admission = self.ordinary_admission()?;
        let generation = self.credentials.lock().map_err(|_| lock_error())?;
        let (_, credential) = self.validated_credential_locked(token, origin, self.clock.now()?)?;
        if credential.context.principal != expected.principal
            || credential.context.profile != expected.profile
        {
            return Err(DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Artifact transport authority changed",
            ));
        }
        Ok(ArtifactFrameGrant {
            generation: generation.clone(),
            valid_until: credential.expires.min(
                credential
                    .last_active
                    .saturating_add(CREDENTIAL_IDLE_SECONDS),
            ),
        })
    }

    /// Hand off the frame under the same lock as durable credential revocation.
    ///
    /// The callback only constructs the transport frame. If another operation holds
    /// the lock, or the grant changed or expired, return the frame for reauthentication.
    pub fn try_handoff_artifact_frame<T, R>(
        &self,
        grant: &ArtifactFrameGrant,
        frame: T,
        handoff: impl FnOnce(T) -> R,
    ) -> Result<std::result::Result<R, T>> {
        let generation = match self.credentials.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Ok(Err(frame)),
            Err(TryLockError::Poisoned(_)) => return Err(lock_error()),
        };
        if Arc::ptr_eq(&generation, &grant.generation)
            && self
                .clock
                .try_now()?
                .is_some_and(|now| now < grant.valid_until)
        {
            Ok(Ok(handoff(frame)))
        } else {
            Ok(Err(frame))
        }
    }

    // Caller holds ordinary admission and the credential mutex, in that order.
    fn validated_credential_locked(
        &self,
        token: &str,
        origin: Option<&str>,
        now: u64,
    ) -> Result<(String, Credential)> {
        if token.len() > 256 {
            return Err(DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Invalid credential",
            ));
        }
        let key = format!(
            "credential/{}",
            hex::encode(Sha256::digest(token.as_bytes()))
        );
        let credential: Credential = self.store.get(&key)?.ok_or_else(|| {
            DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Credential is missing or revoked",
            )
        })?;
        if credential.revoked
            || credential.epoch != self.epoch
            || now >= credential.expires
            || now.saturating_sub(credential.last_active) >= CREDENTIAL_IDLE_SECONDS
            || credential.origin.as_deref() != origin
            || credential.audience != self.origin_generation(origin)?
        {
            return Err(DomainError::new(
                "AUTHENTICATION_REQUIRED",
                "Credential expired or owner epoch changed",
            ));
        }
        self.policy(&credential.context)?;
        Ok((key, credential))
    }
    pub fn release_private_credential(&self, token: &str, context: &Context) -> Result<()> {
        if context.profile.is_none() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Only a scoped credential can release itself",
            ));
        }
        let _admission = self.ordinary_admission()?;
        let mut generation = self.credentials.lock().map_err(|_| lock_error())?;
        let (key, credential) = self.validated_credential_locked(token, None, self.clock.now()?)?;
        if credential.context.principal != context.principal
            || credential.context.profile != context.profile
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The authenticated context does not own this credential",
            ));
        }
        *generation = Arc::new(());
        self.store.remove(&key)
    }
    fn origin_generation(&self, origin: Option<&str>) -> Result<u64> {
        let generations = self.origins.lock().map_err(|_| lock_error())?;
        Ok(origin
            .and_then(|origin| generations.get(origin))
            .copied()
            .unwrap_or(0))
    }
    pub fn advance_origin(&self, origin: &str) -> Result<()> {
        let mut credentials = self.credentials.lock().map_err(|_| lock_error())?;
        let mut generations = self.origins.lock().map_err(|_| lock_error())?;
        update_origin(origin, &mut credentials, &mut generations)
    }

    /// Advance an unpublished listener's audience from bounded blocking work.
    pub fn advance_origin_before(
        &self,
        origin: &str,
        cancel: &CancellationToken,
        expires: Instant,
    ) -> Result<()> {
        let mut credentials = lock_origin_before(&self.credentials, cancel, expires)?;
        let mut generations = lock_origin_before(&self.origins, cancel, expires)?;
        check_origin_startup(cancel, expires)?;
        update_origin(origin, &mut credentials, &mut generations)
    }
    pub fn credential(&self, name: &str) -> Result<String> {
        self.credential_for_origin(name, None)
    }
    pub fn credential_for_origin(&self, name: &str, origin: Option<String>) -> Result<String> {
        self.credential_for_origin_bound(name, origin, None)
            .map(|(bearer, _)| bearer)
    }
    pub fn credential_for_origin_bound(
        &self,
        name: &str,
        origin: Option<String>,
        expected_principal: Option<&str>,
    ) -> Result<(String, Context)> {
        self.issue_scoped_credential(name, origin, expected_principal, None)
    }
    pub fn credential_for_origin_bound_before(
        &self,
        name: &str,
        origin: Option<String>,
        expected_principal: Option<&str>,
        expires: Instant,
    ) -> Result<(String, Context)> {
        self.issue_scoped_credential(name, origin, expected_principal, Some(expires))
    }
    fn issue_scoped_credential(
        &self,
        name: &str,
        origin: Option<String>,
        expected_principal: Option<&str>,
        expires: Option<Instant>,
    ) -> Result<(String, Context)> {
        let _admission = self.ordinary_admission()?;
        let _guard = self.credentials.lock().map_err(|_| lock_error())?;
        let check_deadline = || {
            if expires.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(DomainError::new(
                    "REQUEST_TIMEOUT",
                    "Bounded request deadline exceeded",
                ));
            }
            Ok(())
        };
        check_deadline()?;
        let context = self.profile_context(name)?;
        if expected_principal.is_some_and(|principal| principal != context.principal) {
            return Err(DomainError::new(
                "PRINCIPAL_CHANGED",
                "The selected profile no longer names the adapter's original principal",
            ));
        }
        let now = self.clock.now()?;
        let mut live = 0;
        for (key, credential) in self.store.rows::<Credential>("credential/", 10000)? {
            if credential.revoked
                || credential.epoch != self.epoch
                || credential.expires <= now
                || now.saturating_sub(credential.last_active) >= CREDENTIAL_IDLE_SECONDS
                || credential.audience != self.origin_generation(credential.origin.as_deref())?
            {
                self.store.remove(&key)?;
            } else if credential.context.principal == context.principal {
                live += 1;
            }
        }
        check_deadline()?;
        if live >= 32 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Profile credential quota reached",
            ));
        }
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let key = format!(
            "credential/{}",
            hex::encode(Sha256::digest(token.as_bytes()))
        );
        let credential = Credential {
            context: context.clone(),
            epoch: self.epoch.clone(),
            expires: now.checked_add(8 * 3600).ok_or_else(|| {
                DomainError::new("RESOURCE_LIMIT", "Credential clock range exhausted")
            })?,
            last_active: now,
            audience: self.origin_generation(origin.as_deref())?,
            origin,
            revoked: false,
        };
        check_deadline()?;
        if let Some(expires) = expires {
            self.store
                .put_credential_before(&key, &credential, expires)?;
        } else {
            self.store.put(&key, &credential)?;
        }
        Ok((token, context))
    }
}

fn check_origin_startup(cancel: &CancellationToken, expires: Instant) -> Result<()> {
    if Instant::now() >= expires {
        return Err(DomainError::new(
            "REQUEST_TIMEOUT",
            "Bounded request deadline exceeded",
        ));
    }
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Public listener startup stopped",
        ));
    }
    Ok(())
}

fn lock_origin_before<'a, T>(
    mutex: &'a Mutex<T>,
    cancel: &CancellationToken,
    expires: Instant,
) -> Result<std::sync::MutexGuard<'a, T>> {
    loop {
        check_origin_startup(cancel, expires)?;
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(_)) => return Err(lock_error()),
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(5))
            }
        }
    }
}

fn update_origin(
    origin: &str,
    credentials: &mut Arc<()>,
    generations: &mut HashMap<String, u64>,
) -> Result<()> {
    if generations.len() >= 128 && !generations.contains_key(origin) {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Public audience transition quota reached; restart after work drains",
        ));
    }
    let generation = generations.entry(origin.into()).or_default();
    *generation = generation
        .checked_add(1)
        .ok_or_else(|| DomainError::new("RESOURCE_LIMIT", "Audience generation exhausted"))?;
    *credentials = Arc::new(());
    Ok(())
}
