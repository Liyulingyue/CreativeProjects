use std::any::Any;
use std::path::Path;

use crate::node::{Frame, Node, NodeError, Result};

/// 统一创建 ONNX Runtime Session，按编译期启用的 GPU feature 自动挂载执行提供者。
///
/// 未启用任何 GPU feature 时等价于默认 CPU 后端；启用后若硬件或运行时不可用，
/// 依赖 ort 的 `fail_silently()` 行为自动回退 CPU，不报错。
pub fn create_session<P: AsRef<Path>>(path: P) -> Result<ort::session::Session> {
    let mut builder = ort::session::Session::builder()
        .map_err(|e| NodeError::Model(format!("build session: {}", e)))?;

    let eps = crate::ep_select::resolve_ep();
    if !eps.is_empty() {
        builder = builder
            .with_execution_providers(eps)
            .map_err(|e| NodeError::Model(format!("set execution provider: {}", e)))?;
    }

    builder
        .commit_from_file(path.as_ref())
        .map_err(|e| NodeError::Model(format!("load model: {}", e)))
}

#[allow(dead_code)]
pub struct OnnxModel {
    session: ort::session::Session,
    input_names: Vec<String>,
    output_names: Vec<String>,
}

impl OnnxModel {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| NodeError::Model(format!("build session: {}", e)))?
            .commit_from_file(path.as_ref())
            .map_err(|e| NodeError::Model(format!("load model: {}", e)))?;

        let input_names: Vec<String> = session
            .inputs()
            .iter()
            .map(|i| i.name().to_string())
            .collect();

        let output_names: Vec<String> = session
            .outputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();

        Ok(Self {
            session,
            input_names,
            output_names,
        })
    }
}

impl Node for OnnxModel {
    fn process(&self, frame: Frame) -> Result<Frame> {
        Ok(frame)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
