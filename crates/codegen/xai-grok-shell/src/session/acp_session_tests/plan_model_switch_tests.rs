//! Plan-model split: the switch must use the target catalog entry's wire model and transport,
//! and must broadcast `ModelChanged` keyed by the catalog key so clients repaint the footer.
//!
//! The pre-fix code copied the `[model.<key>]` key into `SamplingConfig::model`, which put a
//! non-routable name on the wire and kept the previous provider's `base_url`/API key.
use super::support::*;
use super::*;
use crate::agent::config::{EndpointsConfig, ModelEntry};
use xai_grok_sampling_types::SamplingConfig;

fn test_entry(
    key: &str,
    wire_model: &str,
    base_url: &str,
    api_key: &str,
    family: Option<&str>,
) -> ModelEntry {
    let mut entry = ModelEntry::fallback(key, &EndpointsConfig::default());
    entry.info.model = wire_model.to_string();
    entry.info.base_url = base_url.to_string();
    entry.api_key = Some(api_key.to_string());
    entry.info.model_family = family.map(str::to_string);
    entry
}

fn install_catalog(actor: &SessionActor) {
    actor.models_manager.insert_test_entry(
        "deepseek",
        test_entry(
            "deepseek",
            "deepseek-test",
            "https://provider-a.example/v1",
            "key-a",
            Some("family-a"),
        ),
    );
    actor.models_manager.insert_test_entry(
        "nemotron",
        test_entry(
            "nemotron",
            "nvidia/nemotron-test",
            "https://provider-b.example/v1",
            "key-b",
            Some("family-b"),
        ),
    );
}

async fn seed_current(actor: &SessionActor) {
    actor
        .chat_state_handle
        .update_sampling_config(SamplingConfig {
            model: "deepseek-test".into(),
            base_url: "https://provider-a.example/v1".into(),
            context_window: std::num::NonZeroU64::new(256_000).unwrap(),
            ..Default::default()
        });
}

fn plan_spec(model: &str) -> crate::util::config::PlanModeModel {
    crate::util::config::PlanModeModel {
        model: model.to_string(),
        agent_type: String::new(),
        reasoning_effort: None,
    }
}

/// Collect the `model_id`s of every `model_changed` update on the gateway channel.
fn model_changed_ids(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<xai_acp_lib::AcpClientMessage>,
) -> Vec<String> {
    let mut ids = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        let xai_acp_lib::AcpClientMessage::ExtNotification(args) = msg else {
            continue;
        };
        if args.request.method.as_ref() != "x.ai/session_notification" {
            continue;
        }
        let Ok(params) = serde_json::from_str::<serde_json::Value>(args.request.params.get())
        else {
            continue;
        };
        if params.pointer("/update/sessionUpdate") == Some(&serde_json::json!("model_changed"))
            && let Some(id) = params.pointer("/update/model_id").and_then(|v| v.as_str())
        {
            ids.push(id.to_string());
        }
    }
    ids
}

#[tokio::test]
async fn plan_switch_uses_wire_model_and_target_transport() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (actor, mut gateway_rx) = build_actor().await;
            install_catalog(&actor);
            seed_current(&actor).await;

            actor
                .apply_plan_model(&plan_spec("nemotron"))
                .await
                .unwrap();

            let cfg = actor.chat_state_handle.get_sampling_config().await.unwrap();
            assert_eq!(
                cfg.model, "nvidia/nemotron-test",
                "the wire model must be the catalog entry's routing slug, not the config key"
            );
            assert_eq!(
                cfg.base_url, "https://provider-b.example/v1",
                "the target provider's endpoint must replace the current one"
            );
            let creds = actor.chat_state_handle.get_credentials().await;
            assert_eq!(
                creds.api_key.as_deref(),
                Some("key-b"),
                "the target provider's credentials must replace the current ones"
            );

            assert_eq!(
                model_changed_ids(&mut gateway_rx),
                vec!["nemotron".to_string()],
                "clients key the model by catalog key so they can resolve its display name"
            );
        })
        .await;
}

#[tokio::test]
async fn plan_switch_accepts_the_wire_slug() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (actor, _gateway_rx) = build_actor().await;
            install_catalog(&actor);
            seed_current(&actor).await;

            actor
                .apply_plan_model(&plan_spec("nvidia/nemotron-test"))
                .await
                .unwrap();

            let cfg = actor.chat_state_handle.get_sampling_config().await.unwrap();
            assert_eq!(cfg.model, "nvidia/nemotron-test");
            assert_eq!(cfg.base_url, "https://provider-b.example/v1");
        })
        .await;
}

