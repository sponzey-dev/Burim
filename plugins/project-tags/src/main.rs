use serde_json::{Value, json};
use std::{collections::BTreeMap, error::Error, fs::File, io};

fn main() -> Result<(), Box<dyn Error>> {
    let input: Value = serde_json::from_reader(io::stdin().lock())?;
    if input["version"] != 1 || input["hook"] != "alert-title" {
        return Err("Unsupported Burim contract".into());
    }
    let project = input["project"].as_str().ok_or("Missing project path")?;
    let tags: BTreeMap<String, String> = serde_json::from_reader(File::open("projects.json")?)?;
    println!(
        "{}",
        json!({"prefix": tags.get(project).map(String::as_str).unwrap_or("")})
    );
    Ok(())
}
