//! Variable resolution: `{{name}}`, `{{secret:name}}` and `{{$dynamic}}`.
//!
//! The resolver is pure: it receives the layers that apply to a request,
//! already ordered, and a way to look secrets up. It never logs values.

mod dynamic;
mod template;

use std::collections::BTreeSet;

use relay_domain::{VariableLayer, VariableScope};

pub use dynamic::{DYNAMIC_VARIABLES, DynamicSource, SystemDynamic};
pub use template::{Segment, SegmentKind, tokenize};

/// How many nested references a value may go through.
pub const DEFAULT_MAX_DEPTH: usize = 10;

/// Looks a secret up by name. Implemented over the credential store by the
/// application layer, which knows the workspace and environment.
pub trait SecretLookup {
    fn secret(&self, name: &str) -> Result<Option<String>, String>;
}

/// No secrets available: every `{{secret:...}}` is unresolved.
pub struct NoSecrets;

impl SecretLookup for NoSecrets {
    fn secret(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveProblem {
    /// No enabled variable with this name in any layer.
    Unresolved {
        name: String,
    },
    MissingSecret {
        name: String,
    },
    SecretStore {
        name: String,
        message: String,
    },
    /// `a -> b -> a`.
    Cycle {
        chain: Vec<String>,
    },
    TooDeep {
        name: String,
        limit: usize,
    },
    UnknownDynamic {
        name: String,
    },
    /// `{{` without `}}`.
    Unclosed {
        at: usize,
    },
}

impl std::fmt::Display for ResolveProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveProblem::Unresolved { name } => write!(f, "`{{{{{name}}}}}` is not defined"),
            ResolveProblem::MissingSecret { name } => {
                write!(f, "the secret `{name}` has no value in the credential store")
            }
            ResolveProblem::SecretStore { name, message } => {
                write!(f, "the secret `{name}` could not be read: {message}")
            }
            ResolveProblem::Cycle { chain } => {
                write!(f, "variables refer to each other in a loop: {}", chain.join(" -> "))
            }
            ResolveProblem::TooDeep { name, limit } => {
                write!(f, "`{name}` nests more than {limit} references")
            }
            ResolveProblem::UnknownDynamic { name } => {
                write!(f, "`{{{{${name}}}}}` is not a dynamic variable")
            }
            ResolveProblem::Unclosed { at } => write!(f, "`{{{{` at offset {at} is never closed"),
        }
    }
}

/// A variable that took part in a resolution and where its value came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedVariable {
    pub name: String,
    pub scope: VariableScope,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolution {
    /// The text with every resolvable reference substituted. References that
    /// failed are left as written.
    pub text: String,
    pub used: Vec<UsedVariable>,
    pub problems: Vec<ResolveProblem>,
    /// Secret values that were substituted, for redaction.
    pub secret_values: Vec<String>,
}

impl Resolution {
    pub fn is_complete(&self) -> bool {
        self.problems.is_empty()
    }
}

/// One definition of a variable, for showing its origin and what it shadows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub scope: VariableScope,
    pub source: String,
    pub value: String,
    /// The first active definition wins; the rest are shadowed.
    pub active: bool,
}

pub struct Resolver<'a> {
    layers: Vec<&'a VariableLayer>,
    secrets: &'a dyn SecretLookup,
    dynamic: &'a dyn DynamicSource,
    max_depth: usize,
}

impl<'a> Resolver<'a> {
    /// `layers` may come in any order: they are ranked by scope, and layers of
    /// the same scope keep the order given (nearest folder first).
    pub fn new(layers: &'a [VariableLayer]) -> Self {
        let mut ordered: Vec<&VariableLayer> = layers.iter().collect();
        ordered.sort_by_key(|layer| layer.scope);
        Self {
            layers: ordered,
            secrets: &NoSecrets,
            dynamic: &SystemDynamic,
            max_depth: DEFAULT_MAX_DEPTH,
        }
    }

    pub fn with_secrets(mut self, secrets: &'a dyn SecretLookup) -> Self {
        self.secrets = secrets;
        self
    }