/// `[plan.build_model] agent_type = "grok-build"` must be accepted while the plan harness is
/// active; the gate compares harness compatibility, not string equality.
#[tokio::test]
async fn plan_switch_accepts_compatible_harness() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (actor, _gateway_rx) = build_actor().await;
            install_catalog(&actor);
            seed_current(&actor).await;
            *actor.active_agent_type.lock() = Some("grok-build-plan".to_string());

            let spec = crate::util::config::PlanModeModel {
                model: "nemotron".to_string(),
                agent_type: "grok-build".to_string(),
                reasoning_effort: None,
            };
            actor.apply_plan_model(&spec).await.unwrap();

            let cfg = actor.chat_state_handle.get_sampling_config().await.unwrap();
            assert_eq!(cfg.model, "nvidia/nemotron-test");
        })
        .await;
}

/// Re-applying the same plan model is a no-op: no second broadcast, no config churn.
#[tokio::test]
async fn plan_switch_is_noop_when_already_on_target() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (actor, mut gateway_rx) = build_actor().await;
            install_catalog(&actor);
            seed_current(&actor).await;

            actor
                .apply_plan_model(&plan_spec("nemotron"))
                .await
                .unwrap();
            assert_eq!(model_changed_ids(&mut gateway_rx).len(), 1);

            actor
                .apply_plan_model(&plan_spec("nemotron"))
                .await
                .unwrap();
            assert!(
                model_changed_ids(&mut gateway_rx).is_empty(),
                "a no-op switch must not broadcast ModelChanged"
            );
        })
        .await;
}

#[test]
fn family_switch_detects_endpoint_and_family_changes() {
    let mut models = indexmap::IndexMap::new();
    models.insert(
        "a".to_string(),
        test_entry(
            "a",
            "wire-a",
            "https://a.example/v1",
            "key",
            Some("family-a"),
        ),
    );
    models.insert(
        "b".to_string(),
        test_entry(
            "b",
            "wire-b",
            "https://b.example/v1",
            "key",
            Some("family-b"),
        ),
    );

    let current = SamplingConfig {
        model: "wire-a".into(),
        base_url: "https://a.example/v1".into(),
        ..Default::default()
    };
    let target = models.get("b").unwrap().clone();
    let target_cfg = xai_grok_sampler::SamplerConfig {
        model: "wire-b".into(),
        base_url: "https://b.example/v1".into(),
        ..Default::default()
    };
    assert!(super::model_switch::plan_switch_is_family_switch(
        &models,
        &current,
        &target,
        &target_cfg
    ));

    // Same provider, same family, trailing-slash noise only: not a family switch.
    let same = models.get("b").unwrap().clone();
    let same_cfg = xai_grok_sampler::SamplerConfig {
        model: "wire-b".into(),
        base_url: "https://b.example/v1/".into(),
        ..Default::default()
    };
    let current_b = SamplingConfig {
        model: "wire-b".into(),
        base_url: "https://b.example/v1".into(),
        ..Default::default()
    };
    assert!(!super::model_switch::plan_switch_is_family_switch(
        &models, &current_b, &same, &same_cfg
    ));
}

/// A target without a credential must not be applied through the xAI aux
/// fallback: the UI would show the target while the request went to xAI.
#[tokio::test]
async fn plan_switch_skips_aux_fallback_to_xai() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let _env = xai_grok_test_support::EnvGuard::set("XAI_API_KEY", "xai-fallback-key");
            let (actor, mut gateway_rx) = build_actor().await;
            let mut entry = test_entry(
                "plan-target",
                "wire-target",
                "https://platform.example/v1",
                "",
                None,
            );
            entry.api_key = None;
            entry.info.platform = xai_grok_login::PlatformId::new("test-platform-no-credential");
            actor.models_manager.insert_test_entry("plan-target", entry);
            seed_current(&actor).await;

            actor
                .apply_plan_model(&plan_spec("plan-target"))
                .await
                .unwrap();

            let cfg = actor.chat_state_handle.get_sampling_config().await.unwrap();
            assert_eq!(
                cfg.model, "deepseek-test",
                "a fallback target must leave the current model in place"
            );
            assert_eq!(cfg.base_url, "https://provider-a.example/v1");
            assert!(
                model_changed_ids(&mut gateway_rx).is_empty(),
                "a skipped switch must not broadcast ModelChanged"
            );
        })
        .await;
}

/// Abandoning a plan must restore the model the user had before the planner
/// switch, not the planner itself.
#[tokio::test]
async fn plan_abandon_restores_original_model() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (actor, _gateway_rx) = build_actor().await;
            install_catalog(&actor);
            seed_current(&actor).await;

            // Production order: remember first, then switch to the planner.
            actor.remember_pre_plan_model().await;
            actor
                .apply_plan_model(&plan_spec("nemotron"))
                .await
                .unwrap();
            let switched = actor.chat_state_handle.get_sampling_config().await.unwrap();
            assert_eq!(switched.model, "nvidia/nemotron-test");

            let _ = actor.restore_pre_plan_model().await;
            let restored = actor.chat_state_handle.get_sampling_config().await.unwrap();
            assert_eq!(
                restored.model, "deepseek-test",
                "abandon must return to the pre-plan model, not the planner"
            );
            assert_eq!(restored.base_url, "https://provider-a.example/v1");
        })
        .await;
}
