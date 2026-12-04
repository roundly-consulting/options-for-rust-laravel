//! Opt-in per-option authorization: the hooks, the actor, the bypass and the gate.

#![allow(missing_docs)]

mod common;

use std::sync::Arc;

use common::{Secret, Team, Theme, User};
use laravel::testing::prelude::*;
use options_for_rust_laravel::data::OptionPayload;
use options_for_rust_laravel::{
    HasOptions, OptionEntry, OptionGate, OptionsError, Setting, acting_as, current_actor, options, set_current_actor,
    without_authorization,
};
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

fn create_enforcing() -> Application {
    common::configure()
        .with_envs([("OPTIONS_AUTHORIZATION", "true")])
        .create()
}

// Every call site wants the `Option` that `acting_as` and the hooks take.
#[allow(clippy::unnecessary_wraps)]
fn actor(user: &User) -> Option<ModelRef> {
    Some(user.option_owner())
}

#[laravel::test(app = common::create)]
async fn the_hooks_are_ignored_while_authorization_is_off(_app: Application) -> laravel::Result<()> {
    Secret::global().set("x").await?;
    assert_eq!(Secret::global().get().await?.as_deref(), Some("x"));
    Ok(())
}

#[laravel::test(app = create_enforcing)]
async fn a_guest_may_neither_read_nor_write(_app: Application) -> laravel::Result<()> {
    let read = Secret::global().get().await.err();
    assert_eq!(
        read.map(|error| error.to_string()).as_deref(),
        Some("Not authorized to read option [secret].")
    );
    let write = Secret::global().set("x").await.err();
    assert_eq!(
        write.map(|error| error.to_string()).as_deref(),
        Some("Not authorized to write option [secret].")
    );
    let forget = Secret::global().forget().await.err();
    assert!(matches!(forget, Some(OptionsError::UnauthorizedWrite { .. })));
    let has = Secret::global().has().await.err();
    assert!(matches!(has, Some(OptionsError::UnauthorizedRead { .. })));
    Ok(())
}

#[laravel::test(app = create_enforcing)]
async fn the_hooks_see_the_actor_and_the_owner(_app: Application) -> laravel::Result<()> {
    let user = common::user().await?;
    let other = common::user().await?;
    let owner = actor(&user);

    acting_as(owner.clone(), async {
        assert_eq!(current_actor().await, owner);
        Secret::scoped(owner.clone()).set("mine").await?;
        assert_eq!(Secret::scoped(owner.clone()).get().await?.as_deref(), Some("mine"));
        Ok::<_, OptionsError>(())
    })
    .await?;

    let denied = acting_as(actor(&other), Secret::scoped(owner.clone()).set("theirs"))
        .await
        .err();
    assert!(matches!(denied, Some(OptionsError::UnauthorizedWrite { .. })));
    let read = acting_as(actor(&other), Secret::scoped(owner.clone()).get()).await?;
    assert_eq!(read.as_deref(), Some("mine"));
    assert_eq!(current_actor().await, None, "the actor is restored");

    without_authorization(Secret::global().set("system")).await?;
    assert_eq!(
        without_authorization(Secret::global().get()).await?.as_deref(),
        Some("system")
    );
    Ok(())
}

#[laravel::test(app = create_enforcing)]
async fn the_request_actor_comes_from_the_middleware(_app: Application) -> laravel::Result<()> {
    let user = common::user().await?;
    set_current_actor(actor(&user)).await;
    assert_eq!(current_actor().await, actor(&user));
    assert_eq!(Secret::global().get().await?, None);
    set_current_actor(None).await;
    assert!(Secret::global().get().await.is_err());
    Ok(())
}

#[laravel::test(app = create_enforcing)]
async fn listings_and_exports_leave_out_what_the_actor_may_not_read(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    without_authorization(async {
        Secret::global().set("hidden").await?;
        Theme::global().set("dark").await?;
        Theme::of(&team).set("blue").await?;
        options()
            .await?
            .import(vec![OptionPayload::global("unregistered", Some("x".into()))])
            .await?;
        Ok::<_, OptionsError>(())
    })
    .await?;

    let api = options().await?;
    assert_eq!(
        api.all(None).await?,
        vec![("theme".to_owned(), Some("dark".to_owned()))]
    );
    let exported: Vec<String> = api
        .export(None, false)
        .await?
        .into_iter()
        .map(|payload| payload.key)
        .collect();
    assert_eq!(exported, ["theme", "theme"]);

    let all = without_authorization(api.all(None)).await?;
    assert_eq!(all.len(), 3);
    Ok(())
}

#[laravel::test(app = create_enforcing)]
async fn an_import_needs_every_row_to_be_writable(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    let api = options().await?;
    let refused = api
        .import(vec![
            OptionPayload::global("theme", Some("dark".into())),
            OptionPayload::global("secret", Some("x".into())),
        ])
        .await
        .err();
    assert!(matches!(refused, Some(OptionsError::UnauthorizedWrite { ref key }) if key == "secret"));
    assert!(
        without_authorization(api.all(None)).await?.is_empty(),
        "nothing imported"
    );

    let unknown = api.import(vec![OptionPayload::global("nope", None)]).await.err();
    assert!(matches!(unknown, Some(OptionsError::UnauthorizedWrite { .. })));
    let missing_owner = api
        .import(vec![OptionPayload::scoped(
            "theme",
            None,
            Some(&ModelRef::new("team", 999)),
        )])
        .await
        .err();
    assert!(matches!(missing_owner, Some(OptionsError::UnauthorizedWrite { .. })));
    let unregistered_owner = api
        .import(vec![OptionPayload::scoped(
            "theme",
            None,
            Some(&ModelRef::new("planet", 1)),
        )])
        .await
        .err();
    assert!(matches!(
        unregistered_owner,
        Some(OptionsError::UnauthorizedWrite { .. })
    ));

    assert_eq!(
        api.import(vec![OptionPayload::scoped(
            "theme",
            Some("blue".into()),
            Some(&team.option_owner())
        )])
        .await?,
        1
    );
    Ok(())
}

struct DenyWrites;

#[async_trait]
impl OptionGate for DenyWrites {
    async fn allows(
        &self,
        ability: &str,
        _actor: Option<&ModelRef>,
        option: &OptionEntry,
        _owner: Option<&ModelRef>,
    ) -> bool {
        !(ability == "option.write" && option.key() == "theme")
    }
}

fn create_gated() -> Application {
    common::configure()
        .with_envs([
            ("OPTIONS_AUTHORIZATION", "true"),
            ("OPTIONS_AUTHORIZATION_GATE", "true"),
        ])
        .create()
}

#[laravel::test(app = create_gated)]
async fn the_gate_is_consulted_after_the_hooks(app: Application) -> laravel::Result<()> {
    // No gate bound yet: the hooks decide alone.
    Theme::global().set("dark").await?;

    app.swap_as(Arc::new(DenyWrites) as Arc<dyn OptionGate>);
    let denied = Theme::global().set("blue").await.err();
    assert!(matches!(denied, Some(OptionsError::UnauthorizedWrite { .. })));
    assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
    let _: Option<Team> = None;
    let _ = json!(null);
    Ok(())
}
