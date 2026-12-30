use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde_json::{json, Value};

pub async fn transcribe_wav(
    wav_bytes: &[u8],
    api_key: &str,
    model: &str,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("请先在「设置」里填写 Google Gemini 的 API 密钥".to_string());
    }
    let chosen_model = if model.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        model.trim()
    };

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{chosen_model}:generateContent?key={key}"
    );
    let b64 = BASE64.encode(wav_bytes);
    let body = json!({
        "contents": [{
            "parts": [
                { "text": "Transcribe the user's spoken command accurately in its original language (Chinese or English). Return only the plain transcript text with no extra explanation." },
                { "inline_data": { "mime_type": "audio/wav", "data": b64 } }
            ]
        }]
    });

    let resp = crate::speech::shared_http_client()
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("连接 Google Gemini 失败（国内网络可能无法直连）：{e}"))?;

    if !resp.status().is_success() {
        let code = resp.status();
        return Err(format!("Google Gemini 返回异常：{code}"));
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析 Google Gemini 响应失败：{e}"))?;
    let text = data
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(text)
}
