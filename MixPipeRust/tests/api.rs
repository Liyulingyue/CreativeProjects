//! 集成测试条目：从 crate 外部覆盖公开 API。
//!
//! 与各模块内 `#[cfg(test)]` 单元测试互补——单元测试聚焦私有实现细节
//! （softmax / decode_bio / nms 等），本条目聚焦**公开 API 的可调用性、
//! 边界条件与序列化**，更接近真实使用路径。
//! 由 `Cargo.toml` 的 `[[test]]` 显式声明为测试目标。

use mixpipe::{Entity, Gesture, GestureRecognizer, GestureResult, Keypoint, RtmDet};

/// 构造关键点。
fn kpt(x: f32, y: f32) -> Keypoint {
    Keypoint { x, y, confidence: 1.0 }
}

/// 构造 21 个手部关键点：手腕在原点，指尖落在 4/8/12/16/20，其余填零。
fn hand(tips: [(f32, f32); 5]) -> Vec<Keypoint> {
    let mut v = vec![kpt(0.0, 0.0)]; // 0 手腕
    let tip_idx = [4, 8, 12, 16, 20];
    for i in 1..21 {
        if let Some(t) = tip_idx.iter().position(|&ti| ti == i) {
            v.push(kpt(tips[t].0, tips[t].1));
        } else {
            v.push(kpt(0.0, 0.0));
        }
    }
    v
}

#[test]
fn gesture_name_covers_all_variants() {
    let cases = [
        (Gesture::OpenPalm, "open_palm"),
        (Gesture::Fist, "fist"),
        (Gesture::ThumbsUp, "thumbs_up"),
        (Gesture::Ok, "ok"),
        (Gesture::Pointing, "pointing"),
        (Gesture::VSign, "v_sign"),
        (Gesture::Unknown, "unknown"),
    ];
    for (g, expected) in cases {
        assert_eq!(g.name(), expected);
    }
}

#[test]
fn gesture_classify_via_public_api() {
    // 从 crate 外部调用公开 API，验证可调用性与正确性。
    let r = GestureRecognizer::new();
    let open = hand([(200.0, 0.0), (-200.0, 0.0), (0.0, 200.0), (0.0, -200.0), (141.0, -141.0)]);
    assert_eq!(r.classify(&open).gesture, Gesture::OpenPalm);

    let fist = hand([(5.0, 0.0), (10.0, 30.0), (20.0, 60.0), (30.0, 90.0), (40.0, 120.0)]);
    assert_eq!(r.classify(&fist).gesture, Gesture::Fist);
}

#[test]
fn gesture_with_thresholds_chainable() {
    // with_thresholds 链式配置后仍可正常分类。
    let r = GestureRecognizer::new().with_thresholds(0.5, 0.25);
    let open = hand([(200.0, 0.0), (-200.0, 0.0), (0.0, 200.0), (0.0, -200.0), (141.0, -141.0)]);
    let res = r.classify(&open);
    assert_eq!(res.gesture, Gesture::OpenPalm);
    assert!((0.0..=1.0).contains(&res.confidence));
}

#[test]
fn gesture_result_serde_roundtrip() {
    let res = GestureResult {
        gesture: Gesture::Ok,
        name: "ok".into(),
        confidence: 0.8,
    };
    let json = serde_json::to_string(&res).unwrap();
    assert!(json.contains("\"gesture\":\"Ok\""));
    assert!(json.contains("\"confidence\":0.8"));
    let back: GestureResult = serde_json::from_str(&json).unwrap();
    assert_eq!(back.gesture, Gesture::Ok);
    assert_eq!(back.name, "ok");
}

#[test]
fn rtmdet_class_name_bounds() {
    // COCO 类别名查询与越界处理。
    assert_eq!(RtmDet::class_name(0), "person");
    assert_eq!(RtmDet::class_name(2), "car");
    assert_eq!(RtmDet::class_name(79), "toothbrush");
    // 越界：正数越界与负数。
    assert_eq!(RtmDet::class_name(80), "unknown");
    assert_eq!(RtmDet::class_name(-1), "unknown");
}

#[test]
fn cosine_similarity_via_embedder_assoc_fn() {
    // Embedder::cosine_similarity 为关联函数，无需实例即可从外部调用。
    let a = vec![1.0f32, 2.0, 3.0];
    assert!((mixpipe::Embedder::cosine_similarity(&a, &a) - 1.0).abs() < 1e-5);
    let b = vec![1.0f32, 0.0];
    let c = vec![0.0f32, 1.0];
    assert!(mixpipe::Embedder::cosine_similarity(&b, &c).abs() < 1e-5);
}

#[test]
fn entity_serde_roundtrip() {
    let e = Entity {
        text: "Barack Obama".into(),
        label: "PER".into(),
        start: 0,
        end: 12,
    };
    let json = serde_json::to_string(&e).unwrap();
    let back: Entity = serde_json::from_str(&json).unwrap();
    assert_eq!(back.text, "Barack Obama");
    assert_eq!(back.label, "PER");
    assert_eq!(back.start, 0);
    assert_eq!(back.end, 12);
}

/// EP 选择为公开 API，可从 crate 外部调用。
///
/// 默认（无 GPU feature）时返回空列表，即使用 CPU 后端；
/// 启用 GPU feature 时返回非空。这里只验证可调用性与返回类型，
/// 不依赖真实 GPU 运行时。
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn resolve_ep_via_public_api() {
    let eps = mixpipe::resolve_ep();
    // 无 GPU feature 时为空（CPU 默认）；启用后非空。两种情况都不应 panic。
    // 仅断言其返回 Vec 且可遍历，不假设具体长度。
    for _ in eps.iter() {
        // 占位：验证可迭代
    }
}
