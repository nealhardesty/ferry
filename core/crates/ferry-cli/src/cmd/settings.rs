//! `ferry settings`: read and change the app-wide settings (SPEC §18).

use std::sync::Arc;

use ferry_ffi::SettingRecord;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const LIST: &[Flag] = &[Flag::switch(
    "changed",
    "only those that are not at their default",
)];

pub(crate) const COMMAND: Command = Command {
    name: "settings",
    summary: "read and change settings",
    about: "Settings are kept in the database, each under a key, as JSON. A value given to\n\
            'set' is read as JSON when it is JSON (true, 600, \"text\", [1,2]) and as plain\n\
            text otherwise. Keys ferry does not know are refused, except under 'app.',\n\
            which is the apps' own.",
    actions: &[
        action!("list", "", "list every setting with its value", LIST, list),
        action!("get", "<key>", "print one setting's value", &[], get),
        action!("set", "<key> <value>", "change a setting", &[], set),
        action!(
            "reset",
            "<key>",
            "put a setting back to its default",
            &[],
            reset
        ),
    ],
};

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let mut settings = core.settings().await?;
    if args.has("changed") {
        settings.retain(|setting| setting.changed);
    }
    app.out.result(&settings, |settings| {
        let rows: Vec<Vec<String>> = settings
            .iter()
            .map(|setting| {
                vec![
                    setting.key.clone(),
                    setting.value_json.clone(),
                    if setting.changed {
                        format!("(default {})", setting.default_json)
                    } else {
                        String::new()
                    },
                ]
            })
            .collect();
        out::table(&["KEY", "VALUE", ""], &rows)
    });
    Ok(())
}

async fn one(app: &App, key: &str) -> Result<SettingRecord, Failure> {
    let core = app.core().await?;
    let value_json = core.setting_json(key.to_owned()).await?;
    let known = core
        .settings()
        .await?
        .into_iter()
        .find(|setting| setting.key == key);
    Ok(known.unwrap_or(SettingRecord {
        key: key.to_owned(),
        default_json: "null".to_owned(),
        changed: value_json != "null",
        value_json,
    }))
}

async fn get(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let key = args.next("<key>")?;
    args.done()?;
    let setting = one(&app, &key).await?;
    app.out
        .result(&setting, |setting| setting.value_json.clone());
    Ok(())
}

async fn set(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let key = args.next("<key>")?;
    let value = args.next("<value>")?;
    args.done()?;
    let json = match serde_json::from_str::<serde_json::Value>(&value) {
        Ok(_) => value,
        Err(_) => serde_json::Value::String(value).to_string(),
    };
    let core = app.core().await?;
    core.set_setting_json(key.clone(), json).await?;
    let setting = one(&app, &key).await?;
    app.out.result(&setting, |_| String::new());
    Ok(())
}

async fn reset(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let key = args.next("<key>")?;
    args.done()?;
    let core = app.core().await?;
    core.reset_setting(key.clone()).await?;
    let setting = one(&app, &key).await?;
    app.out.result(&setting, |_| String::new());
    Ok(())
}
