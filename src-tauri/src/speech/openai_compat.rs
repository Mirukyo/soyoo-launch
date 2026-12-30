use reqwest::multipart::{Form, Part};
use serde_json::Value;

pub async fn transcribe_wav(
    wav_bytes: &[u8],
    api_key: &str,
    base_url: &str,
    model: &str,
    provider_label: &str,
    pass_language: bool,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(format!("请先在「设置」里填写 {provider_label} 的 API 密钥"));
    }

    let trimmed_base = base_url.trim().trim_end_matches('/');
    if trimmed_base.is_empty() {
        return Err(format!("请先在「设置」里填写 {provider_label} 的接口地址"));
    }
    let url = if trimmed_base.ends_with("/audio/transcriptions") {
        trimmed_base.to_string()
    } else {
        format!("{trimmed_base}/audio/transcriptions")
    };

    let chosen_model = model.trim();
    if chosen_model.is_empty() {
        return Err(format!("请先在「设置」里填写 {provider_label} 的模型名称"));
    }

    let file_part = Part::bytes(wav_bytes.to_vec())
        .file_name("command.wav")
        .mime_str("audio/wav")
        .map_err(|e| format!("音频格式准备失败：{e}"))?;

    let mut form = Form::new()
        .part("file", file_part)
        .text("model", chosen_model.to_string());
    if pass_language {
        form = form.text("language", "zh");
    }

    let resp = crate::speech::shared_http_client()
        .post(&url)
        .bearer_auth(key)
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("连接 {provider_label} 失败，请检查网络或接口地址：{e}"))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let short_body: String = body.chars().take(120).collect();
        return Err(format!(
            "{provider_label} 返回异常（{code}）：{}",
            if short_body.is_empty() {
                "请检查密钥或模型名是否正确"
            } else {
                &short_body
            }
        ));
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析 {provider_label} 返回结果失败：{e}"))?;
    Ok(data
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string())
}