    pub fn with_dynamic(mut self, dynamic: &'a dyn DynamicSource) -> Self {
        self.dynamic = dynamic;
        self
    }

    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth.max(1);
        self
    }

    /// Resolves every reference in `template`.
    pub fn resolve(&self, template: &str) -> Resolution {
        let mut out = Resolution::default();
        let mut stack = Vec::new();
        out.text = self.expand(template, &mut stack, &mut out, true);
        dedup(&mut out);
        out
    }

    /// Like [`resolve`](Self::resolve) but secrets are shown as `••••••` and
    /// never read: safe for previews and tooltips.
    pub fn preview(&self, template: &str) -> Resolution {
        let mut out = Resolution::default();
        let mut stack = Vec::new();
        out.text = self.expand(template, &mut stack, &mut out, false);
        dedup(&mut out);
        out
    }

    /// Every definition of `name`, highest priority first.
    pub fn definitions(&self, name: &str) -> Vec<Definition> {
        let mut found = Vec::new();
        for layer in &self.layers {
            for variable in layer.variables.iter().filter(|v| v.enabled && v.name == name) {
                found.push(Definition {
                    scope: layer.scope,
                    source: layer.source.clone(),
                    value: variable.value.clone(),
                    active: found.is_empty(),
                });
            }
        }
        found
    }

    /// Names available for completion: the active definition of each variable.
    pub fn names(&self) -> Vec<(String, VariableScope, String)> {
        let mut seen = BTreeSet::new();
        let mut names = Vec::new();
        for layer in &self.layers {
            for variable in layer.variables.iter().filter(|v| v.enabled && !v.name.is_empty()) {
                if seen.insert(variable.name.clone()) {
                    names.push((variable.name.clone(), layer.scope, layer.source.clone()));
                }
            }
        }
        names.sort_by(|a, b| a.0.cmp(&b.0));
        names
    }

    fn lookup(&self, name: &str) -> Option<(&'a VariableLayer, &'a str)> {
        self.layers.iter().find_map(|layer| {
            layer
                .variables
                .iter()
                .find(|v| v.enabled && v.name == name)
                .map(|v| (*layer, v.value.as_str()))
        })
    }

    fn expand(
        &self,
        template: &str,
        stack: &mut Vec<String>,
        out: &mut Resolution,
        reveal: bool,
    ) -> String {
        let mut text = String::with_capacity(template.len());
        for segment in tokenize(template) {
            let raw = &template[segment.range.clone()];
            match segment.kind {
                SegmentKind::Text => text.push_str(raw),
                SegmentKind::Unclosed => {
                    out.problems.push(ResolveProblem::Unclosed { at: segment.range.start });
                    text.push_str(raw);
                }
                SegmentKind::Dynamic(name) => match self.dynamic.value(&name) {
                    Some(value) => text.push_str(&value),
                    None => {
                        out.problems.push(ResolveProblem::UnknownDynamic { name });
                        text.push_str(raw);
                    }
                },
                SegmentKind::Secret(name) => {
                    if !reveal {
                        text.push_str(relay_domain::execution::REDACTED);
                        continue;
                    }
                    match self.secrets.secret(&name) {
                        Ok(Some(value)) => {
                            out.secret_values.push(value.clone());
                            text.push_str(&value);
                        }
                        Ok(None) => {
                            out.problems.push(ResolveProblem::MissingSecret { name });
                            text.push_str(raw);
                        }
                        Err(message) => {
                            out.problems.push(ResolveProblem::SecretStore { name, message });
                            text.push_str(raw);
                        }
                    }
                }
                SegmentKind::Variable(name) => {
                    if stack.contains(&name) {
                        let mut chain = stack.clone();
                        chain.push(name);
                        out.problems.push(ResolveProblem::Cycle { chain });
                        text.push_str(raw);
                        continue;
                    }
                    if stack.len() >= self.max_depth {
                        out.problems.push(ResolveProblem::TooDeep { name, limit: self.max_depth });
                        text.push_str(raw);
                        continue;
                    }
                    match self.lookup(&name) {
                        Some((layer, value)) => {
                            out.used.push(UsedVariable {
                                name: name.clone(),
                                scope: layer.scope,
                                source: layer.source.clone(),
                            });
                            stack.push(name);
                            let expanded = self.expand(value, stack, out, reveal);
                            stack.pop();
                            text.push_str(&expanded);
                        }
                        None => {
                            out.problems.push(ResolveProblem::Unresolved { name });
                            text.push_str(raw);
                        }
                    }
                }
            }
        }
        text
    }
}

