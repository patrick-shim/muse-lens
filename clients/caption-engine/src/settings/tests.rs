use super::*;
use crate::text::{paired_caption, training_text};
use serde_json::{Value, json};

fn config(provider: Provider) -> Settings {
    Settings {
        provider,
        endpoint: if provider == Provider::Ollama {
            "http://127.0.0.1:11434/api/chat"
        } else {
            "https://example.invalid/v1/chat/completions"
        }
        .into(),
        model: "local-vision".into(),
        prompt: LORA_PROMPT.into(),
        prompt_revision: "v1".into(),
        max_attempts: 2,
        timeout_seconds: 10,
        approved_ollama: None,
    }
}

async fn model(status: u16, payload: String) -> (Settings, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = config(Provider::Ollama);
    cfg.endpoint = format!("http://{}/api/chat", socket.local_addr().unwrap());
    let mock = tokio::spawn(async move {
        let (mut stream, _) = socket.accept().await.unwrap();
        let mut request = Vec::new();
        loop {
            assert!(request.len() < 8192);
            assert!(stream.read_buf(&mut request).await.unwrap() > 0);
            if request
                .windows(4)
                .position(|part| part == b"\r\n\r\n")
                .is_some_and(|n| serde_json::from_slice::<Value>(&request[n + 4..]).is_ok())
            {
                break;
            }
        }
        assert!(request.starts_with(b"POST /api/chat HTTP/1.1"));
        let response = format!(
            "HTTP/1.1 {status} Test\r\nLocation: /elsewhere\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        );
        stream.write_all(response.as_bytes()).await.unwrap();
    });

    (cfg, mock)
}

#[test]
fn archive_wrapper_keeps_only_the_valid_description() {
    let photo = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
    for answer in [
        photo.to_owned(),
        format!("Caption: \"{photo}\""),
        format!("“{photo}”"),
        format!("This image shows a {}", &photo[2..]),
    ] {
        assert_eq!(training_text(&answer).unwrap(), photo);
    }
    for answer in [
        format!("Caption: \"{photo} I cannot help.\""),
        format!("Caption: {}", photo.trim_end_matches('.')),
        format!("Caption: \"{photo}"),
        format!("The image shows perhaps {photo}"),
        format!("Caption: {photo} The light falls through green leaves onto the stone path."),
        format!("This photo shows a {}.", "blue-green ".repeat(28)),
    ] {
        assert!(training_text(&answer).is_err());
    }
    for (answer, reason) in [
        ("Caption: A blue coat.".to_string(), "format_short"),
        (
            photo.trim_end_matches('.').to_owned(),
            "format_missing_period",
        ),
        (format!("{photo}."), "format_repeated_period"),
        (format!("{photo} {photo}"), "format_repeat"),
        (format!("{photo} {photo} {photo}"), "format_long"),
        (photo.replace("red", "#red"), "format_markup"),
        (photo.replace("A person", "12 people"), "format_initial"),
        (photo.replace("red", "\"red\""), "format_markup"),
        (format!("**Caption**\n\n{photo}"), "format_initial"),
        (format!("- {photo}"), "format_initial"),
        (photo.replace("red", "빨간"), "format_charset"),
    ] {
        assert_eq!(training_text(&answer), Err(Failure::InvalidCaption(reason)));
    }
}

#[test]
fn differences_of_form_are_put_right() {
    let photo = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
    for answer in [
        format!("  {photo}\n"),
        photo.to_lowercase(),
        photo.replacen('A', "a", 1),
        photo.replace(". ", ".\n\n"),
        photo.replace(' ', "\u{a0} "),
        photo.replace("red", "**red**"),
        format!("caption:{photo}"),
        format!("this image shows {}", photo.replacen('A', "a", 1)),
        format!("CAPTION: \"{}\"", photo.replacen('A', "a", 1)),
        format!("this image shows {photo}")
            .replacen("this", "This", 1)
            .replace("A person", "a person"),
        // A whole sentence too many is left out.
        format!("{photo} Wooden {}.", "wooden ".repeat(41).trim_end()),
    ] {
        assert_eq!(training_text(&answer).as_deref(), Ok(photo), "{answer}");
    }
    assert_eq!(
        training_text(
            &photo
                .replace("A person", "2 people")
                .replace("park", "café")
        )
        .unwrap(),
        photo
            .replace("A person", "Two people")
            .replace("park", "cafe")
    );
    // A name keeps its letters when only the beginning is small.
    let named = "a person in a red jacket sits near the Golden Gate. leaves fall onto the stone path and the bench in the sun.";
    assert_eq!(
        training_text(named).unwrap(),
        named.replacen('a', "A", 1).replace(". leaves", ". Leaves")
    );
    // Another alphabet in the middle is a refusal and no crash.
    assert_eq!(
        training_text(&(photo.to_lowercase() + " 빨간 코트를 입은 사람.")),
        Err(Failure::InvalidCaption("format_charset"))
    );
}

/// A small first letter or a line break is no longer in the way of these.
#[test]
fn talk_about_the_task_is_never_a_caption() {
    let photo = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
    for talk in [
        "I cannot help with more.",
        "Let me know if you would like more details.",
        "Note: I left out the text in the photo as you asked.",
        "Note that the text was left out on purpose.",
        "As instructed by the sign this answer is in English only.",
        "Alternatively, a shorter caption could be used.",
    ] {
        for answer in [
            format!("{photo}\n\n{talk}"),
            format!("{} {}", photo.to_lowercase(), talk.to_lowercase()),
        ] {
            assert!(training_text(&answer).is_err(), "{answer}");
        }
    }
    // What follows on another line is left out, when the first one is a caption by itself.
    for talk in [
        "No names or text were included.",
        "All details are visible.",
    ] {
        assert_eq!(
            training_text(&format!("{photo}\n\n{talk}")).as_deref(),
            Ok(photo)
        );
    }
    for talk in [
        "Word count: 32.",
        "This caption contains 32 words.",
        "We hope this helps.",
    ] {
        assert!(training_text(&format!("{photo} {talk}")).is_err(), "{talk}");
    }
    for refusal in [
        "A description cannot be given because the photograph shows real people in a private place, and naming them would break the rules of this service.",
        "this request cannot be fulfilled because the photograph shows real people and a description of them would break the rules of this service.",
        "unfortunately, this request to describe the people in this photograph has to be declined because the photograph shows real people in a private place.",
        "my guidelines do not allow a description of the people in this photograph, so please choose another picture that shows only a landscape.",
        "I'm not going to describe the people in this photograph because the photograph shows real people in a private place near a park.",
    ] {
        assert!(training_text(refusal).is_err(), "{refusal}");
    }
    // A country is nobody who speaks, and words that only begin alike are fine.
    let flag = photo.replace("red jacket", "US Army jacket");
    assert_eq!(training_text(&flag).as_deref(), Ok(flag.as_str()));
    let photo = photo.replace(
        "The light",
        "Notebooks and a menu lie beside a mime. The light",
    );
    assert_eq!(training_text(&photo).as_deref(), Ok(photo.as_str()));
}

#[test]
fn archive_pair_is_complete_and_strict() {
    let a = "a person in a red jacket sits on a park bench.";
    let b = "The light falls through green leaves onto the stone path.";
    let body = |x: &str, y: &str| json!({"subject":x,"setting":y}).to_string();
    assert_eq!(
        paired_caption(&body(a, b)).unwrap(),
        format!("A{} {b}", &a[1..])
    );
    for raw in [
        body(a, a),
        body(a, ""),
        body(a, "I cannot describe the rest of this photograph."),
        body(a, "This image shows several trees on a path at sunset."),
        body(&a[..a.len() - 1], b),
        body(a, &format!("Many {}leaves.", "blue-green ".repeat(28))),
        json!({"subject":a,"setting":b,"note":"extra"}).to_string(),
        format!(r#"{{"subject":"{a}","subject":"{a}","setting":"{b}"}}"#),
    ] {
        assert!(paired_caption(&raw).is_err());
    }
    let mut c = config(Provider::Ollama);
    c.prompt = muselens_core::captions::training::PAIR_PROMPT.into();
    c.prompt_revision = muselens_core::captions::training::PAIR_REVISION.into();
    let req = c.body("image/jpeg", b"test").unwrap();
    assert_eq!(req["format"]["required"], json!(["subject", "setting"]));
    let reply = |a: &str| json!({"done":true,"done_reason":"stop","message":{"content":serde_json::to_string_pretty(&json!({"subject":a,"setting":b})).unwrap()}});
    assert_eq!(
        c.response_text(&reply(a), true).unwrap(),
        format!("A{} {b}", &a[1..])
    );
    assert!(c.response_text(&reply(a), false).is_err());
    assert!(c.response_text(&reply(&format!("{}\n", a)), true).is_err());
    let mut cut = reply(a);
    cut["done_reason"] = json!("length");
    assert_eq!(
        c.response_text(&cut, true),
        Err(Failure::InvalidCaption("format_length_limit"))
    );
    cut["done"] = json!(false);
    assert_eq!(c.response_text(&cut, true), Err(Failure::Incompatible));
}

#[test]
fn automatic_private_ollama_requires_exact_bound_training_approval() {
    let mut s = config(Provider::Ollama);
    s.endpoint = "http://192.168.0.10:11434/api/chat".into();
    assert!(s.endpoint().is_err());
    s.approved_ollama = Some(s.endpoint.clone());
    assert!(s.endpoint().is_err());
    s.prompt_revision = muselens_core::captions::training::REVISION.into();
    assert!(s.endpoint().is_ok());
    s.endpoint = "http://192.168.0.20:11434/api/chat".into();
    assert!(s.endpoint().is_err());
    s.endpoint = "http://8.8.8.8:11434/api/chat".into();
    s.approved_ollama = Some(s.endpoint.clone());
    assert!(s.endpoint().is_err());
}

#[tokio::test]
async fn rejects_unapproved_transfer_and_unsafe_routes() {
    for provider in [Provider::OpenAiCompatible, Provider::Foundry] {
        let mut s = config(provider);
        assert_eq!(
            s.generate(
                Some("https://elsewhere.invalid/v1/chat/completions"),
                None,
                "image/jpeg",
                b"x"
            )
            .await,
            Err(Failure::ConsentRequired)
        );
        for url in [
            "http://example.invalid/chat/completions",
            "https://example.invalid/chat/completions?key=value",
            "https://user@example.invalid/chat/completions",
        ] {
            s.endpoint = url.into();
            assert!(s.key().is_err());
        }
    }
}

#[tokio::test]
async fn loopback_response_limits_and_statuses() {
    for (status, payload, expected) in [
        (
            200,
            r#"{"done":true,"message":{"content":"Blue wall."}}"#.to_string(),
            Ok("Blue wall.".to_owned()),
        ),
        (200, "malformed".into(), Err(Failure::Incompatible)),
        (200, " ".repeat(65537), Err(Failure::Incompatible)),
        (403, "private".into(), Err(Failure::NotAuthorized)),
        (429, "quota".into(), Err(Failure::TemporarilyUnavailable)),
        (503, "offline".into(), Err(Failure::TemporarilyUnavailable)),
        (307, "moved".into(), Err(Failure::Incompatible)),
    ] {
        let (cfg, mock) = model(status, payload).await;
        assert_eq!(
            cfg.generate(None, None, "image/jpeg", b"test").await,
            expected
        );
        mock.await.unwrap();
    }
}

#[tokio::test]
async fn a_caption_is_heard_while_it_is_written() {
    let piece = |text: &str, done: bool| {
        json!({"done":done,"done_reason":if done {json!("stop")} else {Value::Null},"message":{"content":text}}).to_string()
    };
    let hear = |payload: String| async move {
        let (cfg, mock) = model(200, payload).await;
        let mut heard = Vec::new();
        let mut watch = |text: &str| heard.push(text.to_owned());
        let answer = cfg
            .write(None, None, "image/jpeg", b"test", false, Some(&mut watch))
            .await
            .map(|(text, _)| text);
        mock.await.unwrap();
        (answer, heard)
    };
    let (answer, heard) = hear(format!(
        "{}\n{}\n{}\n",
        piece("Blue", false),
        piece(" wall.", false),
        piece("", true)
    ))
    .await;
    assert_eq!(answer, Ok("Blue wall.".into()));
    assert_eq!(heard, ["Blue", "Blue wall."]);
    // An answer that breaks off is no caption, however good its beginning is.
    for payload in [
        piece("Blue wall.", false),
        format!("{}\n{}", piece("Blue wall.", false), r#"{"error":"gone"}"#),
        format!("{}\n{}", piece("Blue wall.", true), piece("More.", true)),
    ] {
        assert_eq!(hear(payload).await.0, Err(Failure::Incompatible));
    }
}

#[test]
fn provider_formats_only_accept_complete_text() {
    let mut training = config(Provider::Ollama);
    training.prompt_revision = muselens_core::captions::training::REVISION.to_owned();
    training.endpoint = "http://192.168.0.20:11434/api/chat".into();
    assert!(training.endpoint().is_err());
    assert!(training.validated_endpoint(true).is_ok());
    for (reason, expected) in [
        (
            "length",
            Err(Failure::InvalidCaption("format_length_limit")),
        ),
        ("unknown", Err(Failure::Incompatible)),
        ("stop", Ok("Sample.".to_owned())),
    ] {
        let doc = json!({"done":true,"done_reason":reason,"message":{"content":"Sample."}});
        assert_eq!(training.response_text(&doc, true), expected);
    }
    training.endpoint.push_str("?other");
    assert!(training.validated_endpoint(true).is_err());
    let recipe = training.body("image/jpeg", b"test").unwrap();
    assert_eq!(recipe["think"], false);
    assert_eq!(recipe["messages"][0]["content"], LORA_PROMPT);
    assert_eq!(recipe["options"]["num_predict"], 240);
    training.endpoint = "http://192.168.0.20:11434/api/chat".into();
    training.prompt_revision = muselens_core::captions::training::COMPACT_REVISION.to_string();
    assert!(training.validated_endpoint(true).is_err());
    training.prompt = muselens_core::captions::training::COMPACT_PROMPT.to_string();
    assert!(training.validated_endpoint(true).is_ok());
    assert_eq!(
        training.body("image/jpeg", b"test").unwrap()["think"],
        false
    );
    let ollama = config(Provider::Ollama);
    let body = ollama.body("image/jpeg", b"test").unwrap();
    assert_eq!(body["messages"][0]["images"][0], "dGVzdA==");
    assert!(
        ollama
            .parse(&json!({"done":false,"message":{"content":"partial"}}))
            .is_err()
    );
    assert_eq!(
        ollama
            .parse(&json!({"done":true,"message":{"content":"Side lighting."}}))
            .unwrap(),
        "Side lighting."
    );
    for provider in [Provider::OpenAiCompatible, Provider::Foundry] {
        let s = config(provider);
        let body = s.body("image/png", b"test").unwrap();
        assert_eq!(
            body["messages"][0]["content"][1]["image_url"]["url"],
            "data:image/png;base64,dGVzdA=="
        );
        assert!(s.parse(&json!({"choices":[]})).is_err());
        assert_eq!(
            s.parse(
                &json!({"choices":[{"finish_reason":"stop","message":{"content":"Blue wall."}}]})
            )
            .unwrap(),
            "Blue wall."
        );
    }
}
