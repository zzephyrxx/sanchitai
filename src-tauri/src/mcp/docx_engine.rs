//! 纯 Rust 零重型依赖文档引擎：
//! 1. GB/T 9704-2012 标准党支部公文 Word (.docx) 生成器（严格对齐 src/utils/official-docx.ts）
//! 2. .docx 与 .pdf 纯文本安全提取器（仅提取文本，绝不传回扫描图片二进制）

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::collections::HashMap;
use std::io::{Read, Write};

const MM_TO_TWIPS: f64 = 56.692913;
const PAGE_A4_W: u32 = 11906; // 210mm
const PAGE_A4_H: u32 = 16838; // 297mm
const MARGIN_TOP: u32 = 2098; // 37mm
const MARGIN_BOTTOM: u32 = 1984; // 35mm
const MARGIN_LEFT: u32 = 1587; // 28mm
const MARGIN_RIGHT: u32 = 1474; // 26mm
const MARGIN_FOOTER: u32 = 1587; // 28mm

const LINE_28PT: u32 = 560;
const INDENT_2CHARS: u32 = 640;
const INDENT_1CHAR: u32 = 320;

const SIZE_2HAO: u32 = 44; // 22pt
const SIZE_3HAO: u32 = 32; // 16pt
const SIZE_4HAO: u32 = 28; // 14pt

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn strip_inline_md(s: &str) -> String {
    let mut out = s.replace("**", "").replace('`', "");
    if let Some(stripped) = out.strip_prefix("### ") {
        out = stripped.to_string();
    } else if let Some(stripped) = out.strip_prefix("## ") {
        out = stripped.to_string();
    } else if let Some(stripped) = out.strip_prefix("# ") {
        out = stripped.to_string();
    }
    out
}

fn is_date_line(line: &str) -> bool {
    let t = line.trim();
    if t.starts_with("日期:") || t.starts_with("日期：") {
        return true;
    }
    t.contains('年') && t.contains('月') && t.ends_with('日') && t.chars().count() <= 24
}

fn is_signature_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.chars().count() > 36 {
        return false;
    }
    if t.ends_with('。') || t.ends_with('！') || t.ends_with('？') || t.ends_with('；') {
        return false;
    }
    t.contains("党支部")
        || t.contains("支部委员会")
        || t.contains("党总支")
        || t.contains("委员会")
        || t.contains("签字")
        || t.contains("签章")
        || t.chars().count() <= 20
}

fn starts_with_cn_h1(line: &str) -> bool {
    let mut chars = line.chars().peekable();
    let mut saw_cn = false;
    while let Some(&c) = chars.peek() {
        if "一二三四五六七八九十百".contains(c) {
            saw_cn = true;
            chars.next();
        } else {
            break;
        }
    }
    saw_cn && matches!(chars.next(), Some('、' | '.' | '．'))
}

fn starts_with_cn_h2(line: &str) -> bool {
    let mut chars = line.chars();
    if !matches!(chars.next(), Some('（' | '(')) {
        return false;
    }
    let mut saw_cn = false;
    for c in chars {
        if "一二三四五六七八九十百".contains(c) {
            saw_cn = true;
        } else {
            return saw_cn && matches!(c, '）' | ')');
        }
    }
    false
}

fn starts_with_num_h3(line: &str) -> bool {
    let mut chars = line.chars().peekable();
    let mut saw_d = false;
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            saw_d = true;
            chars.next();
        } else {
            break;
        }
    }
    saw_d && matches!(chars.next(), Some('.' | '．' | '、'))
}

