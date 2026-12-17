//! Texture import for agents (task 4.3, D-028): the engine never downloads.
//! An agent finds a texture with its own tools and saves it into the
//! project's `inbox/` folder (the user may put files there too); these
//! tools list that folder and import a file from it by plain name, so no
//! path argument can reach outside the project (ADR 0006).

use crate::{Args, CONTRACT, Server, ToolError, ToolResult, input};
use planpaint::{Actor, MaterialRequest, PatternSettings};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(crate) const INBOX: &str = "inbox";
/// Most files listed.
const MAX_FILES: usize = 1000;

/// A plain file name in the inbox: letters, digits, `-`, `_`, `.`, not
/// starting with a dot, ending in `.png`, `.jpg` or `.jpeg`.
fn valid_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    crate::valid_name(name)
        && [".png", ".jpg", ".jpeg"]
            .iter()
            .any(|e| lower.ends_with(e) && lower.len() > e.len())
}

/// The inbox file `name`: a regular file, not a link.
fn inbox_file(dir: &Path, name: &str) -> Result<PathBuf, ToolError> {
    if !valid_file(name) {
        return Err(input(format!(
            "invalid file {name:?}: a plain .png, .jpg or .jpeg name in {INBOX}/"
        )));
    }
    let inbox = dir.join(INBOX);
    let path = inbox.join(name);
    let regular = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    if planpaint::is_link(&inbox) || planpaint::is_link(&path) || !regular(&path) {
        return Err(input(format!("no file {name:?} in {INBOX}/")));
    }
    Ok(path)
}

impl Server {
    pub(crate) fn list_inbox(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project"])?;
        let name = args.project()?;
        let dir = self.dir(name)?;
        let inbox = dir.join(INBOX);
        let mut files = Vec::new();
        if inbox.is_dir() && !planpaint::is_link(&inbox) {
            let entries = std::fs::read_dir(&inbox).map_err(|e| ToolError {
                kind: "io",
                message: format!("{INBOX}/: {e}"),
            })?;
            for entry in entries.flatten() {
                let Ok(file) = entry.file_name().into_string() else {
                    continue;
                };
                let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                    continue;
                };
                if valid_file(&file) && meta.is_file() && !planpaint::is_link(&entry.path()) {
                    files.push((file, meta.len()));
                }
            }
        }
        files.sort();
        let truncated = files.len() > MAX_FILES;
        files.truncate(MAX_FILES);
        let files: Vec<Value> = files
            .into_iter()
            .map(|(f, bytes)| json!({"file": f, "bytes": bytes}))
            .collect();
        Ok((
            json!({"contract": CONTRACT, "project": name, "folder": format!("{INBOX}/"),
                "files": files, "truncated": truncated}),
            None,
        ))
    }

    pub(crate) fn define_material(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &[
                "project",
                "file",
                "id",
                "category",
                "tile_size_m",
                "origin_url",
                "license",
                "expected_revision",
            ],
        )?;
        let name = args.project()?;
        let str_arg = |k: &str| -> Result<Option<String>, ToolError> {
            match args.0.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                _ => Err(input(format!("{k} must be a string"))),
            }
        };
        let file = str_arg("file")?
            .ok_or_else(|| input(format!("file (a name in {INBOX}/) is required")))?;
        let id = str_arg("id")?.ok_or_else(|| input("id is required"))?;
        let category = str_arg("category")?.unwrap_or_else(|| "floor".into());
        let tile = match args
            .0
            .get("tile_size_m")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
        {
            Some([w, h]) => [
                w.as_f64()
                    .ok_or_else(|| input("tile_size_m must be [width, height] in metres"))?,
                h.as_f64()
                    .ok_or_else(|| input("tile_size_m must be [width, height] in metres"))?,
            ],
            _ => return Err(input("tile_size_m must be [width, height] in metres")),
        };
        let request = MaterialRequest {
            id,
            category,
            tile_size_m: tile,
            origin_url: str_arg("origin_url")?,
            license: str_arg("license")?,
            defaults: PatternSettings::default(),
        };
        let expected = args.uint("expected_revision", None, 0, u64::MAX)?;
        let dir = self.dir(name)?;
        let path = inbox_file(&dir, &file)?;
        let r = planpaint::define_material(&dir, Actor::Agent, &path, request, expected)?;
        let mut v = json!(r);
        if let Some(o) = v.as_object_mut() {
            o.insert("contract".into(), json!(CONTRACT));
            o.insert("project".into(), json!(name));
            o.insert("file".into(), json!(file));
        }
        Ok((v, None))
    }
}

pub(crate) fn tools(project: &Value) -> Vec<Value> {
    vec![
        json!({"name": "list_inbox",
            "description": "Texture files (.png, .jpg, .jpeg) in the project's inbox/ folder. To use a texture found elsewhere, save it there with your own tools first; the engine never downloads.",
            "inputSchema": {"type": "object", "properties": {"project": project},
                "required": ["project"], "additionalProperties": false}}),
        json!({"name": "define_material",
            "description": "Import a texture from inbox/ as a material (copied into the project, content-addressed; the inbox file is left as is). Record where it came from: origin_url and the license as stated by the source, or leave license out to record unknown. A later definition of the same id replaces it for all paints that use it.",
            "inputSchema": {"type": "object", "properties": {
                "project": project,
                "file": {"type": "string", "description": "File name in inbox/ (from list_inbox)."},
                "id": {"type": "string", "pattern": "^[a-z0-9-]{1,64}$"},
                "category": {"type": "string", "pattern": "^[a-z0-9-]{1,64}$", "default": "floor"},
                "tile_size_m": {"type": "array", "items": {"type": "number", "exclusiveMinimum": 0}, "minItems": 2, "maxItems": 2,
                    "description": "Real width and height one texture image covers, metres."},
                "origin_url": {"type": "string"},
                "license": {"type": "string"},
                "expected_revision": {"type": "integer", "minimum": 0}
            }, "required": ["project", "file", "id", "tile_size_m"], "additionalProperties": false}}),
    ]
}
