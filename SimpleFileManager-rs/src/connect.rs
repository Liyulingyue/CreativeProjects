//! The skill another agent installs to talk to this service.
//!
//! A netdisk is an HTTP interface, and an interface needs a
//! description.  The description lives in `connect/skill/`, is
//! compiled into the binary, and is handed out over HTTP: the agent
//! asks for the file list, asks for the files it wants, and writes
//! them into whatever directory its runtime keeps skills in.
//!
//! Two things are deliberately not in the package:
//!
//! - **The address.**  The same instance answers on more than one
//!   -- a fast one inside the network and a slow one outside it --
//!   and only the caller knows which it can reach.  So the address
//!   goes into the caller's own `config.json`.
//!
//! - **The key.**  A key is a credential; it belongs to the person
//!   who asked for it, not to a file that gets copied around.  The
//!   agent writes it into the same `config.json`.
//!
//! What is left is the part that is actually the service's to
//! answer: what the endpoints are called, what they mean, and which
//! of them will bite.

use crate::error::{AppError, AppResult};
use rust_embed::RustEmbed;
use serde_json::{json, Value};

#[derive(RustEmbed)]
#[folder = "connect/skill/"]
struct SkillFiles;

/// What one file in the package is for.
///
/// The point of the list is that the agent can decide what it needs
/// without downloading the whole thing: `sfm.sh` is only useful
/// under Git Bash, and a Linux agent has no reason to take it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// The skill itself.  An agent reads this to learn the service.
    Doc,
    /// A helper the agent may run.
    Script,
    /// A sample configuration, to be copied and filled in.
    Sample,
    /// Not for the agent at all.
    Meta,
}

impl Role {
    fn of(path: &str) -> Role {
        match path {
            "SKILL.md" | "SKILL_en.md" => Role::Doc,
            p if p.starts_with("scripts/") => Role::Script,
            "config.json.example" => Role::Sample,
            _ => Role::Meta,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Role::Doc => "doc",
            Role::Script => "script",
            Role::Sample => "sample",
            Role::Meta => "meta",
        }
    }
}

/// The name the skill goes by, and what it is for.
///
/// This is the same text as the frontmatter of `SKILL.md`, and it
/// has to match: an agent that reads the frontmatter to decide
/// whether the skill applies, and the list to decide whether to
/// fetch it.
const SKILL_NAME: &str = "sfm-netdisk";

const SKILL_DESCRIPTION: &str = "访问 SimpleFileManager 网盘（HTTP 文件管家，像网络文件夹一样读写远端文件）。当用户要把文件上传/下载到网盘、列出或整理网盘目录、按名字或内容找远端文件、读取网盘上的文本或文档（PDF/Word/Excel/PPT）正文、批量打包下载目录、增改远端文本文件时使用。触发词：网盘、SimpleFileManager、sfm、上传到网盘、网盘文件、远端文件、存储根目录。";

