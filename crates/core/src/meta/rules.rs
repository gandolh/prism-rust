//! The rules that switch a library or an argument on for some computers and off for others.

use std::collections::BTreeMap;

use regex_lite::Regex;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::platform::Platform;

/// What the rules are asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleContext {
    /// `arch` is the Java runtime's, not the computer's: an ARM computer may run the x86_64 runtime,
    /// and the game's native libraries have to match that one.
    pub platform: Platform,
    /// From [`crate::platform::os_version`].
    pub os_version: String,
    pub features: Features,
}

/// What this start of the game asks for, such as `is_quick_play_multiplayer`. A name that isn't here
/// is off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Features(BTreeMap<String, bool>);

impl Features {
    pub fn get(&self, name: &str) -> bool {
        self.0.get(name).copied().unwrap_or(false)
    }
}

impl<const N: usize> From<[(&str, bool); N]> for Features {
    fn from(features: [(&str, bool); N]) -> Self {
        Self(
            features
                .map(|(name, on)| (name.to_owned(), on))
                .into_iter()
                .collect(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rule {
    action: Action,
    /// Kept as they came. A typed struct would drop the conditions it doesn't know, and the rule
    /// would then match too often.
    #[serde(flatten)]
    conditions: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Allow,
    Disallow,
}

/// Whether the thing these rules belong to applies. Without rules it does. With rules it doesn't,
/// unless the last one that matches allows it.
pub fn allows(rules: &[Rule], context: &RuleContext) -> bool {
    match rules.iter().rev().find(|rule| rule.matches(context)) {
        Some(rule) => rule.action == Action::Allow,
        None => rules.is_empty(),
    }
}

impl Rule {
    fn matches(&self, context: &RuleContext) -> bool {
        self.conditions
            .iter()
            .all(|(key, value)| match (key.as_str(), value) {
                ("os", Value::Object(os)) => os
                    .iter()
                    .all(|(key, value)| os_matches(key, value, context)),
                ("features", Value::Object(features)) => features
                    .iter()
                    .all(|(name, wanted)| *wanted == context.features.get(name)),
                _ => unknown(key, value),
            })
    }
}

fn os_matches(key: &str, value: &Value, context: &RuleContext) -> bool {
    match (key, value) {
        ("name", Value::String(name)) => name == context.platform.os.rule_name(),
        ("arch", Value::String(arch)) => arch == context.platform.arch.rule_name(),
        ("version", Value::String(pattern)) => match Regex::new(pattern) {
            Ok(pattern) => pattern.is_match(&context.os_version),
            Err(_) => unknown(key, value),
        },
        ("versionRange", Value::Object(range)) => is_in_range(range, &context.os_version),
        _ => unknown(key, value),
    }
}

/// `min` is part of the range and `max` isn't: Mojang's two ranges meet at the same build, and
/// exactly one of them has to match there.
fn is_in_range(range: &Map<String, Value>, version: &str) -> bool {
    let Some(version) = numbers(version) else {
        return false;
    };
    range.iter().all(
        |(bound, value)| match (bound.as_str(), value.as_str().and_then(numbers)) {
            ("min", Some(min)) => min <= version,
            ("max", Some(max)) => version < max,
            _ => unknown(bound, value),
        },
    )
}

/// `10.0.17134` as numbers that compare part by part. `10` and `10.0` are the same.
fn numbers(version: &str) -> Option<Vec<u64>> {
    let mut parts = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    while parts.last() == Some(&0) {
        parts.pop();
    }
    Some(parts)
}

fn unknown(key: &str, value: &Value) -> bool {
    tracing::debug!("a rule doesn't match: this launcher can't read its condition {key}: {value}");
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Arch, Os};

    fn on(os: Os, arch: Arch, os_version: &str) -> RuleContext {
        RuleContext {
            platform: Platform { os, arch },
            os_version: os_version.to_owned(),
            features: Features::default(),
        }
    }

    fn windows(os_version: &str) -> RuleContext {
        on(Os::Windows, Arch::X86_64, os_version)
    }

    fn linux() -> RuleContext {
        on(Os::Linux, Arch::X86_64, "6.8.0-49-generic")
    }

    fn mac() -> RuleContext {
        on(Os::MacOs, Arch::Aarch64, "15.2")
    }

    fn check(rules: &str, context: &RuleContext, applies: bool) {
        let parsed: Vec<Rule> = serde_json::from_str(rules).unwrap();
        assert_eq!(allows(&parsed, context), applies, "{rules} for {context:?}");
    }

    #[test]
    fn no_rules_apply_everywhere_and_the_last_match_wins() {
        check("[]", &linux(), true);
        check(r#"[{"action": "allow"}]"#, &linux(), true);
        check(r#"[{"action": "disallow"}]"#, &linux(), false);

        // 1.7.10's Twitch libraries: everywhere but on Linux.
        let not_linux = r#"[
            {"action": "allow"},
            {"action": "disallow", "os": {"name": "linux"}}
        ]"#;
        check(not_linux, &linux(), false);
        check(not_linux, &windows("10.0.19045"), true);
        let linux_after_all = r#"[
            {"action": "disallow", "os": {"name": "linux"}},
            {"action": "allow"}
        ]"#;
        check(linux_after_all, &linux(), true);
    }

    #[test]
    fn os_name_uses_mojangs_names() {
        for (name, matching) in [
            ("windows", windows("10.0.19045")),
            ("linux", linux()),
            ("osx", mac()),
        ] {
            let rules = format!(r#"[{{"action": "allow", "os": {{"name": "{name}"}}}}]"#);
            for context in [windows("10.0.19045"), linux(), mac()] {
                check(&rules, &context, context == matching);
            }
        }
    }

    #[test]
    fn x86_means_a_32_bit_runtime() {
        let rules = r#"[{"action": "allow", "os": {"arch": "x86"}}]"#;
        check(rules, &on(Os::Windows, Arch::X86, "10.0.19045"), true);
        check(rules, &on(Os::Linux, Arch::X86, "6.8.0"), true);
        check(rules, &windows("10.0.19045"), false);
        check(rules, &mac(), false);
    }

    #[test]
    fn os_version_is_searched_for_the_pattern() {
        let windows_10 = r#"[{"action": "allow", "os": {"name": "windows", "version": "^10\\."}}]"#;
        check(windows_10, &windows("10.0.19045"), true);
        check(windows_10, &windows("6.1.7601"), false);
        check(windows_10, &on(Os::MacOs, Arch::X86_64, "10.15.7"), false);
        let leopard =
            r#"[{"action": "allow", "os": {"name": "osx", "version": "^10\\.5\\.\\d$"}}]"#;
        check(leopard, &on(Os::MacOs, Arch::X86_64, "10.5.8"), true);
        check(leopard, &on(Os::MacOs, Arch::X86_64, "10.15.8"), false);
    }

    #[test]
    fn a_version_range_holds_its_min_and_not_its_max() {
        let range =
            |range: &str| format!(r#"[{{"action": "allow", "os": {{"versionRange": {range}}}}}]"#);
        let from = range(r#"{"min": "10.0.17134"}"#);
        let below = range(r#"{"max": "10.0.17134"}"#);
        for (version, is_from) in [
            ("10.0.17133", false),
            ("10.0.17134", true),
            ("10.0.17134.1", true),
            ("6.1.7601", false),
            // As text these two would compare the other way round.
            ("10.0.9999", false),
            ("10.0.100000", true),
        ] {
            check(&from, &windows(version), is_from);
            check(&below, &windows(version), !is_from);
        }
        let both = range(r#"{"min": "10.0", "max": "11"}"#);
        check(&both, &windows("10"), true);
        check(&both, &windows("11.0.0"), false);
        check(&both, &windows(""), false);
    }

    #[test]
    fn a_feature_nobody_set_is_off() {
        let demo = r#"[{"action": "allow", "features": {"is_demo_user": true}}]"#;
        let not_demo = r#"[{"action": "allow", "features": {"is_demo_user": false}}]"#;
        check(demo, &linux(), false);
        check(not_demo, &linux(), true);

        let with = |features| RuleContext {
            features,
            ..linux()
        };
        let on = with(Features::from([("is_demo_user", true)]));
        check(demo, &on, true);
        check(not_demo, &on, false);
        let two = r#"[{"action": "allow", "features": {"is_demo_user": true, "new_one": true}}]"#;
        check(two, &on, false);
    }

    #[test]
    fn a_condition_this_launcher_does_not_know_never_matches() {
        for unknown in [
            r#"{"action": "allow", "memory": {"min": 8}}"#,
            r#"{"action": "allow", "os": {"name": "linux", "distribution": "debian"}}"#,
            r#"{"action": "allow", "os": {"versionRange": {"above": "5"}}}"#,
            r#"{"action": "allow", "os": {"name": ["linux", "windows"]}}"#,
            r#"{"action": "allow", "os": {"version": "("}}"#,
        ] {
            check(&format!("[{unknown}]"), &linux(), false);
            // It doesn't undo what an earlier rule said either.
            let after = format!(
                r#"[{{"action": "allow"}}, {}]"#,
                unknown.replace("allow", "disallow")
            );
            check(&after, &linux(), true);
        }
    }
}
