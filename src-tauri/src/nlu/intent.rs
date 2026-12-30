#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CleanedIntent {
    /// Explicit action ID (e.g. "action:hide_desktop_icons")
    Action(String),
    /// Search/launch query cleaned from spoken fillers
    AppQuery(String),
    /// Nothing meaningful recognized
    Empty,
}

/// Removes SenseVoice metadata tags like `<|zh|><|NEUTRAL|><|Speech|><|woitn|>`
pub fn strip_asr_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' && chars.peek() == Some(&'|') {
            // Skip until "|>"
            let mut prev = '\0';
            for inner in chars.by_ref() {
                if prev == '|' && inner == '>' {
                    break;
                }
                prev = inner;
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn trim_punctuation(s: &str) -> &str {
    let punct = [
        ' ', '\t', '\n', '\r', '。', '，', '！', '？', '、', '；', '：', '“', '”', '‘', '’',
        '.', ',', '!', '?', ';', ':', '"', '\'', '…', '~', '～',
    ];
    s.trim_matches(|c| punct.contains(&c))
}

pub fn clean_voice_command(raw: &str) -> CleanedIntent {
    let no_tags = strip_asr_tags(raw);
    let mut text = trim_punctuation(&no_tags).to_string();
    if text.is_empty() {
        return CleanedIntent::Empty;
    }

    // Check explicit desktop icon intents first
    let compact = text.to_lowercase().replace(' ', "");
    if (compact.contains("隐藏") || compact.contains("收起") || compact.contains("清空") || compact.contains("关掉") || compact.contains("关闭"))
        && (compact.contains("桌面") || compact.contains("图标"))
    {
        return CleanedIntent::Action("action:hide_desktop_icons".to_string());
    }
    if (compact.contains("显示") || compact.contains("恢复") || compact.contains("打开") || compact.contains("出来"))
        && compact.contains("桌面图标")
    {
        return CleanedIntent::Action("action:show_desktop_icons".to_string());
    }
    if compact.contains("切换") && compact.contains("桌面图标") {
        return CleanedIntent::Action("action:toggle_desktop_icons".to_string());
    }
    if compact.contains("锁屏") || compact.contains("锁定屏幕") || compact.contains("锁定电脑") {
        return CleanedIntent::Action("action:lock_screen".to_string());
    }
    if compact.contains("下载文件夹") || compact.contains("下载目录") {
        return CleanedIntent::Action("action:open_downloads".to_string());
    }

    // Iteratively strip polite/verb prefixes
    let prefixes = [
        "你好", "小月", "月夜", "麻烦你", "麻烦", "请帮我", "帮我", "给我", "我要", "我想", "请你", "请",
        "赶紧", "快点", "直接", "马上",
        "打开一下", "开启一下", "启动一下", "运行一下", "点开一下",
        "打开", "开启", "启动", "运行", "点开", "进入", "开一下", "开个", "开",
        "open ", "launch ", "start ", "run ",
    ];
    loop {
        let trimmed = trim_punctuation(&text).to_string();
        let lower = trimmed.to_lowercase();
        let mut stripped = false;
        for p in prefixes {
            if lower.starts_with(p) {
                let candidate = trim_punctuation(&trimmed[p.len()..]).to_string();
                if !candidate.is_empty() {
                    text = candidate;
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }

    // Strip trailing fillers
    let suffixes = [
        "这个软件", "这个程序", "这个应用", "软件", "程序", "应用",
        "一下下", "一下", "吧", "呀", "啊", "呢", "哦", "嘛", "哈", "啦",
        "please",
    ];
    loop {
        let trimmed = trim_punctuation(&text).to_string();
        let lower = trimmed.to_lowercase();
        let mut stripped = false;
        for s in suffixes {
            if lower.ends_with(s) {
                let new_len = trimmed.len() - s.len();
                let candidate = trim_punctuation(&trimmed[..new_len]).to_string();
                if !candidate.is_empty() {
                    text = candidate;
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }

    let final_text = trim_punctuation(&text).to_string();
    if final_text.is_empty() {
        CleanedIntent::Empty
    } else {
        CleanedIntent::AppQuery(final_text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_spoken_chinese_and_tags() {
        assert_eq!(
            clean_voice_command("<|zh|><|NEUTRAL|><|Speech|><|woitn|>帮我打开一下微信吧。"),
            CleanedIntent::AppQuery("微信".to_string())
        );
        assert_eq!(
            clean_voice_command("启动网易云音乐软件！"),
            CleanedIntent::AppQuery("网易云音乐".to_string())
        );
        assert_eq!(
            clean_voice_command("Open VS Code please."),
            CleanedIntent::AppQuery("VS Code".to_string())
        );
    }

    #[test]
    fn detects_desktop_and_system_actions() {
        assert_eq!(
            clean_voice_command("帮我隐藏桌面图标"),
            CleanedIntent::Action("action:hide_desktop_icons".to_string())
        );
        assert_eq!(
            clean_voice_command("恢复桌面图标吧"),
            CleanedIntent::Action("action:show_desktop_icons".to_string())
        );
        assert_eq!(
            clean_voice_command("给我锁屏"),
            CleanedIntent::Action("action:lock_screen".to_string())
        );
    }
}
