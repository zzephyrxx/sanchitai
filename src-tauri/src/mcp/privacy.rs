use serde_json::{json, Value};

/// 身份证号脱敏（与前端 src/utils/privacy-export.ts 一致）
pub fn mask_id_card(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        let head: String = chars.iter().take(2).collect();
        return format!("{head}****");
    }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}**********{tail}")
}

/// 手机号脱敏（与前端 src/utils/privacy-export.ts 一致）
pub fn mask_phone(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 7 {
        let head: String = chars.iter().take(2).collect();
        return format!("{head}****");
    }
    if chars.len() == 8 {
        let head: String = chars.iter().take(2).collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        return format!("{head}****{tail}");
    }
    let head: String = chars.iter().take(3).collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}****{tail}")
}

fn is_valid_cn_id_card(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.len() != 18 {
        return false;
    }
    if !(b'1'..=b'9').contains(&bytes[0]) {
        return false;
    }
    if !bytes[..17].iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let last = bytes[17];
    if !(last.is_ascii_digit() || last == b'X' || last == b'x') {
        return false;
    }
    let year: u32 = token[6..10].parse().unwrap_or(0);
    let month: u32 = token[10..12].parse().unwrap_or(0);
    let day: u32 = token[12..14].parse().unwrap_or(0);
    (1900..=2099).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn is_valid_cn_phone(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() == 11
        && bytes[0] == b'1'
        && (b'3'..=b'9').contains(&bytes[1])
        && bytes.iter().all(|b| b.is_ascii_digit())
}

/// 尝试在 `chars[i..]` 处匹配带区号/分隔符的中国大陆手机号：
/// 支持 `+86 138-1234-5678`、`+8613812345678`、`86-138 1234 5678`、`138-1234-5678`、`138 1234 5678`
/// 返回 (消耗的字符数, 纯 11 位手机号字符串)
fn try_match_formatted_cn_phone(chars: &[char], i: usize) -> Option<(usize, String)> {
    // 前一个字符不能是 ASCII 数字，避免从长数字串中间截断
    if i > 0 && chars[i - 1].is_ascii_digit() {
        return None;
    }
    let n = chars.len();
    let mut pos = i;
    let mut had_prefix = false;

    // 可选 +86 / 86- / 86 空格 前缀
    if pos < n && chars[pos] == '+' {
        if pos + 2 < n && chars[pos + 1] == '8' && chars[pos + 2] == '6' {
            pos += 3;
            had_prefix = true;
            while pos < n && (chars[pos] == ' ' || chars[pos] == '-') {
                pos += 1;
            }
        } else {
            return None;
        }
    } else if pos + 2 < n
        && chars[pos] == '8'
        && chars[pos + 1] == '6'
        && (chars[pos + 2] == '-' || chars[pos + 2] == ' ')
    {
        pos += 3;
        had_prefix = true;
        while pos < n && (chars[pos] == ' ' || chars[pos] == '-') {
            pos += 1;
        }
    }

    if pos >= n || chars[pos] != '1' {
        return None;
    }

    // 情况 1：前缀后紧跟连续 11 位数字（如 +8613812345678 或 +86 13812345678）
    if had_prefix && pos + 11 <= n && chars[pos..pos + 11].iter().all(|c| c.is_ascii_digit()) {
        let after = pos + 11;
        if after < n && chars[after].is_ascii_digit() {
            return None;
        }
        let digits: String = chars[pos..after].iter().collect();
        if is_valid_cn_phone(&digits) {
            return Some((after - i, digits));
        }
    }

    // 情况 2：3-4-4 分隔格式（138-1234-5678 / 138 1234 5678）
    if pos + 13 <= n {
        let sep1 = chars[pos + 3];
        let sep2 = chars[pos + 8];
        if (sep1 == '-' || sep1 == ' ')
            && sep2 == sep1
            && chars[pos..pos + 3].iter().all(|c| c.is_ascii_digit())
            && chars[pos + 4..pos + 8].iter().all(|c| c.is_ascii_digit())
            && chars[pos + 9..pos + 13].iter().all(|c| c.is_ascii_digit())
        {
            let after = pos + 13;
            if after < n && chars[after].is_ascii_digit() {
                return None;
            }
            let mut digits = String::with_capacity(11);
            digits.extend(&chars[pos..pos + 3]);
            digits.extend(&chars[pos + 4..pos + 8]);
            digits.extend(&chars[pos + 9..pos + 13]);
            if is_valid_cn_phone(&digits) {
                return Some((after - i, digits));
            }
        }
    }

    None
}

/// 扫描文本中的连续 ASCII 数字/身份证尾号段与带分隔符/+86手机号（支持紧贴中文边界如「电话13812345678请查收」）
fn replace_id_and_phone<FId, FPhone>(text: &str, mut on_id: FId, mut on_phone: FPhone) -> String
where
    FId: FnMut(&str) -> String,
    FPhone: FnMut(&str) -> String,
{
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if let Some((consumed, digits)) = try_match_formatted_cn_phone(&chars, i) {
            out.push_str(&on_phone(&digits));
            i += consumed;
            continue;
        }
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            // 处理 17 位数字 + X/x 结尾的身份证号
            if i - start == 17
                && i < chars.len()
                && (chars[i] == 'X' || chars[i] == 'x')
                && !chars.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric())
            {
                i += 1;
            }
            let token: String = chars[start..i].iter().collect();
            if is_valid_cn_id_card(&token) {
                out.push_str(&on_id(&token));
            } else if is_valid_cn_phone(&token) {
                out.push_str(&on_phone(&token));
            } else {
                out.push_str(&token);
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// 清除自由文本中意外夹带的身份证号、手机号、已知成员姓名与学号（用于隐私保护模式）
pub fn scrub_free_text_zero_pii_with_ids(
    text: &str,
    member_names: &[String],
    student_ids: &[String],
) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let mut out = replace_id_and_phone(
        text,
        |_| "[已脱敏证件号]".to_string(),
        |_| "[已脱敏电话]".to_string(),
    );
    let mut sorted_names: Vec<&str> = member_names
        .iter()
        .map(|s| s.trim())
        .filter(|s| s.chars().count() >= 2)
        .collect();
    sorted_names.sort_by_key(|a| std::cmp::Reverse(a.chars().count()));
    for name in sorted_names {
        if out.contains(name) {
            out = out.replace(name, "[已匿名成员]");
        }
    }
    let mut sorted_ids: Vec<&str> = student_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| s.len() >= 6)
        .collect();
    sorted_ids.sort_by_key(|a| std::cmp::Reverse(a.len()));
    for sid in sorted_ids {
        if out.contains(sid) {
            out = out.replace(sid, "[已脱敏学号]");
        }
    }
    out
}