/// Every file in the package, in a stable order.
fn entries() -> Vec<(String, usize, Role)> {
    let mut out: Vec<(String, usize, Role)> = SkillFiles::iter()
        .filter_map(|item| {
            let path = item.as_ref().to_string();
            // The list is about what an agent can use; the sample and
            // the ignore rules are there for the human who installs
            // it.  Both are still served -- `config.json.example` is
            // exactly what the agent needs to see -- but the list
            // says what each one is for.
            let file = SkillFiles::get(&path)?;
            let size = file.data.len();
            let role = Role::of(&path);
            Some((path, size, role))
        })
        .collect();
    // Sort by path so the list does not shuffle between calls.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The file list, plus how to use it.
///
/// The instructions are in here rather than only in the skill file
/// because the agent reads this response first: it learns what it
/// is being offered before it fetches anything.
pub fn manifest() -> Value {
    let files: Vec<Value> = entries()
        .into_iter()
        .map(|(path, size, role)| {
            json!({
                "path": path,
                "size": size,
                "role": role.as_str(),
            })
        })
        .collect();

    json!({
        "name": SKILL_NAME,
        "description": SKILL_DESCRIPTION,
        "version": env!("CARGO_PKG_VERSION"),
        "files": files,
        "install": install_instructions(),
    })
}

/// How to install this, for an agent that is doing it right now.
///
/// The address is not in the package, and neither is the key, so
/// both have to be written by whoever installs it.  Saying that
/// here -- where the agent is looking -- is the difference between
/// an agent that asks and one that guesses.
fn install_instructions() -> String {
    format!(
        r#"把这个 skill 装到你的 skill 目录里，然后写一个 config.json 放在 SKILL.md 旁边：

下面的 {base} 指的是你刚才访问 list 的那个地址（也就是你装这个 skill 时拿到的那个 URL 前面那一段）。

1. 先取主文件：GET {base}/file/SKILL.md（英文版是 SKILL_en.md）。
2. 上面 files 列表里的每一项，都用 GET {base}/file/<path> 取回来，
   按 path 里的目录结构放到你的 skill 目录下。
3. 在 skill 目录下写一个 config.json：

   {{
     "base_url": "你刚才访问这个接口用的地址，去掉末尾的 {base}",
     "api_key": "用户给你的密钥"
   }}

4. 校验：cd 进 scripts 目录，跑 `bash sfm.sh browse /`（Windows Git Bash）
   或 `python sfm.py browse /`（其它环境），能列出目录就算装好了。

注意：config.json 里是密钥，不要提交到版本库。skill 目录下的 .gitignore 已经挡好了。
也可以不用 config.json，改用环境变量 SFM_BASE_URL / SFM_API_KEY。"#,
        base = "/api/connect/skill"
    )
}

/// One file of the package, by its path.
///
/// The path comes from the caller, so it is cleaned before it is
/// used: `..` is refused rather than resolved, because a path that
/// walks out of the package is a path out of the package.
pub fn file(path: &str) -> AppResult<(String, Vec<u8>)> {
    let clean = safe_rel(path)
        .ok_or_else(|| AppError::BadRequest("文件名不合法".into()))?;
    let file = SkillFiles::get(&clean)
        .ok_or_else(|| AppError::NotFound(format!("没有这个文件：{clean}")))?;
    let mime = mime_guess::from_path(&clean)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    Ok((mime, file.data.into_owned()))
}

/// A relative path inside the package, or nothing if it is not one.
///
/// The same shape as the one the skill importer uses: a path that
/// tries to climb out is refused outright instead of being resolved
/// and checked afterwards.
fn safe_rel(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_has_the_documents_and_the_scripts() {
        let paths: Vec<String> = entries().into_iter().map(|(p, _, _)| p).collect();
        assert!(paths.iter().any(|p| p == "SKILL.md"), "缺少中文主文件：{paths:?}");
        assert!(
            paths.iter().any(|p| p == "SKILL_en.md"),
            "缺少英文主文件：{paths:?}"
        );
        assert!(
            paths.iter().any(|p| p == "scripts/sfm.py"),
            "缺少客户端：{paths:?}"
        );
        assert!(
            paths.iter().any(|p| p == "config.json.example"),
            "缺少配置样例：{paths:?}"
        );
    }

    #[test]
    fn the_client_is_not_a_secret() {
        // The package is handed to whoever asks for it, so it must not
        // carry a key or an address of this instance.  The example in
        // the docstring ("sfm_...") is a shape, not a key.
        let file = SkillFiles::get("scripts/sfm.py").expect("客户端在包里");
        let text = String::from_utf8_lossy(&file.data);
        assert!(!text.contains("sfm_d8741d"), "脚本里不该有本机的密钥");
        assert!(!text.contains("192.168.0.143"), "脚本里不该有本机的局域网地址");
        assert!(!text.contains("182.92.203.64"), "脚本里不该有本机的公网地址");
    }

    #[test]
    fn the_documents_are_not_a_secret() {
        for name in ["SKILL.md", "SKILL_en.md"] {
            let file = SkillFiles::get(name).expect("主文件在包里");
            let text = String::from_utf8_lossy(&file.data);
            assert!(!text.contains("sfm_d8741d"), "{name} 里不该有本机的密钥");
            assert!(!text.contains("192.168.0.143"), "{name} 里不该有本机的局域网地址");
            assert!(!text.contains("182.92.203.64"), "{name} 里不该有本机的公网地址");
        }
    }

    #[test]
    fn a_path_that_climbs_out_is_refused() {
        assert!(safe_rel("../secret").is_none());
        assert!(safe_rel("scripts/../../secret").is_none());
        assert!(safe_rel("..").is_none());
        assert_eq!(safe_rel("scripts/sfm.py").as_deref(), Some("scripts/sfm.py"));
        assert_eq!(safe_rel("./SKILL.md").as_deref(), Some("SKILL.md"));
    }

    #[test]
    fn a_file_outside_the_package_is_not_served() {
        let err = file("../Cargo.toml").unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)), "越界的路径该被拒：{err:?}");
        let err = file("nope.md").unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "没有的文件该 404：{err:?}");
    }

    #[test]
    fn the_manifest_lists_every_file_with_a_role() {
        let manifest = manifest();
        let files = manifest["files"].as_array().expect("文件清单是数组");
        assert_eq!(files.len(), entries().len());
        let mut saw_doc = false;
        let mut saw_script = false;
        let mut saw_sample = false;
        for file in files {
            let role = file["role"].as_str().expect("每个文件都有角色");
            match role {
                "doc" => saw_doc = true,
                "script" => saw_script = true,
                "sample" => saw_sample = true,
                "meta" => {}
                other => panic!("没有的角色：{other}"),
            }
        }
        assert!(saw_doc, "清单里要有主文件");
        assert!(saw_script, "清单里要有脚本");
        assert!(saw_sample, "清单里要有配置样例");
    }

    #[test]
    fn the_instructions_say_where_the_address_and_the_key_go() {
        let text = install_instructions();
        assert!(text.contains("config.json"), "指引里要提到配置文件");
        assert!(text.contains("base_url"), "指引里要提到地址");
        assert!(text.contains("api_key"), "指引里要提到密钥");
    }
}
