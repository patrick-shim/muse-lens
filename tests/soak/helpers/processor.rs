//! Stands in for the person check of the app. It speaks the same lines, and sees in a photo what
//! `world/drawing.mjs` wrote into it.
use std::{fs, io, path::Path};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Answer<T> = Result<T, Box<dyn std::error::Error>>;

fn look(args: &Value, analyze: bool) -> Answer<Value> {
    let bytes = fs::read(args["path"].as_str().ok_or("no path")?)?;
    let side = |at: usize| -> Answer<u32> {
        Ok(u32::from_be_bytes(
            bytes.get(at..at + 4).ok_or("no photo")?.try_into()?,
        ))
    };
    let (width, height) = (side(16)?, side(20)?);
    let metadata = json!({
        "width": width, "height": height, "format": "PNG", "mime_type": "image/png",
        "file_suffix": ".png",
    });
    if !analyze {
        return Ok(metadata);
    }
    let policy = &args["policy"];
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(300)]);
    let kind = head
        .split_once("KIND:")
        .and_then(|(_, rest)| rest.split_once(';'))
        .map_or("none", |(kind, _)| kind);
    let (decision, score) = match kind {
        "person" => ("human", 0.9),
        // Only the third contract knows photos that may show a person.
        "unsure" if policy["contract_version"] == 3 => ("uncertain", 0.3),
        _ => ("no_human", 0.02),
    };
    let (w, h) = (f64::from(width), f64::from(height));
    let found = if decision == "human" {
        json!([{"bbox_xywh": [w * 0.2, h * 0.15, w * 0.6, h * 0.8], "score": 0.9}])
    } else {
        json!([])
    };
    Ok(json!({
        "metadata": metadata,
        "analysis": {
            "decision": decision, "had_error": false,
            "policy_sha256": policy["policy_sha256"],
            "model_manifest_sha256": policy["model_manifest_sha256"],
            "analyzer_version": policy["analyzer_version"],
            "decision_policy_version": policy["decision_policy_version"],
            "runtime_provider": "onnx_cpu", "runtime_versions": {},
            "evidence": {
                "original_sha256": hex::encode(Sha256::digest(&bytes)),
                "original_byte_size": bytes.len(),
                "components": [{
                    "state": "ok", "decision": decision, "error_type": null, "score": score,
                    "detections": found,
                }],
            },
        },
    }))
}

fn main() -> Answer<()> {
    let resources = std::env::args_os().nth(2).ok_or("no resources")?;
    let manifest: Value = serde_json::from_slice(&fs::read(
        Path::new(&resources).join("native-processing.json"),
    )?)?;
    for line in io::stdin().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let result = if request["op"] == "processing_readiness" {
            json!({
                "provider": "onnx_cpu",
                "model_manifest": manifest["model_manifest_sha256"],
                "detector_version": manifest["analyzer_version"],
                "decision_policy_version": manifest["decision_policy_version"],
                "preprocessing_manifest_sha256": manifest["preprocessing_manifest_sha256"],
                "models": ["ultralytics/yolo11n"],
            })
        } else {
            look(&request["args"], request["op"] == "analyze_image")?
        };
        println!(
            "{}",
            json!({
                "v": 1, "type": "response", "id": request["id"], "generation": 0, "ok": true,
                "result": result.to_string(),
            })
        );
    }
    Ok(())
}