fn dedup(out: &mut Resolution) {
    let mut seen = Vec::new();
    out.used.retain(|used| {
        let fresh = !seen.contains(&used.name);
        if fresh {
            seen.push(used.name.clone());
        }
        fresh
    });
    let mut problems: Vec<ResolveProblem> = Vec::new();
    for problem in out.problems.drain(..) {
        if !problems.contains(&problem) {
            problems.push(problem);
        }
    }
    out.problems = problems;
    out.secret_values.sort();
    out.secret_values.dedup();
}

#[cfg(test)]
mod tests {
    use relay_domain::Variable;

    use super::*;

    fn layer(scope: VariableScope, source: &str, vars: &[(&str, &str)]) -> VariableLayer {
        VariableLayer::new(scope, source, vars.iter().map(|(n, v)| Variable::new(*n, *v)).collect())
    }

    struct Secrets;
    impl SecretLookup for Secrets {
        fn secret(&self, name: &str) -> Result<Option<String>, String> {
            match name {
                "password" => Ok(Some("hunter2".into())),
                "broken" => Err("locked".into()),
                _ => Ok(None),
            }
        }
    }

    struct Fixed;
    impl DynamicSource for Fixed {
        fn value(&self, name: &str) -> Option<String> {
            (name == "timestamp").then(|| "1700000000".to_string())
        }
    }

    #[test]
    fn higher_scopes_shadow_lower_ones() {
        let layers = vec![
            layer(VariableScope::Global, "global", &[("base_url", "https://global")]),
            layer(
                VariableScope::Environment,
                "staging",
                &[("base_url", "https://staging"), ("page", "1")],
            ),
            layer(VariableScope::Request, "request", &[("page", "7")]),
        ];
        let resolver = Resolver::new(&layers);
        let out = resolver.resolve("{{base_url}}/customers?page={{page}}");
        assert_eq!(out.text, "https://staging/customers?page=7");
        assert!(out.is_complete());
        assert_eq!(out.used[0].scope, VariableScope::Environment);
        assert_eq!(out.used[1].scope, VariableScope::Request);

        let definitions = resolver.definitions("base_url");
        assert_eq!(definitions.len(), 2);
        assert!(definitions[0].active && definitions[0].source == "staging");
        assert!(!definitions[1].active);
    }

    #[test]
    fn nearest_folder_wins_among_folders() {
        let layers = vec![
            layer(VariableScope::Folder, "auth/admin", &[("role", "admin")]),
            layer(VariableScope::Folder, "auth", &[("role", "user")]),
        ];
        assert_eq!(Resolver::new(&layers).resolve("{{role}}").text, "admin");
    }

    #[test]
    fn values_may_reference_other_variables() {
        let layers = vec![layer(
            VariableScope::Environment,
            "local",
            &[("host", "localhost:8080"), ("base_url", "http://{{host}}/api")],
        )];
        assert_eq!(
            Resolver::new(&layers).resolve("{{base_url}}/x").text,
            "http://localhost:8080/api/x"
        );
    }

    #[test]
    fn cycles_are_reported_and_left_as_written() {
        let layers = vec![layer(VariableScope::Workspace, "ws", &[("a", "{{b}}"), ("b", "{{a}}")])];
        let out = Resolver::new(&layers).resolve("x{{a}}y");
        assert_eq!(out.text, "x{{a}}y");
        assert_eq!(
            out.problems,
            vec![ResolveProblem::Cycle { chain: vec!["a".into(), "b".into(), "a".into()] }]
        );
    }