#[allow(clippy::too_many_arguments)]
fn build_paragraph_xml(
    text: &str,
    font: &str,
    size_half_pt: u32,
    bold: bool,
    align: &str,
    first_line_indent: Option<u32>,
    right_indent: Option<u32>,
    before_twips: u32,
    after_twips: u32,
) -> String {
    let mut ppr = format!(
        r#"<w:pPr><w:jc w:val="{align}"/><w:spacing w:before="{before_twips}" w:after="{after_twips}" w:line="{LINE_28PT}" w:lineRule="exact"/>"#
    );
    if first_line_indent.is_some() || right_indent.is_some() {
        ppr.push_str("<w:ind");
        if let Some(fl) = first_line_indent {
            ppr.push_str(&format!(r#" w:firstLine="{fl}""#));
        }
        if let Some(ri) = right_indent {
            ppr.push_str(&format!(r#" w:right="{ri}""#));
        }
        ppr.push_str("/>");
    }
    ppr.push_str("</w:pPr>");

    let bold_xml = if bold { "<w:b/><w:bCs/>" } else { "" };
    let rpr = format!(
        r#"<w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="{font}" w:cs="Times New Roman"/>{bold_xml}<w:sz w:val="{size_half_pt}"/><w:szCs w:val="{size_half_pt}"/></w:rPr>"#
    );

    format!(
        r#"<w:p>{ppr}<w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

/// 生成符合 GB/T 9704-2012 标准的 .docx 字节流
pub fn build_official_docx_bytes(title: &str, raw_body: &str) -> Result<Vec<u8>, String> {
    let _ = MM_TO_TWIPS;
    let normalized = raw_body.replace("\r\n", "\n");
    let lines: Vec<String> = normalized.lines().map(|l| l.trim().to_string()).collect();

    // 定位末尾日期与落款
    let mut last_non_empty = lines.len();
    while last_non_empty > 0 && lines[last_non_empty - 1].is_empty() {
        last_non_empty -= 1;
    }

    let mut date_idx: Option<usize> = None;
    let mut sign_idx: Option<usize> = None;
    if last_non_empty > 0 && is_date_line(&lines[last_non_empty - 1]) {
        let d_i = last_non_empty - 1;
        date_idx = Some(d_i);
        let mut p = d_i;
        while p > 0 && lines[p - 1].is_empty() {
            p -= 1;
        }
        if p > 0 && is_signature_line(&lines[p - 1]) {
            sign_idx = Some(p - 1);
        }
    }

    let mut body_xml = String::new();
    let mut title_emitted = false;
    let fallback_title = title.trim();

    for (idx, raw_line) in lines.iter().enumerate() {
        if raw_line.is_empty() {
            continue;
        }
        if raw_line.chars().all(|c| c == '-' || c == '*') && raw_line.len() >= 3 {
            continue;
        }
        let clean = strip_inline_md(raw_line);
        if clean.is_empty() {
            continue;
        }

        let is_explicit_title_line = raw_line.starts_with("# ")
            || (!fallback_title.is_empty() && clean == fallback_title)
            || (fallback_title.is_empty()
                && idx == 0
                && clean.chars().count() <= 40
                && !clean.ends_with('。')
                && !clean.ends_with('：')
                && !clean.ends_with(':'));

        if !title_emitted && is_explicit_title_line {
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "方正小标宋简体",
                SIZE_2HAO,
                false,
                "center",
                None,
                None,
                0,
                LINE_28PT,
            ));
            title_emitted = true;
            continue;
        }

        if !title_emitted && !fallback_title.is_empty() {
            body_xml.push_str(&build_paragraph_xml(
                fallback_title,
                "方正小标宋简体",
                SIZE_2HAO,
                false,
                "center",
                None,
                None,
                0,
                LINE_28PT,
            ));
            title_emitted = true;
        }

        if Some(idx) == sign_idx {
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "仿宋_GB2312",
                SIZE_3HAO,
                false,
                "right",
                None,
                Some(INDENT_2CHARS),
                LINE_28PT * 2,
                0,
            ));
        } else if Some(idx) == date_idx {
            let before = if sign_idx.is_some() { 0 } else { LINE_28PT * 2 };
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "仿宋_GB2312",
                SIZE_3HAO,
                false,
                "right",
                None,
                Some(INDENT_2CHARS),
                before,
                0,
            ));
        } else if clean.starts_with("附件：") || clean.starts_with("附件:") {
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "仿宋_GB2312",
                SIZE_3HAO,
                false,
                "both",
                Some(INDENT_2CHARS),
                None,
                LINE_28PT,
                0,
            ));
        } else if (clean.ends_with('：') || clean.ends_with(':')) && clean.chars().count() <= 24 && idx <= 3 {
            // 主送机关：顶格无缩进
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "仿宋_GB2312",
                SIZE_3HAO,
                false,
                "left",
                None,
                None,
                0,
                0,
            ));
        } else if starts_with_cn_h1(&clean) {
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "黑体",
                SIZE_3HAO,
                false,
                "both",
                Some(INDENT_2CHARS),
                None,
                0,
                0,
            ));
        } else if starts_with_cn_h2(&clean) {
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "楷体_GB2312",
                SIZE_3HAO,
                false,
                "both",
                Some(INDENT_2CHARS),
                None,
                0,
                0,
            ));
        } else if starts_with_num_h3(&clean) {
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "仿宋_GB2312",
                SIZE_3HAO,
                true,
                "both",
                Some(INDENT_2CHARS),
                None,
                0,
                0,
            ));
        } else {
            // 含四级标题（如（1））与正文，均按 GB/T 9704 仿宋_GB2312 三号首行缩进 2 字符
            body_xml.push_str(&build_paragraph_xml(
                &clean,
                "仿宋_GB2312",
                SIZE_3HAO,
                false,
                "both",
                Some(INDENT_2CHARS),
                None,
                0,
                0,
            ));
        }
    }

    if !title_emitted && !fallback_title.is_empty() {
        body_xml.push_str(&build_paragraph_xml(
            fallback_title,
            "方正小标宋简体",
            SIZE_2HAO,
            false,
            "center",
            None,
            None,
            0,
            LINE_28PT,
        ));
    }

    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:body>
    {body_xml}
    <w:sectPr>
      <w:footerReference w:type="default" r:id="rId1"/>
      <w:footerReference w:type="even" r:id="rId2"/>
      <w:pgSz w:w="{PAGE_A4_W}" w:h="{PAGE_A4_H}"/>
      <w:pgMar w:top="{MARGIN_TOP}" w:right="{MARGIN_RIGHT}" w:bottom="{MARGIN_BOTTOM}" w:left="{MARGIN_LEFT}" w:header="851" w:footer="{MARGIN_FOOTER}" w:gutter="0"/>
    </w:sectPr>
  </w:body>
