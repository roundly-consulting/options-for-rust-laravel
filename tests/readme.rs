//! The README's usage example, run as written.

mod common;

use std::sync::Arc;

use common::{Team, Theme};
use laravel::testing::prelude::*;
use options_for_rust_laravel::{HasOptions, OptionsApi, OptionsFake, Setting, options};
use serde_json::json;

#[laravel::test(app = common::create)]
async fn the_readme_example_works(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let team = common::team().await?;

    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    Theme::global().set("dark").await?;
    team.option::<Theme>().set("blue").await?;
    assert_eq!(team.option::<Theme>().get().await?.as_deref(), Some("blue"));
    team.option::<Theme>().forget().await?;
    assert_eq!(team.option::<Theme>().get().await?.as_deref(), Some("light"));
    assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_readme_fake_records_writes(app: Application) -> laravel::Result<()> {
    let fake = Arc::new(OptionsFake::replacing(&*options().await?));
    app.swap_as(fake.clone() as Arc<dyn OptionsApi>);

    Theme::global().set("dark").await?;
    fake.assert_set(&Theme::entry(), Some(&json!("dark")), None);
    let _: Option<&Team> = None;
    Ok(())
}