/// 清除自由文本中意外夹带的身份证号与 11 位手机号，以及已知成员姓名（用于默认档严格零个人身份保护）
pub fn scrub_free_text_zero_pii(text: &str, member_names: &[String]) -> String {
    scrub_free_text_zero_pii_with_ids(text, member_names, &[])
}

/// 仅清洗自由文本中的身份证与手机号（用于关闭隐私保护但未放行敏感证件号模式）
pub fn scrub_sensitive_numbers(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    replace_id_and_phone(text, mask_id_card, mask_phone)
}

fn should_scrub_object_key(key: &str) -> bool {
    !key.is_ascii() || key.bytes().filter(|b| b.is_ascii_digit()).count() >= 6
}

fn scrub_json_zero_pii_inner(val: &Value, member_names: &[String], student_ids: &[String]) -> Value {
    match val {
        Value::String(s) => {
            if s.starts_with("data:image/") && s.contains(";base64,") {
                return Value::String(String::new());
            }
            Value::String(scrub_free_text_zero_pii_with_ids(s, member_names, student_ids))
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| scrub_json_zero_pii_inner(v, member_names, student_ids))
                .collect(),
        ),
        Value::Object(map) => {
            let mut next = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if matches!(k.as_str(), "imageDataUrl" | "id_card" | "phone" | "member_id") {
                    continue;
                }
                let next_key = if should_scrub_object_key(k) {
                    scrub_free_text_zero_pii_with_ids(k, member_names, student_ids)
                } else {
                    k.clone()
                };
                next.insert(next_key, scrub_json_zero_pii_inner(v, member_names, student_ids));
            }
            Value::Object(next)
        }
        other => other.clone(),
    }
}

/// 递归清洗 JSON 中所有字符串值与动态中文键（供隐私保护模式零 PII 兜底）
pub fn scrub_json_zero_pii(val: &Value, member_names: &[String]) -> Value {
    scrub_json_zero_pii_inner(val, member_names, &[])
}

/// 递归清洗 JSON（同时清除已知成员姓名与学号，用于 handle_tool_call / read_mcp_resource 中心兜底）
pub fn scrub_json_zero_pii_with_ids(
    val: &Value,
    member_names: &[String],
    student_ids: &[String],
) -> Value {
    scrub_json_zero_pii_inner(val, member_names, student_ids)
}

/// 递归清洗 JSON 中所有字符串里的 18 位身份证号与 11 位/格式化手机号（用于 `!privacy_protection && !allow_sensitive_pii` 中心兜底）
pub fn scrub_json_sensitive_numbers(val: &Value) -> Value {
    match val {
        Value::String(s) => {
            if s.starts_with("data:image/") && s.contains(";base64,") {
                return Value::String(String::new());
            }
            Value::String(scrub_sensitive_numbers(s))
        }
        Value::Array(arr) => Value::Array(arr.iter().map(scrub_json_sensitive_numbers).collect()),
        Value::Object(map) => {
            let mut next = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let next_key = if should_scrub_object_key(k) {
                    scrub_sensitive_numbers(k)
                } else {
                    k.clone()
                };
                let next_val = match (k.as_str(), v) {
                    ("id_card", Value::String(s)) => Value::String(mask_id_card(s)),
                    ("phone", Value::String(s)) => Value::String(mask_phone(s)),
                    _ => scrub_json_sensitive_numbers(v),
                };
                next.insert(next_key, next_val);
            }
            Value::Object(next)
        }
        other => other.clone(),
    }
}

