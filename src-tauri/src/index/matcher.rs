use crate::models::{AppCategory, AppEntry, CustomAlias};
use pinyin::ToPinyin;

pub fn to_pinyin_pair(text: &str) -> (String, String) {
    let mut full = String::new();
    let mut initials = String::new();
    for ch in text.chars() {
        if let Some(py) = ch.to_pinyin() {
            full.push_str(py.plain());
            initials.push_str(py.first_letter());
        } else if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                full.push(lc);
                initials.push(lc);
            }
        }
    }
    (full, initials)
}

fn fuzzy_pinyin_norm(py: &str) -> String {
    py.replace("zh", "z")
        .replace("ch", "c")
        .replace("sh", "s")
        .replace("ing", "in")
        .replace("eng", "en")
        .replace("ang", "an")
        .replace('l', "n")
        .replace('f', "h")
}

fn extract_cjk_syllables(text: &str) -> Vec<(char, String)> {
    let mut out = Vec::new();
    for ch in text.chars() {
        if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            if let Some(py) = ch.to_pinyin() {
                out.push((ch, py.plain().to_string()));
            }
        }
    }
    out
}

fn split_initial_final(py: &str) -> (&str, &str) {
    let initials = [
        "zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x",
        "r", "z", "c", "s", "y", "w",
    ];
    for ini in initials {
        if py.starts_with(ini) {
            return (ini, &py[ini.len()..]);
        }
    }
    ("", py)
}

fn norm_initial(ini: &str) -> &str {
    match ini {
        "zh" => "z",
        "ch" => "c",
        "sh" => "s",
        "l" | "r" => "n",
        "f" => "h",
        other => other,
    }
}

fn same_initial_group(a: &str, b: &str) -> bool {
    let groups: &[&[&str]] = &[
        &["b", "p"],
        &["d", "t"],
        &["g", "k"],
        &["j", "q", "x"],
        &["z", "c", "s"],
    ];
    groups.iter().any(|g| g.contains(&a) && g.contains(&b))
}

fn finals_similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let pairs: &[&[&str]] = &[
        &["ong", "ou", "o"],
        &["eng", "en", "e"],
        &["ing", "in", "i"],
        &["ang", "an", "a"],
        &["uo", "o"],
        &["ui", "ei"],
        &["iu", "ou"],
        &["un", "en"],
    ];
    if pairs.iter().any(|g| g.contains(&a) && g.contains(&b)) {
        return true;
    }
    levenshtein(a, b) <= 1 && a.len().max(b.len()) >= 2
}

fn syllable_similarity(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.0;
    }
    let na = fuzzy_pinyin_norm(a);
    let nb = fuzzy_pinyin_norm(b);
    if na == nb {
        return 0.95;
    }

    let (ia, fa) = split_initial_final(a);
    let (ib, fb) = split_initial_final(b);
    let nia = norm_initial(ia);
    let nib = norm_initial(ib);

    if nia == nib && !nia.is_empty() && finals_similar(fa, fb) {
        return 0.80;
    }
    if finals_similar(fa, fb) && fa == fb && same_initial_group(nia, nib) {
        return 0.74;
    }
    if na.len().max(nb.len()) >= 3 && levenshtein(&na, &nb) <= 1 {
        return 0.62;
    }
    0.0
}

