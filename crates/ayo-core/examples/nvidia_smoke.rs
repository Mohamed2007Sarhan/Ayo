//! Live NVIDIA API smoke test. Run on a machine with network access:
//!
//!     export NVIDIA_API_KEY=nvapi-...
//!     cargo run -p ayo-core --example nvidia_smoke
//!
//! It checks: connectivity/auth, streaming text, reasoning output, usage reporting,
//! image input, tool calling, and which optional parameters the server rejected.
//! Nothing here prints the API key.
use ayo_core::ai::provider::collect;
use ayo_core::ai::*;
use ayo_core::security::{EnvSecretStore, SecretStore, NVIDIA_KEY_NAME};
use futures_util::StreamExt;
use ::image::{ImageBuffer, ImageOutputFormat, Rgb};
use std::io::{Cursor, Write};
use tokio_util::sync::CancellationToken;

fn pass(name: &str, detail: &str) { println!("  PASS  {name}  {detail}"); }
fn fail(name: &str, detail: &str) { println!("  FAIL  {name}  {detail}"); }

#[tokio::main]
async fn main() {
    let key = EnvSecretStore.get(NVIDIA_KEY_NAME).unwrap();
    if key.is_none() { eprintln!("NVIDIA_API_KEY is not set."); std::process::exit(2); }
    let p = OpenAiCompatProvider::nvidia(key).unwrap();
    println!("Model: {}\nEndpoint: {}\n", p.model(), NVIDIA_BASE_URL);
    let mut failures = 0;

    match p.health_check(CancellationToken::new()).await {
        Ok(h) => pass("connectivity/auth", &format!("{} ms, model listed: {:?}", h.latency_ms, h.model_listed)),
        Err(e) => { fail("connectivity/auth", &e.to_string()); failures += 1; }
    }

    // 1. Streaming text with the spec baseline (thinking on).
    let req = ChatRequest { messages: vec![ChatMessage::user("Reply with exactly: pong")], ..Default::default() };
    match p.stream_chat(req, CancellationToken::new()).await {
        Ok(mut s) => {
            let (mut text, mut reasoning, mut chunks, mut usage) = (String::new(), 0usize, 0usize, None);
            let mut err = None;
            print!("  stream: ");
            while let Some(ev) = s.next().await {
                match ev {
                    Ok(StreamEvent::Text(t)) => { chunks += 1; print!("{t}"); let _ = std::io::stdout().flush(); text.push_str(&t); }
                    Ok(StreamEvent::Reasoning(t)) => reasoning += t.len(),
                    Ok(StreamEvent::Usage(u)) => usage = Some(u),
                    Ok(_) => {}
                    Err(e) => { err = Some(e.to_string()); break; }
                }
            }
            println!();
            match err {
                None if !text.is_empty() => pass("streaming", &format!("{chunks} text chunks, {reasoning} reasoning bytes, usage: {usage:?}")),
                None => { fail("streaming", "stream finished with no text (thinking may have consumed the budget)"); failures += 1; }
                Some(e) => { fail("streaming", &e); failures += 1; }
            }
            if reasoning == 0 { println!("  NOTE  no reasoning_content seen: the server may emit thinking differently; check the raw format"); }
        }
        Err(e) => { fail("streaming", &e.to_string()); failures += 1; }
    }

    // 2. Image input.
    let img = ImageBuffer::from_fn(64, 64, |x, _| if x < 32 { Rgb([255u8, 0, 0]) } else { Rgb([0, 0, 255]) });
    let mut png = Cursor::new(Vec::new());
    ::image::DynamicImage::ImageRgb8(img).write_to(&mut png, ImageOutputFormat::Png).unwrap();
    let prepared = ayo_core::ai::image::prepare_image(&png.into_inner(), &Default::default()).unwrap();
    let msg = ChatMessage::user("Name the two main colours in this image, briefly.").with_image_data_url(prepared.data_url);
    let req = ChatRequest { messages: vec![msg], ..Default::default() };
    match async { collect(p.stream_chat(req, CancellationToken::new()).await?).await }.await {
        Ok(r) => pass("image input", &format!("answer: {:?}", r.text.chars().take(120).collect::<String>())),
        Err(e) => { fail("image input", &e.to_string()); failures += 1; }
    }

    // 3. Tool calling.
    let tool = ToolDefinition { name: "list_dir".into(), description: "List a directory".into(),
        parameters: serde_json::json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}) };
    let req = ChatRequest { messages: vec![ChatMessage::user("List the directory /tmp using the tool.")], tools: vec![tool], ..Default::default() };
    match async { collect(p.stream_chat(req, CancellationToken::new()).await?).await }.await {
        Ok(r) if !r.tool_calls.is_empty() => pass("tool calling", &format!("{} call(s): {:?}", r.tool_calls.len(), r.tool_calls[0])),
        Ok(r) => { fail("tool calling", &format!("no tool call returned; text: {:?}", r.text.chars().take(100).collect::<String>())); failures += 1; }
        Err(e) => { fail("tool calling", &e.to_string()); failures += 1; }
    }

    println!("\nOptional parameters the server rejected (auto-disabled): {:?}", p.disabled_params());
    println!("{}", if failures == 0 { "\nAll checks passed." } else { "\nSome checks failed; send this output back for debugging." });
    std::process::exit(if failures == 0 { 0 } else { 1 });
}
