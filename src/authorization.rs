//! Opt-in per-option authorization (`OPTIONS_AUTHORIZATION=true`).
//!
//! The PHP twin asks `Auth::user()`. Laravel Rust has no type-erased current user, so the actor
//! is a [`ModelRef`]: the one [`acting_as`] runs a future as, else the one a host middleware
//! set for the request with [`set_current_actor`], else none (a guest).

use std::sync::{Arc, Mutex, PoisonError};

use laravel::context::Context;
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::config::OptionsConfig;
use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::registry::OptionRegistry;
use crate::setting::OptionEntry;

tokio::task_local! {
    static ACTING: Option<ModelRef>;
    static BYPASS: bool;
}

/// Runs `future` authorizing option access as `actor` (`None`: a guest).
pub async fn acting_as<F: Future>(actor: Option<ModelRef>, future: F) -> F::Output {
    ACTING.scope(actor, future).await
}

/// Runs `future` with authorization switched off, as the console commands and the PHP twin's
/// system code do.
pub async fn without_authorization<F: Future>(future: F) -> F::Output {
    BYPASS.scope(true, future).await
}

#[derive(Debug, Default)]
struct ActorSlot(Mutex<Option<ModelRef>>);

/// The context's actor slot (one per request, command or job), or `None` outside the
/// application.
async fn actor_slot() -> Option<Arc<ActorSlot>> {
    Context::current()?;
    Some(laravel::once(|| async { Arc::new(ActorSlot::default()) }).await)
}

/// Sets the request's actor: call it from the host's authentication middleware. It lives for
/// the request (or command, or job) only.
pub async fn set_current_actor(actor: Option<ModelRef>) {
    if let Some(slot) = actor_slot().await {
        *slot.0.lock().unwrap_or_else(PoisonError::into_inner) = actor;
    }
}

/// The actor option access is authorized as right now.
pub async fn current_actor() -> Option<ModelRef> {
    if let Ok(actor) = ACTING.try_with(Clone::clone) {
        return actor;
    }
    let slot = actor_slot().await?;
    slot.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The application-wide check the PHP twin's `option.read` / `option.write` Gate abilities
/// make. Bind one with `app.instance_as(Arc::new(MyGate) as Arc<dyn OptionGate>)`; it is
/// consulted with `OPTIONS_AUTHORIZATION_GATE=true`.
#[async_trait]
pub trait OptionGate: Send + Sync {
    /// Whether `actor` may perform `ability` (`option.read` or `option.write`) on the option in
    /// `owner`'s scope.
    async fn allows(
        &self,
        ability: &str,
        actor: Option<&ModelRef>,
        option: &OptionEntry,
        owner: Option<&ModelRef>,
    ) -> bool;
}

/// The enforcement the actions and the fake share.
#[derive(Debug, Clone)]
pub(crate) struct Authorizer {
    config: OptionsConfig,
}

impl Authorizer {
    pub(crate) fn new(config: OptionsConfig) -> Self {
        Self { config }
    }

    /// Whether access is enforced right now: enabled and not bypassed.
    pub(crate) fn enforcing(&self) -> bool {
        self.config.authorization_enabled && !BYPASS.try_with(|bypass| *bypass).unwrap_or(false)
    }

    pub(crate) async fn allows_read(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> bool {
        if !self.enforcing() {
            return true;
        }
        let actor = current_actor().await;
        option.authorize_read(actor.as_ref(), owner) && self.gate("option.read", actor.as_ref(), option, owner).await
    }

    pub(crate) async fn allows_write(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> bool {
        if !self.enforcing() {
            return true;
        }
        let actor = current_actor().await;
        option.authorize_write(actor.as_ref(), owner) && self.gate("option.write", actor.as_ref(), option, owner).await
    }

    pub(crate) async fn read(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        if self.allows_read(option, owner).await {
            Ok(())
        } else {
            Err(OptionsError::UnauthorizedRead {
                key: option.key().to_owned(),
            })
        }
    }

    pub(crate) async fn write(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        if self.allows_write(option, owner).await {
            Ok(())
        } else {
            Err(OptionsError::UnauthorizedWrite {
                key: option.key().to_owned(),
            })
        }
    }

    async fn gate(
        &self,
        ability: &str,
        actor: Option<&ModelRef>,
        option: &OptionEntry,
        owner: Option<&ModelRef>,
    ) -> bool {
        if !self.config.authorization_use_gate {
            return true;
        }
        match laravel::resolve::<dyn OptionGate>().await {
            Ok(gate) => gate.allows(ability, actor, option, owner).await,
            Err(_) => true,
        }
    }

    /// The payloads the actor may read: all of them when not enforcing. A key no registered
    /// option answers for, or an owner with no row, can't be checked and is left out.
    pub(crate) async fn readable_payloads(
        &self,
        registry: &OptionRegistry,
        payloads: Vec<OptionPayload>,
    ) -> Result<Vec<OptionPayload>, OptionsError> {
        if !self.enforcing() {
            return Ok(payloads);
        }
        let mut readable = Vec::new();
        for payload in payloads {
            if self.allows_payload(registry, &payload, true).await? {
                readable.push(payload);
            }
        }
        Ok(readable)
    }

    /// Refuses an import unless the actor may write every payload; unknown keys and missing
    /// owners are refused.
    pub(crate) async fn authorize_import(
        &self,
        registry: &OptionRegistry,
        payloads: &[OptionPayload],
    ) -> Result<(), OptionsError> {
        if !self.enforcing() {
            return Ok(());
        }
        for payload in payloads {
            if !self.allows_payload(registry, payload, false).await? {
                return Err(OptionsError::UnauthorizedWrite {
                    key: payload.key.clone(),
                });
            }
        }
        Ok(())
    }

    async fn allows_payload(
        &self,
        registry: &OptionRegistry,
        payload: &OptionPayload,
        read: bool,
    ) -> Result<bool, OptionsError> {
        let Some(option) = registry.for_key(&payload.key) else {
            return Ok(false);
        };
        let owner = payload.owner();
        if let Some(owner) = &owner
            && !owner_exists(registry, owner).await?
        {
            return Ok(false);
        }
        Ok(if read {
            self.allows_read(&option, owner.as_ref()).await
        } else {
            self.allows_write(&option, owner.as_ref()).await
        })
    }
}

/// Whether `owner` is a registered owner model with a row.
pub(crate) async fn owner_exists(registry: &OptionRegistry, owner: &ModelRef) -> Result<bool, OptionsError> {
    let Some(entry) = registry.owner_entry(&owner.kind) else {
        return Ok(false);
    };
    let id = match &owner.id {
        package_toolkit_for_rust_laravel::reference::RefKey::Int(id) => *id,
        package_toolkit_for_rust_laravel::reference::RefKey::String(id) => match id.parse() {
            Ok(id) => id,
            Err(_) => return Ok(false),
        },
    };
    Ok((entry.exists)(id).await?)
}