fn best_phonetic_window_score(target_text: &str, query_text: &str) -> i32 {
    let t_syls = extract_cjk_syllables(target_text);
    let q_syls = extract_cjk_syllables(query_text);
    let q_len = q_syls.len();
    let t_len = t_syls.len();
    if q_len < 2 || t_len < q_len {
        return 0;
    }

    let mut best_sim = 0.0f32;
    for start in 0..=(t_len - q_len) {
        let mut sum = 0.0f32;
        let mut exact_bonus = 0.0f32;
        for i in 0..q_len {
            let (tc, ref tp) = t_syls[start + i];
            let (qc, ref qp) = q_syls[i];
            sum += syllable_similarity(tp, qp);
            if tc == qc {
                exact_bonus += 0.03;
            }
        }
        let mut avg = sum / q_len as f32 + exact_bonus;
        if start == 0 || start + q_len == t_len {
            avg += 0.04;
        }
        if avg > best_sim {
            best_sim = avg;
        }
    }

    // Handle 1 dropped/extra syllable when q_len >= 3
    if best_sim < 0.72 && q_len >= 3 && t_len > q_len {
        let mut best_skip_sim = 0.0f32;
        for start in 0..=(t_len - q_len) {
            let mut ti = start;
            let mut matched = 0usize;
            let mut sum = 0.0f32;
            for &(qc, ref qp) in &q_syls {
                let mut found_idx = None;
                let mut found_s = 0.0f32;
                let max_look = (ti + 2).min(t_len);
                for k in ti..max_look {
                    let s = syllable_similarity(&t_syls[k].1, qp)
                        + if t_syls[k].0 == qc { 0.03 } else { 0.0 };
                    if s > found_s {
                        found_s = s;
                        found_idx = Some(k);
                    }
                }
                if let Some(idx) = found_idx {
                    if found_s >= 0.70 {
                        sum += found_s;
                        matched += 1;
                        ti = idx + 1;
                    }
                }
            }
            if matched == q_len {
                let avg = sum / q_len as f32;
                if avg > best_skip_sim {
                    best_skip_sim = avg;
                }
            }
        }
        if best_skip_sim > best_sim {
            best_sim = best_skip_sim;
        }
    }

    let threshold = if q_len == 2 { 0.80 } else { 0.72 };
    if best_sim < threshold {
        return 0;
    }

    let clamped = best_sim.clamp(threshold, 1.08);
    let ratio = (clamped - threshold) / (1.08 - threshold);
    (520.0 + ratio * 340.0).round() as i32
}

fn split_title_segments(name: &str) -> Vec<&str> {
    let seps = ['：', ':', '-', '—', '·', '/', '|', '(', ')', '（', '）'];
    name.split(|c| seps.contains(&c))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = if a_chars[i - 1] == b_chars[j - 1] { 0 } else { 1 };
            curr[j] = (prev[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}

fn builtin_alias_pairs() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        ("wechat", &["微信", "wx", "weixin", "聊天"]),
        ("weixin", &["微信", "wx", "wechat", "聊天"]),
        ("微信", &["wx", "weixin", "wechat", "聊天"]),
        ("qq", &["qq", "企鹅", "腾讯qq", "扣扣"]),
        ("tim", &["qq", "办公qq", "tim"]),
        ("edge", &["浏览器", "edge", "microsoft edge", "网页"]),
        ("chrome", &["浏览器", "谷歌", "谷歌浏览器", "chrome"]),
        ("firefox", &["火狐", "浏览器", "firefox"]),
        ("cloudmusic", &["网易云", "网易云音乐", "音乐", "听歌", "wyy"]),
        ("网易云", &["wyy", "音乐", "听歌", "cloudmusic"]),
        ("qqmusic", &["qq音乐", "音乐", "听歌"]),
        ("spotify", &["音乐", "听歌", "spotify"]),
        ("visual studio code", &["vscode", "vs code", "vsc", "写代码", "代码编辑器"]),
        ("code", &["vscode", "vs code", "vsc"]),
        ("jianying", &["剪映", "剪辑", "视频剪辑"]),
        ("剪映", &["jy", "剪辑", "视频剪辑"]),
        ("bilibili", &["b站", "哔哩哔哩", "bili", "小破站"]),
        ("哔哩哔哩", &["b站", "bilibili", "bili"]),
        ("photoshop", &["ps", "p图", "修图"]),
        ("premiere", &["pr", "剪辑"]),
        ("after effects", &["ae", "特效"]),
        ("calculator", &["计算器", "jsq", "calc", "算数"]),
        ("计算器", &["jsq", "calc", "calculator", "算数"]),
        ("notepad", &["记事本", "jsb", "便签", "文本"]),
        ("记事本", &["jsb", "notepad", "便签"]),
        ("paint", &["画图", "画板", "mspaint"]),
        ("terminal", &["终端", "命令行", "powershell", "cmd"]),
        ("explorer", &["文件管理", "我的电脑", "资源管理器", "此电脑"]),
        ("steam", &["steam", "游戏平台", "蒸汽"]),
        ("wegame", &["wegame", "游戏", "腾讯游戏"]),
        ("discord", &["discord", "dc", "语音开黑"]),
        ("telegram", &["telegram", "tg", "电报"]),
        ("obs", &["obs", "录屏", "直播"]),
        ("word", &["word", "文档", "写文档", "docx"]),
        ("excel", &["excel", "表格", "xlsx"]),
        ("powerpoint", &["ppt", "演示", "幻灯片"]),
        ("wps", &["wps", "文档", "表格", "ppt"]),
        ("dingtalk", &["钉钉", "打卡", "dd"]),
        ("feishu", &["飞书", "fs", "lark"]),
        ("douyin", &["抖音", "dy", "刷视频"]),
        ("baidu", &["百度网盘", "网盘", "百度云"]),
    ]
}