    #[test]
    fn depth_is_limited() {
        let layers = vec![layer(
            VariableScope::Workspace,
            "ws",
            &[("a", "{{b}}"), ("b", "{{c}}"), ("c", "{{d}}"), ("d", "end")],
        )];
        let out = Resolver::new(&layers).with_max_depth(2).resolve("{{a}}");
        assert!(matches!(out.problems[0], ResolveProblem::TooDeep { limit: 2, .. }));
        assert_eq!(Resolver::new(&layers).resolve("{{a}}").text, "end");
    }

    #[test]
    fn unresolved_and_unclosed_references_are_reported_once() {
        let out = Resolver::new(&[]).resolve("{{missing}} {{missing}} {{oops");
        assert_eq!(out.text, "{{missing}} {{missing}} {{oops");
        assert_eq!(out.problems.len(), 2);
        assert_eq!(out.problems[0], ResolveProblem::Unresolved { name: "missing".into() });
        assert!(matches!(out.problems[1], ResolveProblem::Unclosed { .. }));
    }

    #[test]
    fn secrets_resolve_separately_and_are_masked_in_previews() {
        let layers = vec![layer(VariableScope::Environment, "local", &[("password", "not-this")])];
        let resolver = Resolver::new(&layers).with_secrets(&Secrets);
        let out = resolver.resolve("p={{secret:password}}&v={{password}}");
        assert_eq!(out.text, "p=hunter2&v=not-this");
        assert_eq!(out.secret_values, vec!["hunter2".to_string()]);

        let preview = resolver.preview("p={{secret:password}}");
        assert_eq!(preview.text, "p=••••••");
        assert!(preview.secret_values.is_empty());

        let missing = resolver.resolve("{{secret:nope}} {{secret:broken}}");
        assert_eq!(missing.problems.len(), 2);
        assert!(matches!(missing.problems[1], ResolveProblem::SecretStore { .. }));
    }

    #[test]
    fn secrets_inside_variable_values_are_tracked() {
        let layers = vec![layer(
            VariableScope::Environment,
            "local",
            &[("auth", "Basic {{secret:password}}")],
        )];
        let out = Resolver::new(&layers).with_secrets(&Secrets).resolve("{{auth}}");
        assert_eq!(out.text, "Basic hunter2");
        assert_eq!(out.secret_values, vec!["hunter2".to_string()]);
    }

    #[test]
    fn dynamic_variables_resolve_and_unknown_ones_are_reported() {
        let resolver = Resolver::new(&[]).with_dynamic(&Fixed);
        let out = resolver.resolve("t={{$timestamp}} {{ $timestamp }} {{$nope}}");
        assert_eq!(out.text, "t=1700000000 1700000000 {{$nope}}");
        assert_eq!(out.problems, vec![ResolveProblem::UnknownDynamic { name: "nope".into() }]);
    }

    #[test]
    fn system_dynamic_values_have_the_expected_shape() {
        let out =
            Resolver::new(&[]).resolve("{{$uuid}}|{{$randomInt}}|{{$timestamp}}|{{$isoTimestamp}}");
        let parts: Vec<&str> = out.text.split('|').collect();
        assert_eq!(parts[0].len(), 36);
        assert!(parts[1].parse::<u32>().is_ok());
        assert!(parts[2].parse::<u64>().is_ok_and(|t| t > 1_700_000_000));
        assert!(parts[3].contains('T'));
    }

    #[test]
    fn disabled_variables_are_ignored() {
        let mut env = layer(VariableScope::Environment, "local", &[("x", "env")]);
        env.variables[0].enabled = false;
        let layers = vec![env, layer(VariableScope::Global, "global", &[("x", "global")])];
        assert_eq!(Resolver::new(&layers).resolve("{{x}}").text, "global");
    }

    #[test]
    fn names_list_each_variable_once_with_its_winning_origin() {
        let layers = vec![
            layer(VariableScope::Global, "global", &[("b", "1"), ("a", "1")]),
            layer(VariableScope::Environment, "local", &[("a", "2")]),
        ];
        let names = Resolver::new(&layers).names();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0], ("a".to_string(), VariableScope::Environment, "local".to_string()));
    }
}
