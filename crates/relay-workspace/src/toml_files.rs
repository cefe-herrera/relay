//! The TOML shapes of `workspace.toml`, `folder.toml` and environment files.
//!
//! Variables are written as a `[variables]` table (`name = "value"`), which
//! reads and diffs better than an array of tables.

use relay_domain::workspace::FORMAT_VERSION;
use relay_domain::{Auth, Environment, FolderConfig, Variable, WorkspaceConfig, WorkspaceId};
use serde::{Deserialize, Serialize};

fn is_inherit(auth: &Auth) -> bool {
    matches!(auth, Auth::Inherit)
}

fn split(variables: &[Variable]) -> (toml::Table, toml::Table) {
    let mut enabled = toml::Table::new();
    let mut disabled = toml::Table::new();
    for variable in variables.iter().filter(|v| !v.name.trim().is_empty()) {
        let table = if variable.enabled { &mut enabled } else { &mut disabled };
        table.insert(variable.name.trim().to_string(), toml::Value::String(variable.value.clone()));
    }
    (enabled, disabled)
}

fn join(enabled: toml::Table, disabled: toml::Table) -> Vec<Variable> {
    let text = |value: toml::Value| match value {
        toml::Value::String(text) => text,
        other => other.to_string(),
    };
    let mut variables: Vec<Variable> =
        enabled.into_iter().map(|(name, value)| Variable::new(name, text(value))).collect();
    variables.extend(disabled.into_iter().map(|(name, value)| Variable {
        name,
        value: text(value),
        enabled: false,
    }));
    variables
}

#[derive(Serialize, Deserialize)]
struct WorkspaceToml {
    format_version: u32,
    id: WorkspaceId,
    name: String,
    #[serde(default, skip_serializing_if = "is_inherit")]
    auth: Auth,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    variables: toml::Table,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    disabled_variables: toml::Table,
}

#[derive(Default, Serialize, Deserialize)]
struct FolderToml {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    order: Vec<String>,
    #[serde(default, skip_serializing_if = "is_inherit")]
    auth: Auth,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    variables: toml::Table,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    disabled_variables: toml::Table,
}

#[derive(Default, Serialize, Deserialize)]
struct EnvironmentToml {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    protected: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    secrets: Vec<String>,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    variables: toml::Table,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    disabled_variables: toml::Table,
}

/// Raw file contents are upgraded to the current format before they are
/// parsed. Each past version gets one step here; there are none yet.
fn migrate(mut table: toml::Table) -> Result<toml::Table, String> {
    let version = table.get("format_version").and_then(toml::Value::as_integer).unwrap_or(1);
    if version > i64::from(FORMAT_VERSION) {
        return Err(format!(
            "this workspace uses format {version}, newer than this version of Relay understands ({FORMAT_VERSION}). Update Relay to open it."
        ));
    }
    if version < 1 {
        return Err(format!("format_version {version} is not valid"));
    }
    table.insert("format_version".into(), toml::Value::Integer(i64::from(FORMAT_VERSION)));
    Ok(table)
}

pub(crate) fn parse_workspace(source: &str) -> Result<WorkspaceConfig, String> {
    let table: toml::Table = toml::from_str(source).map_err(|e| e.to_string())?;
    let file: WorkspaceToml =
        migrate(table)?.try_into().map_err(|e: toml::de::Error| e.to_string())?;
    Ok(WorkspaceConfig {
        format_version: file.format_version,
        id: file.id,
        name: file.name,
        auth: file.auth,
        variables: join(file.variables, file.disabled_variables),
    })
}

pub(crate) fn write_workspace(config: &WorkspaceConfig) -> Result<String, String> {
    let (variables, disabled_variables) = split(&config.variables);
    toml::to_string(&WorkspaceToml {
        format_version: FORMAT_VERSION,
        id: config.id,
        name: config.name.clone(),
        auth: config.auth.clone(),
        variables,
        disabled_variables,
    })
    .map_err(|e| e.to_string())
}

pub(crate) fn parse_folder(source: &str) -> Result<FolderConfig, String> {
    let file: FolderToml = toml::from_str(source).map_err(|e| e.to_string())?;
    Ok(FolderConfig {
        name: file.name,
        auth: file.auth,
        variables: join(file.variables, file.disabled_variables),
        order: file.order,
    })
}

pub(crate) fn write_folder(config: &FolderConfig) -> Result<String, String> {
    let (variables, disabled_variables) = split(&config.variables);
    toml::to_string(&FolderToml {
        name: config.name.clone(),
        order: config.order.clone(),
        auth: config.auth.clone(),
        variables,
        disabled_variables,
    })
    .map_err(|e| e.to_string())
}

pub(crate) fn parse_environment(name: &str, source: &str) -> Result<Environment, String> {
    let file: EnvironmentToml = toml::from_str(source).map_err(|e| e.to_string())?;
    Ok(Environment {
        name: name.to_string(),
        variables: join(file.variables, file.disabled_variables),
        secrets: file.secrets,
        protected: file.protected,
    })
}

pub(crate) fn write_environment(environment: &Environment) -> Result<String, String> {
    let (variables, disabled_variables) = split(&environment.variables);
    let mut secrets = environment.secrets.clone();
    secrets.sort();
    secrets.dedup();
    toml::to_string(&EnvironmentToml {
        protected: environment.protected,
        secrets,
        variables,
        disabled_variables,
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_config_round_trips_in_a_readable_shape() {
        let config = WorkspaceConfig {
            format_version: FORMAT_VERSION,
            id: WorkspaceId::new(),
            name: "Shop API".into(),
            auth: Auth::Bearer { token: "{{token}}".into() },
            variables: vec![Variable::new("base_url", "http://localhost:8080"), {
                let mut v = Variable::new("old", "x");
                v.enabled = false;
                v
            }],
        };
        let text = write_workspace(&config).expect("serializes");
        assert!(text.contains("[variables]\nbase_url = \"http://localhost:8080\""), "{text}");
        assert!(text.contains("[auth]\ntype = \"bearer\""), "{text}");
        assert_eq!(parse_workspace(&text).expect("parses"), config);
        assert_eq!(
            write_workspace(&parse_workspace(&text).expect("parses")).expect("serializes"),
            text
        );
    }

    #[test]
    fn newer_formats_are_refused_with_an_explanation() {
        let id = WorkspaceId::new();
        let error = parse_workspace(&format!("format_version = 99\nid = \"{id}\"\nname = \"x\"\n"))
            .expect_err("must refuse");
        assert!(error.contains("Update Relay"), "{error}");
    }

    #[test]
    fn environments_keep_secret_names_not_values() {
        let environment = Environment {
            name: "staging".into(),
            variables: vec![Variable::new("base_url", "https://staging.test")],
            secrets: vec!["password".into(), "api_key".into()],
            protected: true,
        };
        let text = write_environment(&environment).expect("serializes");
        assert!(
            text.starts_with("protected = true\nsecrets = [\"api_key\", \"password\"]"),
            "{text}"
        );
        let parsed = parse_environment("staging", &text).expect("parses");
        assert_eq!(parsed.secrets, vec!["api_key".to_string(), "password".to_string()]);
        assert!(parsed.protected);
    }

    #[test]
    fn invalid_toml_is_an_error_with_a_position() {
        let error = parse_folder("name = ").expect_err("invalid");
        assert!(error.contains("line 1"), "{error}");
    }
}