pub fn build_aliases(name: &str, extra: &[&str], custom_aliases: &[CustomAlias]) -> Vec<String> {
    let lower = name.to_lowercase();
    let mut result: Vec<String> = Vec::new();
    let mut push_unique = |s: &str| {
        let t = s.trim().to_string();
        if !t.is_empty() && !result.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
            result.push(t);
        }
    };

    for e in extra {
        push_unique(e);
    }

    for (key, vals) in builtin_alias_pairs() {
        if lower.contains(key) {
            for v in *vals {
                push_unique(v);
            }
        }
    }

    for ca in custom_aliases {
        let tgt = ca.target_name.trim().to_lowercase();
        if !tgt.is_empty() && (lower == tgt || lower.contains(&tgt) || tgt.contains(&lower)) {
            push_unique(&ca.alias);
        }
    }

    result
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut h_chars = haystack.chars();
    for nc in needle.chars() {
        let mut found = false;
        for hc in h_chars.by_ref() {
            if hc == nc {
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

pub fn score_entry(entry: &AppEntry, raw_query: &str) -> i32 {
    let q = raw_query.trim().to_lowercase();
    if q.is_empty() {
        let frecency = (entry.use_count.min(20) as i32) * 18;
        let cat_bias = match entry.category {
            AppCategory::Action => 140,
            AppCategory::Social => 95,
            AppCategory::Media => 90,
            AppCategory::Game => 85,
            AppCategory::Office => 80,
            AppCategory::Tool => 65,
            AppCategory::System => 45,
        };
        let icon_bias = if entry.has_icon { 25 } else { 0 };
        return frecency + cat_bias + icon_bias;
    }

    let q_compact = q.replace(' ', "");
    let name_l = entry.name.to_lowercase();
    let name_compact = name_l.replace(' ', "");
    let sub_l = entry.subtitle.to_lowercase();

    let mut best = 0i32;

    // Direct name match
    if name_l == q || name_compact == q_compact {
        best = best.max(1100);
    } else if name_l.starts_with(&q) || name_compact.starts_with(&q_compact) {
        best = best.max(760);
    } else if name_l.contains(&q) || name_compact.contains(&q_compact) {
        best = best.max(520);
    }

    // Segment-level match (e.g. "终末地" matches "明日方舟：终末地" cleanly)
    for seg in split_title_segments(&entry.name) {
        let seg_l = seg.to_lowercase();
        let seg_compact = seg_l.replace(' ', "");
        if seg_l == q || seg_compact == q_compact {
            best = best.max(960);
        } else if seg_l.starts_with(&q) || seg_compact.starts_with(&q_compact) {
            best = best.max(700);
        }
    }

    // Pinyin match on name
    if entry.pinyin_initials == q_compact || entry.pinyin_full == q_compact {
        best = best.max(920);
    } else if !entry.pinyin_initials.is_empty() && entry.pinyin_initials.starts_with(&q_compact) {
        best = best.max(680);
    } else if !entry.pinyin_full.is_empty() && entry.pinyin_full.starts_with(&q_compact) {
        best = best.max(640);
    } else if !entry.pinyin_initials.is_empty() && entry.pinyin_initials.contains(&q_compact) {
        best = best.max(410);
    } else if !entry.pinyin_full.is_empty() && entry.pinyin_full.contains(&q_compact) {
        best = best.max(380);
    }

    // Homophone, accent-normalized, and sliding-window syllable matching
    // (e.g. "威信" -> "微信", "王艺云" -> "网易云音乐", "建议" -> "剪映", "周末地" -> "明日方舟：终末地")
    let (q_py_full, _) = to_pinyin_pair(&q_compact);
    let q_py_fuzzy = fuzzy_pinyin_norm(&q_py_full);
    let entry_py_fuzzy = fuzzy_pinyin_norm(&entry.pinyin_full);
    let has_cjk = q_compact.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    if has_cjk && !q_py_full.is_empty() && !entry.pinyin_full.is_empty() {
        if entry.pinyin_full == q_py_full {
            best = best.max(880);
        } else if q_py_fuzzy.len() >= 3 && entry_py_fuzzy == q_py_fuzzy {
            best = best.max(820);
        } else if q_py_fuzzy.len() >= 4
            && entry_py_fuzzy.starts_with(&q_py_fuzzy)
            && q_compact.chars().count() >= 2
        {
            best = best.max(620);
        } else if q_py_fuzzy.len() >= 5
            && entry_py_fuzzy.len() >= 4
            && levenshtein(&entry_py_fuzzy, &q_py_fuzzy) <= 1
        {
            best = best.max(540);
        }

        let win_score = best_phonetic_window_score(&entry.name, &q_compact);
        if win_score > 0 {
            best = best.max(win_score);
        }
    }

    // Alias matches (including pinyin, homophones & phonetic window of Chinese aliases)
    for alias in &entry.aliases {
        let al = alias.to_lowercase();
        let al_compact = al.replace(' ', "");
        if al == q || al_compact == q_compact {
            best = best.max(980);
        } else if al.starts_with(&q) || al_compact.starts_with(&q_compact) {
            best = best.max(650);
        } else if al.contains(&q) || al_compact.contains(&q_compact) {
            best = best.max(430);
        } else {
            let (apy_full, apy_init) = to_pinyin_pair(&al_compact);
            let apy_fuzzy = fuzzy_pinyin_norm(&apy_full);
            if apy_init == q_compact || apy_full == q_compact {
                best = best.max(720);
            } else if !apy_init.is_empty() && apy_init.starts_with(&q_compact) {
                best = best.max(460);
            } else if has_cjk && !q_py_full.is_empty() && !apy_full.is_empty() {
                if apy_full == q_py_full {
                    best = best.max(800);
                } else if q_py_fuzzy.len() >= 3 && apy_fuzzy == q_py_fuzzy {
                    best = best.max(740);
                } else if q_py_fuzzy.len() >= 5
                    && apy_fuzzy.len() >= 4
                    && levenshtein(&apy_fuzzy, &q_py_fuzzy) <= 1
                {
                    best = best.max(510);
                }
                let a_win = best_phonetic_window_score(alias, &q_compact);
                if a_win > 0 {
                    best = best.max(a_win - 40);
                }
            }
        }
    }

    // Subtitle match (weak signal)
    if best == 0 && sub_l.contains(&q) {
        best = best.max(180);
    }

    // Ordered subsequence fuzzy match (e.g., "vsc" -> "visual studio code")
    if best == 0 && q_compact.chars().count() >= 2 && is_subsequence(&q_compact, &name_compact) {
        best = best.max(240);
    }
    if best == 0
        && q_compact.chars().count() >= 2
        && !entry.pinyin_initials.is_empty()
        && is_subsequence(&q_compact, &entry.pinyin_initials)
    {
        best = best.max(210);
    }

    if best == 0 {
        return 0;
    }

    // Tie-breakers: frecency + shorter name + real icon
    let frecency = (entry.use_count.min(20) as i32) * 14;
    let icon_bonus = if entry.has_icon { 10 } else { 0 };
    let length_penalty = (entry.name.chars().count().min(30) as i32) * 2;
    best + frecency + icon_bonus - length_penalty
}

pub fn search_entries_scored(
    entries: &[AppEntry],
    query: &str,
    category: Option<&str>,
    limit: usize,
) -> Vec<(i32, AppEntry)> {
    let mut scored: Vec<(i32, &AppEntry)> = entries
        .iter()
        .filter(|e| match category {
            Some("social") => matches!(e.category, AppCategory::Social),
            Some("media") => matches!(e.category, AppCategory::Media),
            Some("game") => matches!(e.category, AppCategory::Game),
            Some("office") => matches!(e.category, AppCategory::Office),
            Some("tool") => matches!(e.category, AppCategory::Tool),
            Some("system") => matches!(e.category, AppCategory::System),
            Some("action") => matches!(e.category, AppCategory::Action),
            _ => true,
        })
        .filter_map(|e| {
            let s = score_entry(e, query);
            if query.trim().is_empty() || s > 0 {
                Some((s, e))
            } else {
                None
            }
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.last_used.cmp(&a.1.last_used))
            .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
    });

    scored
        .into_iter()
        .take(limit)
        .map(|(s, e)| (s, e.clone()))
        .collect()
}

pub fn search_entries(
    entries: &[AppEntry],
    query: &str,
    category: Option<&str>,
    limit: usize,
) -> Vec<AppEntry> {
    search_entries_scored(entries, query, category, limit)
        .into_iter()
        .map(|(_, e)| e)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str, cat: AppCategory, extra: &[&str]) -> AppEntry {
        let (pf, pi) = to_pinyin_pair(name);
        AppEntry {
            id: name.to_string(),
            name: name.to_string(),
            subtitle: String::new(),
            category: cat,
            launch_kind: "file".to_string(),
            target: name.to_string(),
            icon_data_url: None,
            has_icon: false,
            aliases: build_aliases(name, extra, &[]),
            pinyin_full: pf,
            pinyin_initials: pi,
            use_count: 0,
            last_used: 0,
        }
    }

    #[test]
    fn matches_pinyin_initials() {
        let apps = vec![
            sample("微信", AppCategory::Social, &[]),
            sample("计算器", AppCategory::Tool, &[]),
            sample("Visual Studio Code", AppCategory::Office, &[]),
        ];
        let r1 = search_entries(&apps, "wx", None, 5);
        assert_eq!(r1.first().unwrap().name, "微信");

        let r2 = search_entries(&apps, "jsq", None, 5);
        assert_eq!(r2.first().unwrap().name, "计算器");

        let r3 = search_entries(&apps, "vsc", None, 5);
        assert_eq!(r3.first().unwrap().name, "Visual Studio Code");
    }

    #[test]
    fn matches_builtin_aliases() {
        let apps = vec![
            sample("WeChat", AppCategory::Social, &[]),
            sample("CloudMusic", AppCategory::Media, &[]),
        ];
        assert_eq!(search_entries(&apps, "微信", None, 5)[0].name, "WeChat");
        assert_eq!(search_entries(&apps, "网易云", None, 5)[0].name, "CloudMusic");
    }

    #[test]
    fn matches_homophones_and_fuzzy_pronunciation() {
        let apps = vec![
            sample("微信", AppCategory::Social, &[]),
            sample("网易云音乐", AppCategory::Media, &[]),
            sample("剪映", AppCategory::Media, &[]),
            sample("计算器", AppCategory::Tool, &[]),
        ];
        assert_eq!(search_entries(&apps, "威信", None, 5)[0].name, "微信");
        assert_eq!(search_entries(&apps, "王艺云", None, 5)[0].name, "网易云音乐");
        assert_eq!(search_entries(&apps, "建议", None, 5)[0].name, "剪映");
    }

    #[test]
    fn matches_subtitle_phonetic_misrecognition() {
        let apps = vec![
            sample("明日方舟", AppCategory::Game, &[]),
            sample("明日方舟：终末地", AppCategory::Game, &[]),
            sample("崩坏：星穹铁道", AppCategory::Game, &[]),
            sample("原神", AppCategory::Game, &[]),
            sample("计算器", AppCategory::Tool, &[]),
            sample("微信", AppCategory::Social, &[]),
            sample("记事本", AppCategory::Office, &[]),
        ];

        let r_endfield = search_entries_scored(&apps, "周末地", None, 5);
        assert_eq!(r_endfield[0].1.name, "明日方舟：终末地");
        if r_endfield.len() >= 2 {
            assert!(r_endfield[0].0 - r_endfield[1].0 > 160);
        }

        let r_exact_sub = search_entries_scored(&apps, "终末地", None, 5);
        assert_eq!(r_exact_sub[0].1.name, "明日方舟：终末地");

        assert_eq!(
            search_entries(&apps, "星穷铁道", None, 5)[0].name,
            "崩坏：星穹铁道"
        );
        assert_eq!(search_entries(&apps, "元神", None, 5)[0].name, "原神");

        let unrelated = vec![
            sample("计算器", AppCategory::Tool, &[]),
            sample("微信", AppCategory::Social, &[]),
            sample("记事本", AppCategory::Office, &[]),
        ];
        assert!(search_entries(&unrelated, "周末地", None, 5).is_empty());
    }

    #[test]
    fn auto_classifies_common_apps() {
        use crate::platform::scanner::classify_app;
        assert_eq!(
            classify_app("微信", "WeChat.exe", AppCategory::Tool),
            AppCategory::Social
        );
        assert_eq!(
            classify_app("QQ音乐", "QQMusic.exe", AppCategory::Tool),
            AppCategory::Media
        );
        assert_eq!(
            classify_app("明日方舟：终末地", "Endfield.lnk", AppCategory::Tool),
            AppCategory::Game
        );
        assert_eq!(
            classify_app("Microsoft Edge", "msedge.exe", AppCategory::Tool),
            AppCategory::Office
        );
    }
}
