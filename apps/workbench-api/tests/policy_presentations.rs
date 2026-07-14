use serde_json::Value;
use sha2::{Digest, Sha256};
use workbench_api::policies::presentation::{
    bundled_presentation, bundled_presentations, canonical_presentation_hash,
    parse_and_validate_presentation,
};
use workbench_api::policies::registry::bundled_policy;

#[test]
fn every_bundled_policy_has_a_stable_chinese_presentation() {
    let presentations = bundled_presentations().unwrap();
    let expected_hashes = [
        (
            "system.demand-discovery",
            "0b6e58ba2a4ca87e84a54fc4a18eb2b65e1ecdbeebc3551d9d9841f413b5482c",
        ),
        (
            "system.acceptance",
            "4927b602a93262322941ab169153517c41a642e0b1de1e862968593ac306b591",
        ),
        (
            "system.change-intake",
            "543e63d1b19ad4a80a8a7b0f52b84ff3c2e1d65c31aa2f42e58b0e2a28cfd564",
        ),
    ];

    assert_eq!(presentations.len(), 3);
    for presentation in presentations {
        assert_eq!(presentation.reference.locale, "zh-CN");
        assert_eq!(
            presentation.reference.presentation_hash,
            canonical_presentation_hash(&presentation.definition_json).unwrap()
        );
        assert_eq!(
            presentation.reference.presentation_hash,
            format!(
                "{:x}",
                Sha256::digest(presentation.definition_json.as_bytes())
            )
        );

        let repeated = bundled_presentation(
            &presentation.reference.policy_id,
            &presentation.reference.policy_version,
            &presentation.reference.locale,
        )
        .unwrap()
        .unwrap();
        assert_eq!(repeated.reference, presentation.reference);
        assert_eq!(repeated.sections, presentation.sections);
        assert_eq!(
            presentation.reference.presentation_hash,
            expected_hashes
                .iter()
                .find(|(policy_id, _)| *policy_id == presentation.reference.policy_id)
                .unwrap()
                .1
        );
    }
}

#[test]
fn presentations_bind_the_exact_machine_policy_reference() {
    for presentation in bundled_presentations().unwrap() {
        let machine = bundled_policy(
            &presentation.reference.policy_id,
            &presentation.reference.policy_version,
        )
        .unwrap()
        .unwrap();

        assert_eq!(presentation.reference.policy_id, machine.policy.policy_id);
        assert_eq!(
            presentation.reference.policy_version,
            machine.policy.version
        );
        assert_eq!(
            presentation.reference.policy_hash,
            machine.policy.content_hash
        );
    }
}

#[test]
fn tampered_presentation_content_is_rejected() {
    let presentation = bundled_presentation("system.change-intake", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    let mut changed: Value = serde_json::from_str(&presentation.definition_json).unwrap();
    changed["sections"]["forbidden_operations"]
        .as_array_mut()
        .unwrap()
        .push(Value::String("新增禁止操作".to_string()));

    let changed_json = serde_json::to_string(&changed).unwrap();
    assert!(parse_and_validate_presentation(&changed_json).is_err());
}

#[test]
fn invalid_presentation_references_and_shapes_are_rejected() {
    let presentation = bundled_presentation("system.change-intake", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    let original: Value = serde_json::from_str(&presentation.definition_json).unwrap();

    for (name, changed) in [
        (
            "policy hash",
            with_value(&original, "policy_hash", Value::String("wrong".into())),
        ),
        (
            "locale",
            with_value(&original, "locale", Value::String("en-US".into())),
        ),
        (
            "policy version",
            with_value(&original, "policy_version", Value::String("1.0.1".into())),
        ),
        (
            "presentation version",
            with_value(
                &original,
                "presentation_version",
                Value::String("1.0.1".into()),
            ),
        ),
        (
            "unknown policy",
            with_value(
                &original,
                "policy_id",
                Value::String("system.unknown".into()),
            ),
        ),
        (
            "empty sections",
            with_value(&original, "sections", serde_json::json!({})),
        ),
    ] {
        assert!(
            parse_and_validate_presentation(&serde_json::to_string(&changed).unwrap()).is_err(),
            "{name} must be rejected"
        );
    }

    let mut missing_sections = original.clone();
    missing_sections.as_object_mut().unwrap().remove("sections");
    assert!(
        parse_and_validate_presentation(&serde_json::to_string(&missing_sections).unwrap())
            .is_err()
    );
    assert!(parse_and_validate_presentation("not json").is_err());
}

#[test]
fn unknown_presentation_fields_are_rejected() {
    let presentation = bundled_presentation("system.change-intake", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    let mut changed: Value = serde_json::from_str(&presentation.definition_json).unwrap();
    changed["presentation_versoin"] = Value::String("1.0.0".into());

    assert!(parse_and_validate_presentation(&serde_json::to_string(&changed).unwrap()).is_err());
}

fn with_value(original: &Value, field: &str, value: Value) -> Value {
    let mut changed = original.clone();
    changed[field] = value;
    changed
}

#[test]
fn only_chinese_presentations_are_bundled_for_the_mvp() {
    assert!(
        bundled_presentation("system.change-intake", "1.0.0", "en-US")
            .unwrap()
            .is_none()
    );
}
