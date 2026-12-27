//! Stands in for the person detector in the tests of `photo_trial`, on every system. The
//! folder after `--resources` holds a file named after the hash of each photo with its score,
//! `no` for a photo without an answer, or `gone` where the program ends by itself.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Write},
    path::PathBuf,
};

fn main() {
    let folder = PathBuf::from(std::env::args_os().nth(2).expect("--resources <folder>"));
    let mut starts = fs::File::options()
        .create(true)
        .append(true)
        .open(folder.join("starts"))
        .unwrap();
    writeln!(starts, "started").unwrap();
    let mut report: Value =
        serde_json::from_slice(&fs::read(folder.join("report")).unwrap()).unwrap();
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let args = &request["args"];
        // Like the real one it reads the photo where it was put.
        let bytes = fs::metadata(args["path"].as_str().unwrap()).unwrap().len();
        assert_eq!(args["expected_byte_size"], bytes);
        let sha256 = args["expected_sha256"].as_str().unwrap();
        let mut answer = json!({"v":1,"type":"response","id":request["id"],"generation":0});
        match fs::read_to_string(folder.join(sha256)).unwrap().as_str() {
            "gone" => std::process::exit(1),
            "no" => {
                answer["ok"] = json!(false);
                answer["code"] = json!("processing_failed");
            }
            score => {
                let evidence = &mut report["analysis"]["evidence"];
                evidence["original_sha256"] = json!(sha256);
                evidence["original_byte_size"] = json!(bytes);
                evidence["components"][0]["score"] = json!(score.parse::<f64>().unwrap());
                answer["ok"] = json!(true);
                answer["result"] = json!(report.to_string());
            }
        }
        println!("{answer}");
    }
}