</w:document>"#
    );

    let footer_odd = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p>
    <w:pPr><w:jc w:val="right"/><w:ind w:right="{INDENT_1CHAR}"/></w:pPr>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:t xml:space="preserve">— </w:t></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:fldChar w:fldCharType="end"/></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:t xml:space="preserve"> —</w:t></w:r>
  </w:p>
</w:ftr>"#
    );

    let footer_even = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p>
    <w:pPr><w:jc w:val="left"/><w:ind w:left="{INDENT_1CHAR}"/></w:pPr>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:t xml:space="preserve">— </w:t></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:fldChar w:fldCharType="end"/></w:r>
    <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="宋体"/><w:sz w:val="{SIZE_4HAO}"/><w:szCs w:val="{SIZE_4HAO}"/></w:rPr><w:t xml:space="preserve"> —</w:t></w:r>
  </w:p>
</w:ftr>"#
    );

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>
  <Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
  <Override PartName="/word/footer2.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer2.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
  <Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>
</Relationships>"#;

    let styles_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults>
    <w:rPrDefault>
      <w:rPr>
        <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="仿宋_GB2312" w:cs="Times New Roman"/>
        <w:sz w:val="32"/>
        <w:szCs w:val="32"/>
      </w:rPr>
    </w:rPrDefault>
  </w:docDefaults>
</w:styles>"#;

    let settings_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:evenAndOddHeaders/>