/// 默认档位下对台历事件进行严格零个人身份投影（移除 owner/helper，并脱敏 title/location/kind/note/agenda 中的人名、手机、身份证）
pub fn project_calendar_event_default(ev: &Value, member_names: &[String]) -> Value {
    let title = ev
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| scrub_free_text_zero_pii(s, member_names))
        .unwrap_or_default();
    let location = ev
        .get("location")
        .and_then(|v| v.as_str())
        .map(|s| scrub_free_text_zero_pii(s, member_names))
        .unwrap_or_default();
    let kind = ev
        .get("kind")
        .and_then(|v| v.as_str())
        .map(|s| scrub_free_text_zero_pii(s, member_names))
        .unwrap_or_default();
    let note = ev
        .get("note")
        .and_then(|v| v.as_str())
        .map(|s| scrub_free_text_zero_pii(s, member_names))
        .unwrap_or_default();
    let agenda: Vec<String> = ev
        .get("agenda")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|it| it.as_str())
                .map(|s| scrub_free_text_zero_pii(s, member_names))
                .collect()
        })
        .unwrap_or_default();

    json!({
        "id": ev.get("id").and_then(|v| v.as_str()).unwrap_or(""),
        "title": title,
        "date": ev.get("date").and_then(|v| v.as_str()).unwrap_or(""),
        "start_time": ev.get("start_time").and_then(|v| v.as_str()).unwrap_or(""),
        "end_time": ev.get("end_time").and_then(|v| v.as_str()).unwrap_or(""),
        "location": location,
        "category": ev.get("category").and_then(|v| v.as_str()).unwrap_or(""),
        "kind": kind,
        "status": ev.get("status").and_then(|v| v.as_str()).unwrap_or("计划"),
        "agenda": agenda,
        "monthly_task_id": ev.get("monthly_task_id").and_then(|v| v.as_str()),
        "merged_into": ev.get("merged_into").and_then(|v| v.as_str()),
        "note": note,
        "has_recurrence": ev.get("recurrence").is_some_and(|r| !r.is_null())
    })
}

/// 高级档位下对成员对象进行阶梯脱敏投影
pub fn project_member_advanced(member: &Value, allow_sensitive_pii: bool) -> Value {
    let mut obj = if allow_sensitive_pii {
        member.clone()
    } else {
        scrub_json_sensitive_numbers(member)
    };
    if let Some(map) = obj.as_object_mut() {
        if !allow_sensitive_pii {
            let raw_id = member
                .get("id_card")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let raw_phone = member
                .get("phone")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            map.insert("id_card".to_string(), Value::String(mask_id_card(raw_id)));
            map.insert("phone".to_string(), Value::String(mask_phone(raw_phone)));
            map.insert("pii_masked".to_string(), Value::Bool(true));
        } else {
            map.insert("pii_masked".to_string(), Value::Bool(false));
        }
    }
    obj
}

pub fn extract_member_names(payload: &Value) -> Vec<String> {
    payload
        .get("members")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("name").and_then(|v| v.as_str()))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn extract_member_student_ids(payload: &Value) -> Vec<String> {
    payload
        .get("members")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("student_id").and_then(|v| v.as_str()))
                .map(|s| s.trim().to_string())
                .filter(|s| s.len() >= 6)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_pii_consistently_with_frontend() {
        assert_eq!(mask_id_card("11010120000101123X"), "1101**********123X");
        assert_eq!(mask_phone("13812345678"), "138****5678");
        assert_eq!(mask_phone(""), "");
    }

    #[test]
    fn default_tier_scrubs_chinese_adjacent_phones_ids_and_names() {
        let names = vec!["张三".to_string(), "张三丰".to_string()];
        let cleaned = scrub_free_text_zero_pii(
            "请张三丰联系张三，电话13812345678请核实，证件11010120000101123X号",
            &names,
        );
        assert!(!cleaned.contains("张三"));
        assert!(!cleaned.contains("13812345678"));
        assert!(!cleaned.contains("11010120000101123X"));
        assert!(cleaned.contains("[已匿名成员]"));
        assert!(cleaned.contains("[已脱敏电话]"));
        assert!(cleaned.contains("[已脱敏证件号]"));
    }

    #[test]
    fn advanced_member_projection_respects_sensitive_toggle() {
        let m = json!({
            "id": "M1",
            "name": "林知行",
            "id_card": "310101199908081234",
            "phone": "13900008888",
            "type": "正式党员"
        });
        let masked = project_member_advanced(&m, false);
        assert_eq!(masked["name"], "林知行");
        assert_eq!(masked["id_card"], "3101**********1234");
        assert_eq!(masked["phone"], "139****8888");
        assert_eq!(masked["pii_masked"], true);

        let full = project_member_advanced(&m, true);
        assert_eq!(full["id_card"], "310101199908081234");
        assert_eq!(full["phone"], "13900008888");
        assert_eq!(full["pii_masked"], false);
    }
}
