// Only store template sources. Saving or importing a script never executes it.
use crate::engine::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
#[derive(Serialize, Deserialize)]
struct Pair {
    en: String,
    #[serde(rename = "zh-CN")]
    zh: String,
}
#[derive(Serialize, Deserialize)]
struct Template {
    #[serde(default)]
    id: String,
    name: Pair,
    description: Pair,
    instructions: Pair,
    script: Value,
}
fn load(db: &Connection) -> Result<Vec<Template>> {
    let saved: Option<String> = db
        .query_row(
            "SELECT value FROM preferences WHERE name='templates'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(serde_json::from_str(
        saved
            .as_deref()
            .unwrap_or(include_str!("../templates.json")),
    )?)
}
pub fn list(db: &Connection) -> Result<Value> {
    Ok(serde_json::to_value(load(db)?)?)
}
fn unique(name: &mut String, names: &mut HashSet<String>) {
    let base = name.clone();
    let mut index = 2;
    while !names.insert(name.clone()) {
        *name = format!("{base} ({index})");
        index += 1;
    }
}
pub fn edit(db: &mut Connection, op: &str, input: &Value) -> Result<()> {
    if input.to_string().len() > 10_000_000 {
        return Err("文件超过 10 MB".into());
    }
    let tx = db.transaction()?;
    let mut rows = load(&tx)?;
    match op {
        "template_restore" => rows = serde_json::from_str(include_str!("../templates.json"))?,
        "template_remove" => {
            let id = input["id"].as_str().ok_or("缺少模板")?;
            rows.retain(|r| r.id != id);
        }
        "template_import" | "template_save" => {
            let import = op == "template_import";
            let incoming: Vec<Template> = if import {
                if input["version"] != 1 || input["format"] != "site-runner-templates" {
                    return Err("请选择版本 1 的模板文件".into());
                }
                serde_json::from_value(input["templates"].clone())?
            } else {
                vec![serde_json::from_value(input.clone())?]
            };
            if incoming.is_empty() || incoming.len() > 500 {
                return Err("请选择 1 至 500 个模板".into());
            }
            let mut en = rows.iter().map(|r| r.name.en.clone()).collect();
            let mut zh = rows.iter().map(|r| r.name.zh.clone()).collect();
            for mut item in incoming {
                for pair in [
                    &mut item.name,
                    &mut item.description,
                    &mut item.instructions,
                ] {
                    pair.zh = pair.zh.trim().to_owned();
                    pair.en = pair.en.trim().to_owned();
                }
                if item.name.zh.is_empty() || item.name.en.is_empty() {
                    return Err("请填写双语名称".into());
                }
                if !item.script.is_null() {
                    let code = item.script.as_str().ok_or("无效的脚本字段")?.trim();
                    item.script = if code.is_empty() {
                        Value::Null
                    } else {
                        json!(code)
                    };
                }
                if import || item.id.is_empty() {
                    unique(&mut item.name.en, &mut en);
                    unique(&mut item.name.zh, &mut zh);
                    item.id = tx.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
                    rows.push(item);
                } else {
                    let old = rows
                        .iter_mut()
                        .find(|r| r.id == item.id)
                        .ok_or("模板不存在")?;
                    *old = item;
                }
            }
        }
        _ => return Err("无效模板操作".into()),
    }
    tx.execute(
        "INSERT OR REPLACE INTO preferences VALUES('templates',?)",
        [serde_json::to_string(&rows)?],
    )?;
    tx.commit()?;
    Ok(())
}
