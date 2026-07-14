use serde_json::Value;
use sha2::{Digest, Sha256};
use workbench_api::policies::presentation::{
    bundled_presentation, bundled_presentations, canonical_presentation_hash,
};
use workbench_api::policies::registry::bundled_policy;

#[test]
fn every_bundled_policy_has_a_stable_chinese_presentation() {
    let presentations = bundled_presentations().unwrap();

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
fn changing_authorization_sections_changes_the_presentation_hash() {
    let presentation = bundled_presentation("system.change-intake", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    let mut changed: Value = serde_json::from_str(&presentation.definition_json).unwrap();
    changed["sections"]["forbidden_operations"]
        .as_array_mut()
        .unwrap()
        .push(Value::String("新增禁止操作".to_string()));

    let changed_json = serde_json::to_string(&changed).unwrap();
    assert_ne!(
        presentation.reference.presentation_hash,
        canonical_presentation_hash(&changed_json).unwrap()
    );
}

#[test]
fn only_chinese_presentations_are_bundled_for_the_mvp() {
    assert!(
        bundled_presentation("system.change-intake", "1.0.0", "en-US")
            .unwrap()
            .is_none()
    );
}
