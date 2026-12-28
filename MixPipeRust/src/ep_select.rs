//! 执行提供者（EP）选择。
//!
//! 按编译期启用的 GPU feature 返回对应 EP 列表，供统一 Session 工厂挂载到
//! ONNX Runtime 的 `SessionBuilder`。默认（未启用任何 GPU feature）返回空列表，
//! 使用 ONNX Runtime 默认的 CPU 后端。
//!
//! 启用 GPU feature 后，若目标硬件或运行时不可用，依赖 ort 默认的 `fail_silently()`
//! 行为自动回退 CPU，不报错——因此无需在代码层做显式的回退判断。

use ort::ep::ExecutionProviderDispatch;

/// 按已启用的编译 feature 返回 EP 列表，**顺序即优先级**。
///
/// - 未启用任何 GPU feature：返回空（CPU 默认）。
/// - 启用 `gpu-linux-cuda`：注册 CUDA（NVIDIA 独显）。
/// - 启用 `gpu-linux-openvino`：注册 OpenVINO（Intel 核显/CPU）。
/// - 启用 `gpu-macos-coreml`：注册 CoreML（Apple 芯片）。
///
/// 不同平台的 feature 通常不会同时启用；若同时启用，多个 EP 按顺序注册，
/// 由 ONNX Runtime 按优先级尝试。
#[allow(unused_mut)]
pub fn resolve_ep() -> Vec<ExecutionProviderDispatch> {
    let mut eps = Vec::new();

    #[cfg(feature = "gpu-linux-cuda")]
    {
        eps.push(ort::ep::CUDA::default().build());
    }
    #[cfg(feature = "gpu-linux-openvino")]
    {
        eps.push(ort::ep::OpenVINO::default().build());
    }
    #[cfg(feature = "gpu-macos-coreml")]
    {
        eps.push(ort::ep::CoreML::default().build());
    }

    eps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_ep_matches_enabled_features() {
        let eps = resolve_ep();

        // 未启用任何 GPU feature 时，应返回空（CPU 默认）。
        #[cfg(not(any(
            feature = "gpu-linux-cuda",
            feature = "gpu-linux-openvino",
            feature = "gpu-macos-coreml",
        )))]
        assert!(eps.is_empty(), "无 GPU feature 时应返回空 EP 列表（CPU 默认）");

        // 启用至少一个 GPU feature 时，应返回非空。
        #[cfg(any(
            feature = "gpu-linux-cuda",
            feature = "gpu-linux-openvino",
            feature = "gpu-macos-coreml",
        ))]
        assert!(!eps.is_empty(), "启用 GPU feature 时应返回非空 EP 列表");
    }
}