</w:settings>"#;

    build_zip(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/document.xml", document_xml.as_bytes()),
        ("word/styles.xml", styles_xml.as_bytes()),
        ("word/settings.xml", settings_xml.as_bytes()),
        ("word/footer1.xml", footer_odd.as_bytes()),
        ("word/footer2.xml", footer_even.as_bytes()),
    ])
}

/// 纯 Rust ZIP 打包器（使用 Deflate + CRC32）
pub fn build_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    struct CdRecord {
        name: Vec<u8>,
        crc: u32,
        comp_size: u32,
        uncomp_size: u32,
        offset: u32,
    }

    let mut out = Vec::new();
    let mut records = Vec::with_capacity(entries.len());

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32fast::hash(data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).map_err(|e| e.to_string())?;
        let compressed = encoder.finish().map_err(|e| e.to_string())?;

        let offset = out.len() as u32;
        let comp_size = compressed.len() as u32;
        let uncomp_size = data.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&8u16.to_le_bytes()); // Deflate
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&uncomp_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        records.push(CdRecord {
            name: name_bytes.to_vec(),
            crc,
            comp_size,
            uncomp_size,
            offset,
        });
    }

    let cd_offset = out.len() as u32;
    for r in &records {
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&r.crc.to_le_bytes());
        out.extend_from_slice(&r.comp_size.to_le_bytes());
        out.extend_from_slice(&r.uncomp_size.to_le_bytes());
        out.extend_from_slice(&(r.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        out.extend_from_slice(&0u32.to_le_bytes()); // external attr
        out.extend_from_slice(&r.offset.to_le_bytes());
        out.extend_from_slice(&r.name);
    }
    let cd_size = (out.len() as u32).saturating_sub(cd_offset);

    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let slice = bytes.get(off..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let slice = bytes.get(off..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// 纯 Rust ZIP 解压读取指定成员（支持 Stored=0 与 Deflate=8，防止 Zip Bomb 限 16 MB）
pub fn read_zip_entry(zip_bytes: &[u8], target_name: &str) -> Result<Option<Vec<u8>>, String> {
    const MAX_UNCOMP: usize = 16 * 1024 * 1024;
    if zip_bytes.len() < 22 {
        return Err("无效的 ZIP/DOCX 文件".to_string());
    }
    let search_start = zip_bytes.len().saturating_sub(65557);
    let mut eocd_pos = None;
    for pos in (search_start..=zip_bytes.len() - 22).rev() {
        if read_u32_le(zip_bytes, pos) == Some(0x0605_4b50) {
            eocd_pos = Some(pos);
            break;
        }
    }
    let eocd = eocd_pos.ok_or_else(|| "未找到 ZIP 结束目录记录".to_string())?;
    let total_entries = read_u16_le(zip_bytes, eocd + 10).unwrap_or(0) as usize;
    let cd_offset = read_u32_le(zip_bytes, eocd + 16).unwrap_or(0) as usize;

    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if read_u32_le(zip_bytes, cursor) != Some(0x0201_4b50) {
            break;
        }
        let method = read_u16_le(zip_bytes, cursor.checked_add(10).ok_or("ZIP 偏移溢出")?).unwrap_or(0);
        let comp_size = read_u32_le(zip_bytes, cursor.checked_add(20).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
        let uncomp_size = read_u32_le(zip_bytes, cursor.checked_add(24).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
        let name_len = read_u16_le(zip_bytes, cursor.checked_add(28).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
        let extra_len = read_u16_le(zip_bytes, cursor.checked_add(30).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
        let comment_len = read_u16_le(zip_bytes, cursor.checked_add(32).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
        let local_off = read_u32_le(zip_bytes, cursor.checked_add(42).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;

        let name_start = cursor.checked_add(46).ok_or("ZIP 目录损坏")?;
        let name_end = name_start.checked_add(name_len).ok_or("ZIP 目录损坏")?;
        let name_slice = zip_bytes
            .get(name_start..name_end)
            .ok_or_else(|| "ZIP 目录损坏".to_string())?;
        let name = String::from_utf8_lossy(name_slice);
        cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or("ZIP 目录偏移溢出")?;

        if name == target_name {
            if uncomp_size > MAX_UNCOMP {
                return Err("文档解压体积超过 16 MB 安全上限".to_string());
            }
            if read_u32_le(zip_bytes, local_off) != Some(0x0403_4b50) {
                return Err("ZIP 本地文件头损坏".to_string());
            }
            let l_name_len = read_u16_le(zip_bytes, local_off.checked_add(26).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
            let l_extra_len = read_u16_le(zip_bytes, local_off.checked_add(28).ok_or("ZIP 偏移溢出")?).unwrap_or(0) as usize;
            let data_start = local_off
                .checked_add(30)
                .and_then(|v| v.checked_add(l_name_len))
                .and_then(|v| v.checked_add(l_extra_len))
                .ok_or("ZIP 本地头偏移溢出")?;
            let data_end = data_start.checked_add(comp_size).ok_or("ZIP 数据长度溢出")?;
            let comp_slice = zip_bytes
                .get(data_start..data_end)
                .ok_or_else(|| "ZIP 数据截断".to_string())?;

            return match method {
                0 => Ok(Some(comp_slice.to_vec())),
                8 => {
                    let mut dec = DeflateDecoder::new(comp_slice).take((MAX_UNCOMP + 1) as u64);
                    let mut buf = Vec::new();
                    dec.read_to_end(&mut buf).map_err(|e| format!("DOCX 解压失败: {e}"))?;
                    if buf.len() > MAX_UNCOMP {
                        return Err("文档解压体积超过安全上限".to_string());
                    }
                    Ok(Some(buf))
                }
                other => Err(format!("不支持的 ZIP 压缩方式: {other}")),
            };
        }
    }
    Ok(None)
}

fn unescape_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// 从 .docx 文件中提取结构化纯文本段落
pub fn extract_docx_text(docx_bytes: &[u8]) -> Result<String, String> {
    let xml_bytes = read_zip_entry(docx_bytes, "word/document.xml")?
        .ok_or_else(|| "未在 .docx 中找到 word/document.xml".to_string())?;
    let xml = String::from_utf8_lossy(&xml_bytes);

    let mut paragraphs: Vec<String> = Vec::new();
    let mut cur_para = String::new();
    let mut in_t = false;
    let mut i = 0usize;
    let bytes = xml.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(end_rel) = bytes[i..].iter().position(|&b| b == b'>') else {
                break;
            };
            let tag = &xml[i + 1..i + end_rel];
            let tag_trimmed = tag.trim();
            let self_closing = tag_trimmed.ends_with('/');
            let tag_name = tag_trimmed
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if tag_trimmed.starts_with('/') {
                let close_name = tag_trimmed
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if close_name == "w:t" {
                    in_t = false;
                } else if close_name == "w:p" || close_name == "w:tr" {
                    let line = unescape_xml_entities(&cur_para);
                    if !line.trim().is_empty() {
                        paragraphs.push(line);
                    }
                    cur_para.clear();
                }
            } else if tag_name == "w:t" && !self_closing {
                in_t = true;
            } else if tag_name == "w:tab" {
                cur_para.push('\t');
            } else if tag_name == "w:br" {
                cur_para.push('\n');
            }
            i += end_rel + 1;
        } else {
            let next_lt = bytes[i..].iter().position(|&b| b == b'<').unwrap_or(bytes.len() - i);
            if in_t {
                cur_para.push_str(&xml[i..i + next_lt]);
            }
            i += next_lt;
        }
    }
    if !cur_para.trim().is_empty() {
        paragraphs.push(unescape_xml_entities(&cur_para));
    }
    Ok(paragraphs.join("\n"))
}

/// 纯 Rust PDF 文本提取器（支持 FlateDecode 解压、ToUnicode CMap 中文映射与 Tj/TJ 文本操作符；
/// 对纯扫描图片 PDF 明确返回空文本提示，不传输图片二进制）
pub fn extract_pdf_text(pdf_bytes: &[u8]) -> Result<String, String> {
    if !pdf_bytes.starts_with(b"%PDF-") {
        return Err("不是有效的 PDF 文件头".to_string());
    }
    const MAX_TOTAL_PDF_STREAM_BYTES: usize = 16 * 1024 * 1024;
    let mut streams: Vec<Vec<u8>> = Vec::new();
    let mut total_stream_bytes = 0usize;
    let mut pos = 0usize;
    while let Some(rel) = find_subslice(&pdf_bytes[pos..], b"stream") {
        let s_idx = pos + rel;
        let dict_start = s_idx.saturating_sub(512);
        let dict_hint = String::from_utf8_lossy(&pdf_bytes[dict_start..s_idx]);
        let mut data_start = s_idx + 6;
        if pdf_bytes.get(data_start) == Some(&b'\r') {
            data_start += 1;
        }
        if pdf_bytes.get(data_start) == Some(&b'\n') {
            data_start += 1;
        }
        let Some(end_rel) = find_subslice(&pdf_bytes[data_start..], b"endstream") else {
            break;
        };
        let raw_stream = &pdf_bytes[data_start..data_start + end_rel];
        let trimmed = raw_stream.strip_suffix(b"\r\n").or_else(|| raw_stream.strip_suffix(b"\n")).unwrap_or(raw_stream);
        let remaining_budget = MAX_TOTAL_PDF_STREAM_BYTES.saturating_sub(total_stream_bytes);
        if remaining_budget == 0 {
            break;
        }
        if dict_hint.contains("/FlateDecode") {
            let cap = remaining_budget.min(4 * 1024 * 1024) as u64;
            let mut dec = flate2::read::ZlibDecoder::new(trimmed).take(cap);
            let mut out = Vec::new();
            if dec.read_to_end(&mut out).is_ok() && !out.is_empty() {
                total_stream_bytes = total_stream_bytes.saturating_add(out.len());
                streams.push(out);
            }
        } else if !dict_hint.contains("/Image") && !dict_hint.contains("/DCTDecode") {
            let slice = &trimmed[..trimmed.len().min(remaining_budget)];
            total_stream_bytes = total_stream_bytes.saturating_add(slice.len());
            streams.push(slice.to_vec());
        }
        pos = data_start + end_rel + 9;
    }

    // 第一遍：收集 ToUnicode CMap（支撑中文 CJK 字符映射）
    let mut cmap: HashMap<u32, String> = HashMap::new();
    for s in &streams {
        let txt = String::from_utf8_lossy(s);
        if txt.contains("beginbfchar") || txt.contains("beginbfrange") {
            parse_tounicode_cmap(&txt, &mut cmap);
        }
    }

    // 第二遍：从内容流提取 BT ... ET 中的 Tj / TJ / ' 文本（直接操作字节切片，彻底杜绝 UTF-8 边界 panic）
    let mut extracted_lines: Vec<String> = Vec::new();
    for s in &streams {
        if find_subslice(s, b"Tj").is_none() && find_subslice(s, b"TJ").is_none() {
            continue;
        }
        let chunk = extract_pdf_content_stream_text(s, &cmap);
        if !chunk.trim().is_empty() {
            extracted_lines.push(chunk);
        }
    }

    Ok(extracted_lines.join("\n"))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn decode_hex_unicode(hex: &str) -> String {
    let clean: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.len() < 2 {
        return String::new();
    }
    let bytes: Vec<u8> = (0..clean.len() / 2)
        .filter_map(|i| u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16).ok())
        .collect();
    if bytes.len() >= 2 && bytes.len().is_multiple_of(2) {
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn parse_tounicode_cmap(cmap_text: &str, out: &mut HashMap<u32, String>) {
    let mut in_bfchar = false;
    let mut in_bfrange = false;
    for raw_line in cmap_text.lines() {
        let line = raw_line.trim();
        if line.ends_with("beginbfchar") {
            in_bfchar = true;
            continue;
        }
        if line == "endbfchar" {
            in_bfchar = false;
            continue;
        }
        if line.ends_with("beginbfrange") {
            in_bfrange = true;
            continue;
        }
        if line == "endbfrange" {
            in_bfrange = false;
            continue;
        }
        if in_bfchar {
            let tokens = extract_angle_tokens(line);
            if tokens.len() >= 2 {
                if let Ok(code) = u32::from_str_radix(&tokens[0], 16) {
                    out.insert(code, decode_hex_unicode(&tokens[1]));
                }
            }
        } else if in_bfrange {
            let tokens = extract_angle_tokens(line);
            if tokens.len() >= 3 {
                if let (Ok(start), Ok(end), Ok(dst_base)) = (
                    u32::from_str_radix(&tokens[0], 16),
                    u32::from_str_radix(&tokens[1], 16),
                    u32::from_str_radix(&tokens[2], 16),
                ) {
                    let span = end.saturating_sub(start).min(4096);
                    for delta in 0..=span {
                        let (Some(code), Some(dst_cp)) = (start.checked_add(delta), dst_base.checked_add(delta)) else {
                            break;
                        };
                        if let Some(ch) = char::from_u32(dst_cp) {
                            out.insert(code, ch.to_string());
                        }
                    }
                }
            }
        }
    }
}

fn extract_angle_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut inside = false;
    for ch in line.chars() {
        if ch == '<' {
            inside = true;
            cur.clear();
        } else if ch == '>' && inside {
            inside = false;
            out.push(cur.clone());
        } else if inside {
            cur.push(ch);
        }
    }
    out
}

fn decode_pdf_hex_string(hex: &str, cmap: &HashMap<u32, String>) -> String {
    let clean: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.is_empty() {
        return String::new();
    }
    if !cmap.is_empty() && clean.len().is_multiple_of(4) {
        let mut out = String::new();
        let mut matched = false;
        for i in 0..(clean.len() / 4) {
            if let Ok(code) = u32::from_str_radix(&clean[i * 4..i * 4 + 4], 16) {
                if let Some(mapped) = cmap.get(&code) {
                    out.push_str(mapped);
                    matched = true;
                }
            }
        }
        if matched {
            return out;
        }
    }
    if !cmap.is_empty() && clean.len().is_multiple_of(2) {
        let mut out = String::new();
        let mut matched = false;
        for i in 0..(clean.len() / 2) {
            if let Ok(code) = u32::from_str_radix(&clean[i * 2..i * 2 + 2], 16) {
                if let Some(mapped) = cmap.get(&code) {
                    out.push_str(mapped);
                    matched = true;
                }
            }
        }
        if matched {
            return out;
        }
    }
    decode_hex_unicode(&clean)
}

fn decode_pdf_literal(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('(') => out.push('('),
                Some(')') => out.push(')'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn trim_ascii_start_bytes(mut slice: &[u8]) -> &[u8] {
    while let Some(&first) = slice.first() {
        if first.is_ascii_whitespace() {
            slice = &slice[1..];
        } else {
            break;
        }
    }
    slice
}

fn is_pdf_text_tail(tail: &[u8], allow_quote: bool) -> bool {
    tail.starts_with(b"Tj")
        || tail.starts_with(b"'")
        || (allow_quote && tail.starts_with(b"\""))
        || tail.starts_with(b"]")
        || tail.starts_with(b"-")
        || tail.first().is_some_and(|b| b.is_ascii_digit())
}

fn extract_pdf_content_stream_text(bytes: &[u8], cmap: &HashMap<u32, String>) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            let mut depth = 1usize;
            i += 1;
            let start = i;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'\\' {
                    i = i.saturating_add(2).min(bytes.len());
                    continue;
                }
                if bytes[i] == b'(' {
                    depth += 1;
                } else if bytes[i] == b')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                i += 1;
            }
            let end = i.min(bytes.len());
            let literal = String::from_utf8_lossy(&bytes[start..end]);
            if i < bytes.len() {
                i += 1;
            }
            let tail = trim_ascii_start_bytes(&bytes[i.min(bytes.len())..]);
            if is_pdf_text_tail(tail, true) {
                out.push_str(&decode_pdf_literal(&literal));
            }
        } else if bytes[i] == b'<' && bytes.get(i + 1) != Some(&b'<') {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            let end = i.min(bytes.len());
            let hex = String::from_utf8_lossy(&bytes[start..end]);
            if i < bytes.len() {
                i += 1;
            }
            let tail = trim_ascii_start_bytes(&bytes[i.min(bytes.len())..]);
            if is_pdf_text_tail(tail, false) {
                out.push_str(&decode_pdf_hex_string(&hex, cmap));
            }
        } else if bytes[i..].starts_with(b"T*") || bytes[i..].starts_with(b"ET") {
            if !out.ends_with('\n') && !out.is_empty() {
                out.push('\n');
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_docx_generates_and_extracts_chinese_text() {
        let body = "关于召开支部党员大会的通知\n\n全体党员：\n一、会议时间\n2026年12月20日 14:00\n（一）主要议程\n1. 学习党的最新理论\n2. 讨论预备党员转正事宜\n\n特此通知。\n\n智感硕博党支部\n2026年12月18日";
        let bytes = build_official_docx_bytes("关于召开支部党员大会的通知", body).unwrap();
        assert!(bytes.starts_with(b"PK\x03\x04"));

        let extracted = extract_docx_text(&bytes).unwrap();
        assert!(extracted.contains("关于召开支部党员大会的通知"));
        assert!(extracted.contains("一、会议时间"));
        assert!(extracted.contains("智感硕博党支部"));
        assert!(extracted.contains("2026年12月18日"));

        // 当正文以主送机关「全体党员：」开头时，仍应正确渲染独立标题
        let salutation_body = "全体党员：\n一、会议安排\n按时参会。\n\n智感硕博党支部\n2026年12月18日";
        let bytes2 = build_official_docx_bytes("关于12月主题党日的通知", salutation_body).unwrap();
        let extracted2 = extract_docx_text(&bytes2).unwrap();
        assert!(extracted2.contains("关于12月主题党日的通知"));
        assert!(extracted2.contains("全体党员："));
    }

    #[test]
    fn pdf_text_extractor_reads_basic_text_stream_and_survives_malformed_bytes() {
        let sample = b"%PDF-1.4\n1 0 obj\n<< /Length 42 >>\nstream\nBT (Hello SanChiTai) Tj T* (Line Two) Tj ET\nendstream\nendobj\n";
        let text = extract_pdf_text(sample).unwrap();
        assert!(text.contains("Hello SanChiTai"));
        assert!(text.contains("Line Two"));

        // 非 ASCII 字节、尾部反斜杠与极限 CMap 码点绝不能 panic
        let nasty = b"%PDF-1.4\nstream\n\xff\xfe\xe4\xb8\xad BT (Safe) Tj (\\\nendstream\nstream\nbeginbfrange\n<0000> <0002> <FFFFFFFE>\nendbfrange\nendstream\n";
        let res = extract_pdf_text(nasty).unwrap();
        assert!(res.contains("Safe"));
    }

    #[test]
    fn docx_extractor_matches_exact_w_t_tags_not_tbl_or_tabs() {
        let xml = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs></w:pPr><w:r><w:instrText>HYPERLINK</w:instrText><w:t>真实正文</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let zip = build_zip(&[("word/document.xml", xml.as_bytes())]).unwrap();
        let text = extract_docx_text(&zip).unwrap();
        assert!(text.contains("真实正文"));
        assert!(!text.contains("HYPERLINK"));
    }
}
