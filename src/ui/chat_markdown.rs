//! Markdown dos chats, no sabor do Discord: a traducao de `lib/markdown.ts` (parser) e de
//! `components/Markdown.tsx` (desenho) do site. Usado no chat da sala, dos grupos e nas
//! mensagens diretas.
//!
//! Blocos: ```codigo```, "> citacao", ">>> citacao ate o fim", "# / ## / ###", "-# subtexto",
//! "- item" / "1. item". Em linha: **negrito**, *italico* e _italico_, __sublinhado__,
//! ~~riscado~~, ||spoiler||, `codigo`, [rotulo](https://link) e a barra invertida.
//!
//! Links, os tokens `<@id>` / `<#id>` e os emojis personalizados sao "protegidos": nada dentro
//! deles vira formatacao. Sem regex: tudo a mao, sem alocar fora do texto da mensagem.

use egui::text::{LayoutJob, LayoutSection, TextFormat};
use egui::{pos2, vec2, Align, Color32, CursorIcon, FontFamily, FontId, Galley, Pos2, Rect, Rounding, Sense, Stroke, TextureId};
use std::collections::HashMap;
use std::sync::Arc;

// ─── Arvore ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Styled(Kind, Vec<Inline>),
    Code(String),
    Link(String, Vec<Inline>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Subtext(Vec<Inline>),
    Quote(Vec<Block>),
    List { ordered: bool, start: u64, items: Vec<Vec<Inline>> },
    Code(String),
}

// ─── Blocos ──────────────────────────────────────────────────────────────

fn is_lang_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '#' | '.' | '-')
}

/// ``` e uma linguagem opcional (uma palavra, so quando vem um "\n" depois) ate o proximo ```.
pub fn parse_markdown(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut last = 0usize;
    let mut search = 0usize;
    while let Some(s) = text[search..].find("```").map(|k| k + search) {
        let after = s + 3;
        let rest = &text[after..];
        let lang_len = rest.chars().take_while(|c| is_lang_char(*c)).take(21).map(char::len_utf8).sum::<usize>();
        let body_start = if (1..=20).contains(&lang_len) && rest[lang_len..].starts_with('\n') { after + lang_len + 1 } else { after };
        let Some(end) = text[body_start..].find("```").map(|k| k + body_start) else {
            break;
        };
        let body = &text[body_start..end];
        search = end + 3;
        // Um bloco vazio ("``````") nao e codigo: sao seis crases.
        if body.trim().is_empty() {
            continue;
        }
        let before = &text[last..s];
        blocks.extend(parse_lines(before.strip_suffix('\n').unwrap_or(before), true));
        let b = body.strip_prefix('\n').unwrap_or(body);
        blocks.push(Block::Code(b.strip_suffix('\n').unwrap_or(b).to_string()));
        last = end + 3;
    }
    let tail = &text[last..];
    blocks.extend(parse_lines(tail.strip_prefix('\n').unwrap_or(tail), true));
    blocks
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let n = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=3).contains(&n) {
        return None;
    }
    let rest = line[n..].strip_prefix(' ')?;
    (!rest.is_empty()).then_some((n as u8, rest))
}

fn quote_line(line: &str) -> Option<&str> {
    let r = line.strip_prefix('>')?;
    Some(r.strip_prefix(' ').unwrap_or(r))
}

/// `^\s*(?:([-*])|(\d{1,9})\.) (.+)$` -> (ordenada, numero, texto)
fn list_item(line: &str) -> Option<(bool, u64, &str)> {
    let t = line.trim_start();
    if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return (!r.is_empty()).then_some((false, 1, r));
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=9).contains(&digits) {
        return None;
    }
    let r = t[digits..].strip_prefix(". ")?;
    (!r.is_empty()).then(|| (true, t[..digits].parse().unwrap_or(1), r))
}

/// As linhas entre os blocos de codigo. Citacoes nao se aninham (`quotes` falso dentro de uma).
fn parse_lines(text: &str, quotes: bool) -> Vec<Block> {
    if text.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut blocks = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    fn flush(para: &mut Vec<&str>, blocks: &mut Vec<Block>) {
        if !para.is_empty() {
            blocks.push(Block::Paragraph(parse_inline(&para.join("\n"))));
            para.clear();
        }
    }
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if quotes && (line == ">>>" || line.starts_with(">>> ")) {
            flush(&mut para, &mut blocks);
            let mut rest = vec![line.get(4..).unwrap_or("")];
            rest.extend_from_slice(&lines[i + 1..]);
            blocks.push(Block::Quote(parse_lines(&rest.join("\n"), false)));
            return blocks;
        }
        if quotes && quote_line(line).is_some() {
            flush(&mut para, &mut blocks);
            let mut quoted = Vec::new();
            while i < lines.len() && !lines[i].starts_with(">>>") {
                match quote_line(lines[i]) {
                    Some(q) => quoted.push(q),
                    None => break,
                }
                i += 1;
            }
            blocks.push(Block::Quote(parse_lines(&quoted.join("\n"), false)));
            continue;
        }
        if let Some((level, rest)) = heading(line) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(level, parse_inline(rest)));
            i += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("-# ").filter(|r| !r.is_empty()) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Subtext(parse_inline(rest)));
            i += 1;
            continue;
        }
        if let Some((ordered, start, _)) = list_item(line) {
            flush(&mut para, &mut blocks);
            let mut items = Vec::new();
            while i < lines.len() {
                match list_item(lines[i]) {
                    Some((o, _, t)) if o == ordered => items.push(parse_inline(t)),
                    _ => break,
                }
                i += 1;
            }
            blocks.push(Block::List { ordered, start, items });
            continue;
        }
        para.push(line);
        i += 1;
    }
    flush(&mut para, &mut blocks);
    blocks
}

// ─── Em linha ────────────────────────────────────────────────────────────

const ESCAPABLE: &[u8] = b"\\*_~`|>#-[]()";
const URL_TAIL_EXCLUDED: &[char] = &['.', ',', ':', ';', '"', '\'', ')', ']', '!', '?', '*', '_', '~', '|'];

/// O tamanho do link que comeca em `s` (`https?://[^\s<]+[^\s<.,:;"')\]!?*_~|]`).
pub fn url_len(s: &str) -> Option<usize> {
    let scheme = if s.starts_with("https://") {
        8
    } else if s.starts_with("http://") {
        7
    } else {
        return None;
    };
    let run: Vec<(usize, char)> = s[scheme..].char_indices().take_while(|(_, c)| !c.is_whitespace() && *c != '<').collect();
    // O ultimo caractere (a partir do segundo) que pode fechar um link
    let last = (1..run.len()).rev().find(|&k| !URL_TAIL_EXCLUDED.contains(&run[k].1))?;
    let (at, c) = run[last];
    Some(scheme + at + c.len_utf8())
}

/// `<a?:nome:id>` -> (tamanho, id, nome)
pub fn emoji_token_at(s: &str) -> Option<(usize, &str, &str)> {
    let r = s.strip_prefix('<')?;
    let (r, skip) = match r.strip_prefix("a:") {
        Some(x) => (x, 3),
        None => (r.strip_prefix(':')?, 2),
    };
    let nl = r.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
    if !(2..=32).contains(&nl) {
        return None;
    }
    let r2 = r[nl..].strip_prefix(':')?;
    let il = r2.bytes().take_while(u8::is_ascii_alphanumeric).count();
    if !(8..=32).contains(&il) || !r2[il..].starts_with('>') {
        return None;
    }
    Some((skip + nl + 1 + il + 1, &r2[..il], &r[..nl]))
}

/// `<@id>` / `<#id>`
fn mention_token_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 3 || b[0] != b'<' || !(b[1] == b'@' || b[1] == b'#') {
        return None;
    }
    let body = s[2..].chars().take_while(|c| *c != '>' && !c.is_whitespace()).map(char::len_utf8).sum::<usize>();
    (body > 0 && s[2 + body..].starts_with('>')).then_some(2 + body + 1)
}

fn protected_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let s = &text[i..];
        let len = url_len(s).or_else(|| mention_token_len(s)).or_else(|| emoji_token_at(s).map(|e| e.0));
        match len {
            Some(l) => {
                spans.push((i, i + l));
                i += l;
            }
            None => i += s.chars().next().map_or(1, char::len_utf8),
        }
    }
    spans
}

fn inside(spans: &[(usize, usize)], i: usize) -> bool {
    spans.iter().any(|&(a, b)| i >= a && i < b)
}

const DELIMITERS: &[(&str, Kind)] = &[
    ("**", Kind::Bold),
    ("__", Kind::Underline),
    ("~~", Kind::Strike),
    ("||", Kind::Spoiler),
    ("*", Kind::Italic),
    ("_", Kind::Italic),
];

fn find_closer(text: &str, from: usize, mark: &str, spans: &[(usize, usize)]) -> Option<usize> {
    let b = text.as_bytes();
    let ch = mark.as_bytes()[0];
    let find = |at: usize| text.get(at..).and_then(|t| t.find(mark)).map(|k| k + at);
    let mut k = find(from);
    while let Some(mut kk) = k {
        if (kk > 0 && b[kk - 1] == b'\\') || inside(spans, kk) {
            k = find(kk + 1);
            continue;
        }
        if mark.len() == 1 && (b.get(kk + 1) == Some(&ch) || (kk > from && b[kk - 1] == ch)) {
            let mut end = kk;
            while b.get(end) == Some(&ch) {
                end += 1;
            }
            k = find(end);
            continue;
        }
        if mark.len() == 2 {
            while b.get(kk + 2) == Some(&ch) {
                kk += 1;
            }
        }
        return Some(kk);
    }
    None
}

fn opens(text: &str, i: usize, mark: &str, close: usize) -> bool {
    let start = i + mark.len();
    if close <= start {
        return false;
    }
    let inner = &text[start..close];
    if mark.len() == 1 {
        // *x* e _x_ querem algo encostado nas duas marcas, como no Discord.
        if inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace) {
            return false;
        }
    }
    if mark == "_" {
        // So na borda de uma palavra: "snake_case" e "@joao_silva" ficam como foram escritos.
        if text[..i].chars().next_back().is_some_and(char::is_alphanumeric) {
            return false;
        }
        if text[close + 1..].chars().next().is_some_and(char::is_alphanumeric) {
            return false;
        }
    }
    true
}

/// `[rotulo](https://link)` -> (tamanho, rotulo, link)
fn masked_link(s: &str) -> Option<(usize, &str, &str)> {
    let r = s.strip_prefix('[')?;
    let close = r.find(']')?;
    let label = &r[..close];
    if label.is_empty() || label.contains('\n') || label.chars().count() > 256 {
        return None;
    }
    let r2 = r[close + 1..].strip_prefix('(')?;
    if !(r2.starts_with("https://") || r2.starts_with("http://")) {
        return None;
    }
    let ul = r2.chars().take_while(|c| !c.is_whitespace() && *c != ')').map(char::len_utf8).sum::<usize>();
    if !r2[ul..].starts_with(')') {
        return None;
    }
    Some((1 + close + 1 + 1 + ul + 1, label, &r2[..ul]))
}

pub fn parse_inline(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let spans = protected_spans(text);
    let b = text.as_bytes();
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut Vec<Inline>| {
        if !buf.is_empty() {
            out.push(Inline::Text(std::mem::take(buf)));
        }
    };
    let mut i = 0;
    'outer: while i < text.len() {
        if let Some(&(_, end)) = spans.iter().find(|(a, _)| *a == i) {
            buf.push_str(&text[i..end]);
            i = end;
            continue;
        }
        let c = b[i];
        if c == b'\\' && i + 1 < b.len() && ESCAPABLE.contains(&b[i + 1]) {
            buf.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if c == b'`' {
            let mut run = i;
            while b.get(run) == Some(&b'`') {
                run += 1;
            }
            let ticks = &text[i..run];
            if ticks.len() <= 2 {
                if let Some(end) = text[run..].find(ticks).map(|k| k + run) {
                    if !text[run..end].trim().is_empty() {
                        flush(&mut buf, &mut out);
                        out.push(Inline::Code(text[run..end].to_string()));
                        i = end + ticks.len();
                        continue;
                    }
                }
            }
            buf.push_str(ticks);
            i = run;
            continue;
        }
        if c == b'[' {
            if let Some((len, label, url)) = masked_link(&text[i..]) {
                flush(&mut buf, &mut out);
                out.push(Inline::Link(url.to_string(), parse_inline(label)));
                i += len;
                continue;
            }
        }
        for &(mark, kind) in DELIMITERS {
            if !text[i..].starts_with(mark) {
                continue;
            }
            let Some(close) = find_closer(text, i + mark.len(), mark, &spans) else {
                continue;
            };
            if !opens(text, i, mark, close) {
                continue;
            }
            flush(&mut buf, &mut out);
            out.push(Inline::Styled(kind, parse_inline(&text[i + mark.len()..close])));
            i = close + mark.len();
            continue 'outer;
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, &mut out);
    out
}

/// O texto sem as marcas (a citacao de uma resposta, uma notificacao).
pub fn strip_markdown(text: &str) -> String {
    fn inline(nodes: &[Inline], out: &mut String) {
        for n in nodes {
            match n {
                Inline::Text(t) | Inline::Code(t) => out.push_str(t),
                Inline::Styled(Kind::Spoiler, _) => out.push_str("▒▒▒"),
                Inline::Styled(_, c) | Inline::Link(_, c) => inline(c, out),
            }
        }
    }
    fn blocks(nodes: &[Block], out: &mut String) {
        for (i, b) in nodes.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            match b {
                Block::Code(t) => out.push_str(t),
                Block::Quote(c) => blocks(c, out),
                Block::List { items, .. } => {
                    for (k, it) in items.iter().enumerate() {
                        if k > 0 {
                            out.push('\n');
                        }
                        inline(it, out);
                    }
                }
                Block::Paragraph(c) | Block::Heading(_, c) | Block::Subtext(c) => inline(c, out),
            }
        }
    }
    let mut out = String::new();
    blocks(&parse_markdown(text), &mut out);
    out
}

/// Se o texto tem alguma marca (para pular o parser no caminho comum).
pub fn has_markup(text: &str) -> bool {
    text.bytes().any(|b| matches!(b, b'*' | b'_' | b'~' | b'|' | b'`' | b'>' | b'#' | b'-' | b'[' | b'\\'))
        || text.trim_start().bytes().next().is_some_and(|b| b.is_ascii_digit())
}

// ─── Desenho ─────────────────────────────────────────────────────────────

/// Cores e tamanho do texto de um chat.
#[derive(Clone, Copy)]
pub struct MdStyle {
    pub size: f32,
    pub color: Color32,
    pub muted: Color32,
    pub link: Color32,
    pub code_bg: Color32,
    pub quote_bar: Color32,
    pub mention_bg: Color32,
    /// Titulos um pouco menores (o `compact` do site, no chat da sala).
    pub compact: bool,
}

impl MdStyle {
    pub fn chat(size: f32, color: Color32) -> Self {
        Self {
            size,
            color,
            muted: Color32::from_rgb(161, 161, 170),
            link: Color32::from_rgb(96, 165, 250),
            code_bg: Color32::from_rgb(42, 49, 60),
            quote_bar: Color32::from_rgb(82, 90, 104),
            mention_bg: Color32::from_rgba_unmultiplied(59, 130, 246, 38),
            compact: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Fmt {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
    spoiler: Option<usize>,
    link: Option<usize>,
    scale: f32,
    muted: bool,
}

#[derive(Clone)]
enum Meta {
    Plain,
    Emoji(String, String),
    Mention,
}

/// O texto pronto para desenhar, com o que cada trecho e.
pub struct MdGalley {
    pub galley: Arc<Galley>,
    metas: Vec<(Meta, Option<usize>, Option<usize>)>,
    links: Vec<String>,
    spoilers: usize,
    quotes: Vec<(u32, u32)>,
    codes: Vec<(u32, u32)>,
    emoji_px: f32,
    full_width: f32,
}

impl MdGalley {
    pub fn size(&self) -> egui::Vec2 {
        let s = self.galley.size();
        if self.codes.is_empty() {
            s
        } else {
            vec2(s.x.max(self.full_width), s.y)
        }
    }
}

struct Builder<'a> {
    job: LayoutJob,
    metas: Vec<(Meta, Option<usize>, Option<usize>)>,
    links: Vec<String>,
    spoilers: usize,
    style: &'a MdStyle,
    emoji_px: f32,
    emoji_spacing: f32,
    with_emoji: bool,
    mention: Option<&'a dyn Fn(&str) -> bool>,
    indent: f32,
    line_start: bool,
    in_code_block: bool,
    quote_ranges: Vec<(u32, u32)>,
    code_ranges: Vec<(u32, u32)>,
}

impl Builder<'_> {
    fn line_h(&self, size: f32) -> f32 {
        (size * 1.43).round()
    }

    fn format(&self, f: &Fmt, color: Option<Color32>) -> TextFormat {
        let size = self.style.size * if f.scale > 0.0 { f.scale } else { 1.0 };
        let font = if f.code || self.in_code_block {
            FontId::monospace((size * 0.88).round())
        } else if f.bold {
            FontId::new(size, FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
        } else {
            FontId::proportional(size)
        };
        let color = color.unwrap_or(if f.link.is_some() {
            self.style.link
        } else if f.muted {
            self.style.muted
        } else {
            self.style.color
        });
        TextFormat {
            font_id: font,
            color,
            italics: f.italic,
            underline: if f.underline { Stroke::new(1.0_f32, color) } else { Stroke::NONE },
            strikethrough: if f.strike { Stroke::new(1.0_f32, color) } else { Stroke::NONE },
            background: if f.code && !self.in_code_block { self.style.code_bg } else { Color32::TRANSPARENT },
            line_height: Some(self.line_h(size)),
            valign: Align::Center,
            ..Default::default()
        }
    }

    /// Um trecho; cada linha nova comeca com o recuo atual (citacao, lista, codigo).
    fn push(&mut self, text: &str, fmt: TextFormat, meta: (Meta, Option<usize>, Option<usize>)) {
        for piece in text.split_inclusive('\n') {
            let start = self.job.text.len();
            self.job.text.push_str(piece);
            let leading = if self.line_start { self.indent } else { 0.0 };
            self.job.sections.push(LayoutSection { leading_space: leading, byte_range: start..self.job.text.len(), format: fmt.clone() });
            self.metas.push(meta.clone());
            self.line_start = piece.ends_with('\n');
        }
    }

    fn newline(&mut self) {
        let f = self.format(&Fmt::default(), None);
        self.push("\n", f, (Meta::Plain, None, None));
    }

    fn inlines(&mut self, nodes: &[Inline], f: Fmt) {
        for n in nodes {
            match n {
                Inline::Text(t) => self.text_run(t, f),
                Inline::Code(t) => {
                    let g = Fmt { code: true, ..f };
                    let tf = self.format(&g, None);
                    self.push(t, tf, (Meta::Plain, g.link, g.spoiler));
                }
                Inline::Link(url, children) => {
                    self.links.push(url.clone());
                    let g = Fmt { link: Some(self.links.len() - 1), ..f };
                    self.inlines(children, g);
                }
                Inline::Styled(kind, children) => {
                    let mut g = f;
                    match kind {
                        Kind::Bold => g.bold = true,
                        Kind::Italic => g.italic = true,
                        Kind::Underline => g.underline = true,
                        Kind::Strike => g.strike = true,
                        Kind::Spoiler => {
                            g.spoiler = Some(self.spoilers);
                            self.spoilers += 1;
                        }
                    }
                    self.inlines(children, g);
                }
            }
        }
    }

    /// Texto comum: emojis personalizados, links soltos e mencoes viram trechos proprios.
    fn text_run(&mut self, s: &str, f: Fmt) {
        let mut plain_from = 0;
        let mut i = 0;
        let flush = |me: &mut Self, from: usize, to: usize| {
            if to > from {
                let tf = me.format(&f, None);
                me.push(&s[from..to], tf, (Meta::Plain, f.link, f.spoiler));
            }
        };
        while i < s.len() {
            let rest = &s[i..];
            let at_word = i == 0 || s[..i].ends_with([' ', '\n']);
            if self.with_emoji {
                if let Some((len, id, name)) = emoji_token_at(rest) {
                    flush(self, plain_from, i);
                    let mut tf = self.format(&f, None);
                    tf.font_id = FontId::proportional(self.style.size);
                    tf.extra_letter_spacing = self.emoji_spacing;
                    tf.line_height = Some(self.line_h(self.style.size).max(self.emoji_px + 2.0));
                    tf.underline = Stroke::NONE;
                    tf.strikethrough = Stroke::NONE;
                    self.push("\u{a0}", tf, (Meta::Emoji(id.to_string(), name.to_string()), f.link, f.spoiler));
                    i += len;
                    plain_from = i;
                    continue;
                }
            }
            if f.link.is_none() {
                if let Some(len) = url_len(rest) {
                    flush(self, plain_from, i);
                    self.links.push(rest[..len].to_string());
                    let g = Fmt { link: Some(self.links.len() - 1), ..f };
                    let tf = self.format(&g, None);
                    self.push(&rest[..len], tf, (Meta::Plain, g.link, g.spoiler));
                    i += len;
                    plain_from = i;
                    continue;
                }
            }
            if at_word && (rest.starts_with('@') || rest.starts_with('#')) {
                if let Some(check) = self.mention {
                    let wl = rest.find([' ', '\n']).unwrap_or(rest.len());
                    if check(&rest[..wl]) {
                        flush(self, plain_from, i);
                        let g = Fmt { bold: true, ..f };
                        let mut tf = self.format(&g, Some(self.style.link));
                        tf.background = self.style.mention_bg;
                        self.push(&rest[..wl], tf, (Meta::Mention, f.link, f.spoiler));
                        i += wl;
                        plain_from = i;
                        continue;
                    }
                }
            }
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
        flush(self, plain_from, s.len());
    }

    fn blocks(&mut self, blocks: &[Block]) {
        let compact = self.style.compact;
        for (k, b) in blocks.iter().enumerate() {
            if k > 0 {
                self.newline();
            }
            match b {
                Block::Paragraph(c) => self.inlines(c, Fmt::default()),
                Block::Heading(level, c) => {
                    // text-xl/lg/base (compacto: base/15px/sm) sobre o text-sm do chat
                    let scale = match (compact, level) {
                        (false, 1) => 20.0 / 14.0,
                        (false, 2) => 18.0 / 14.0,
                        (false, _) => 16.0 / 14.0,
                        (true, 1) => 16.0 / 14.0,
                        (true, 2) => 15.0 / 14.0,
                        (true, _) => 1.0,
                    };
                    self.inlines(c, Fmt { bold: true, scale, ..Default::default() });
                }
                Block::Subtext(c) => self.inlines(c, Fmt { muted: true, scale: 12.0 / 14.0, ..Default::default() }),
                Block::Quote(children) => {
                    let from = self.job.sections.len() as u32;
                    let old = self.indent;
                    self.indent = old + 14.0;
                    self.line_start = true;
                    self.blocks(children);
                    self.indent = old;
                    self.quote_ranges.push((from, self.job.sections.len() as u32));
                }
                Block::List { ordered, start, items } => {
                    let old = self.indent;
                    for (n, item) in items.iter().enumerate() {
                        if n > 0 {
                            self.newline();
                        }
                        self.indent = old + 8.0;
                        self.line_start = true;
                        let marker = if *ordered { format!("{}. ", start + n as u64) } else { "•  ".to_string() };
                        let tf = self.format(&Fmt::default(), None);
                        self.push(&marker, tf, (Meta::Plain, None, None));
                        self.inlines(item, Fmt::default());
                    }
                    self.indent = old;
                }
                Block::Code(code) => {
                    let from = self.job.sections.len() as u32;
                    let old = self.indent;
                    self.indent = old + 8.0;
                    self.line_start = true;
                    self.in_code_block = true;
                    let tf = self.format(&Fmt::default(), Some(Color32::from_rgb(212, 212, 216)));
                    self.push(code, tf, (Meta::Plain, None, None));
                    self.in_code_block = false;
                    self.indent = old;
                    self.code_ranges.push((from, self.job.sections.len() as u32));
                }
            }
        }
    }
}

/// Monta o texto. `emojis` liga os emojis personalizados (`<:nome:id>`); `mention` diz se uma
/// palavra com `@`/`#` e uma mencao (fica azul, em negrito, com fundo).
pub fn layout(
    ui: &egui::Ui,
    text: &str,
    style: &MdStyle,
    wrap_w: f32,
    with_emoji: bool,
    mention: Option<&dyn Fn(&str) -> bool>,
) -> MdGalley {
    let blocks = if has_markup(text) { parse_markdown(text) } else { vec![Block::Paragraph(vec![Inline::Text(text.to_string())])] };
    // So emojis: grandes (o "jumbo" do site, 48 px)
    let only_emoji = with_emoji && {
        let mut any = false;
        let mut i = 0;
        let t = text.trim();
        let mut ok = true;
        while i < t.len() {
            if let Some((len, ..)) = emoji_token_at(&t[i..]) {
                any = true;
                i += len;
            } else if t[i..].starts_with(char::is_whitespace) {
                i += t[i..].chars().next().map_or(1, char::len_utf8);
            } else {
                ok = false;
                break;
            }
        }
        ok && any
    };
    let emoji_px = if only_emoji { 48.0 } else { (style.size * 1.57).round() };
    let space_w = ui.fonts(|f| f.glyph_width(&FontId::proportional(style.size), '\u{a0}'));
    let mut b = Builder {
            job: LayoutJob::default(),
            metas: Vec::new(),
            links: Vec::new(),
            spoilers: 0,
            style,
            emoji_px,
            emoji_spacing: (emoji_px + 2.0 - space_w).max(0.0),
            with_emoji,
            mention,
            indent: 0.0,
            line_start: true,
            in_code_block: false,
            quote_ranges: Vec::new(),
            code_ranges: Vec::new(),
    };
    b.blocks(&blocks);
    let Builder { mut job, metas, links, spoilers, quote_ranges, code_ranges, .. } = b;
    job.wrap.max_width = wrap_w.max(20.0);
    job.halign = Align::LEFT;
    let galley = ui.fonts(|f| f.layout_job(job));
    MdGalley {
        galley,
        metas,
        links,
        spoilers,
        quotes: quote_ranges,
        codes: code_ranges,
        emoji_px,
        full_width: wrap_w,
    }
}

/// O que o desenho devolve: o link clicado, se houver.
pub fn paint(
    ui: &mut egui::Ui,
    at: Pos2,
    md: &MdGalley,
    emojis: Option<&HashMap<String, TextureId>>,
    id_salt: impl std::hash::Hash,
) -> Option<String> {
    let base = ui.id().with(("md", id_salt));
    let g = &md.galley;
    let row_of_section = |range: (u32, u32)| -> Option<(f32, f32)> {
        let mut y: Option<(f32, f32)> = None;
        for row in &g.rows {
            if row.glyphs.iter().any(|gl| gl.section_index >= range.0 && gl.section_index < range.1) {
                y = Some(match y {
                    Some((a, b)) => (a.min(row.rect.top()), b.max(row.rect.bottom())),
                    None => (row.rect.top(), row.rect.bottom()),
                });
            }
        }
        y
    };
    // Caixas de codigo (`rounded bg-zinc-800`) e a barra das citacoes (`border-l-4`)
    for &r in &md.codes {
        if let Some((a, b)) = row_of_section(r) {
            let rect = Rect::from_min_max(pos2(at.x, at.y + a - 3.0), pos2(at.x + md.size().x, at.y + b + 3.0));
            ui.painter().rect(rect, Rounding::same(6.0), md_code_bg(), Stroke::new(1.0_f32, Color32::from_rgb(58, 66, 78)));
        }
    }
    for &r in &md.quotes {
        if let Some((a, b)) = row_of_section(r) {
            let rect = Rect::from_min_max(pos2(at.x, at.y + a), pos2(at.x + 4.0, at.y + b));
            ui.painter().rect_filled(rect, Rounding::same(2.0), Color32::from_rgb(82, 90, 104));
        }
    }
    ui.painter().galley(at, g.clone(), Color32::WHITE);

    // Retangulos por linha de cada link / spoiler
    let mut link_rects: Vec<Vec<Rect>> = vec![Vec::new(); md.links.len()];
    let mut spoil_rects: Vec<Vec<Rect>> = vec![Vec::new(); md.spoilers];
    for row in &g.rows {
        let mut cur_link: Option<(usize, f32, f32)> = None;
        let mut cur_sp: Option<(usize, f32, f32)> = None;
        let close = |cur: &mut Option<(usize, f32, f32)>, out: &mut Vec<Vec<Rect>>| {
            if let Some((k, x0, x1)) = cur.take() {
                out[k].push(Rect::from_min_max(pos2(at.x + x0, at.y + row.rect.top()), pos2(at.x + x1, at.y + row.rect.bottom())));
            }
        };
        for gl in &row.glyphs {
            let (meta, link, sp) = &md.metas[gl.section_index as usize];
            if let Meta::Emoji(id, name) = meta {
                let size = md.emoji_px;
                let r = Rect::from_center_size(pos2(at.x + gl.pos.x + 1.0 + size / 2.0, at.y + row.rect.center().y), vec2(size, size));
                match emojis.and_then(|e| e.get(id)) {
                    Some(t) => {
                        ui.painter().image(*t, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        ui.painter().rect_filled(r.shrink(2.0), Rounding::same(4.0), Color32::from_rgb(42, 49, 60));
                    }
                }
                ui.interact(r, base.with(("emoji", gl.pos.x as i32, row.rect.top() as i32)), Sense::hover()).on_hover_text(format!(":{name}:"));
            }
            let x1 = gl.max_x() + if matches!(meta, Meta::Emoji(..)) { md.emoji_px } else { 0.0 };
            for (cur, val, out) in [(&mut cur_link, *link, &mut link_rects), (&mut cur_sp, *sp, &mut spoil_rects)] {
                match (cur.as_mut(), val) {
                    (Some(c), Some(k)) if c.0 == k => c.2 = x1,
                    (_, Some(k)) => {
                        close(cur, out);
                        *cur = Some((k, gl.pos.x, x1));
                    }
                    (_, None) => close(cur, out),
                }
            }
        }
        close(&mut cur_link, &mut link_rects);
        close(&mut cur_sp, &mut spoil_rects);
    }

    // Spoiler: coberto ate a pessoa clicar (`||segredo||`)
    for (k, rects) in spoil_rects.iter().enumerate() {
        let id = base.with(("spoiler", k));
        let shown = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if shown {
            continue;
        }
        let mut clicked = false;
        for (n, r) in rects.iter().enumerate() {
            ui.painter().rect_filled(*r, Rounding::same(4.0), Color32::from_rgb(58, 66, 78));
            let resp = ui.interact(*r, id.with(n), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            clicked |= resp.clicked();
        }
        if clicked {
            ui.data_mut(|d| d.insert_temp(id, true));
        }
    }

    let mut clicked_link = None;
    for (k, rects) in link_rects.iter().enumerate() {
        let mut hovered = false;
        for (n, r) in rects.iter().enumerate() {
            let resp = ui.interact(*r, base.with(("link", k, n)), Sense::click());
            hovered |= resp.hovered();
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                clicked_link = Some(md.links[k].clone());
            }
        }
        if hovered {
            for r in rects {
                ui.painter().hline(r.x_range(), r.bottom() - 2.0, Stroke::new(1.0_f32, Color32::from_rgb(96, 165, 250)));
            }
        }
    }
    clicked_link
}

fn md_code_bg() -> Color32 {
    Color32::from_rgb(22, 27, 34)
}

/// Monta, reserva o espaco e desenha. Devolve o link clicado.
pub fn show(
    ui: &mut egui::Ui,
    text: &str,
    style: &MdStyle,
    wrap_w: f32,
    emojis: Option<&HashMap<String, TextureId>>,
    mention: Option<&dyn Fn(&str) -> bool>,
) -> Option<String> {
    let md = layout(ui, text, style, wrap_w, emojis.is_some(), mention);
    let (rect, _) = ui.allocate_exact_size(md.size(), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return None;
    }
    paint(ui, rect.min, &md, emojis, (rect.min.x as i32, text.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Inline {
        Inline::Text(s.to_string())
    }

    #[test]
    fn inline_basics() {
        assert_eq!(parse_inline("**bold**"), vec![Inline::Styled(Kind::Bold, vec![t("bold")])]);
        assert_eq!(
            parse_inline("*it* and _it_"),
            vec![Inline::Styled(Kind::Italic, vec![t("it")]), t(" and "), Inline::Styled(Kind::Italic, vec![t("it")])]
        );
        assert_eq!(
            parse_inline("__under__ ~~gone~~ ||secret||"),
            vec![
                Inline::Styled(Kind::Underline, vec![t("under")]),
                t(" "),
                Inline::Styled(Kind::Strike, vec![t("gone")]),
                t(" "),
                Inline::Styled(Kind::Spoiler, vec![t("secret")]),
            ]
        );
        assert_eq!(parse_inline("`a *b* c`"), vec![Inline::Code("a *b* c".into())]);
        assert_eq!(parse_inline("***both***"), vec![Inline::Styled(Kind::Bold, vec![Inline::Styled(Kind::Italic, vec![t("both")])])]);
        assert_eq!(parse_inline("2 * 3 = 6"), vec![t("2 * 3 = 6")]);
        assert_eq!(parse_inline("**open"), vec![t("**open")]);
        assert_eq!(parse_inline("\\*not italic\\*"), vec![t("*not italic*")]);
        assert_eq!(parse_inline("hi @joao_silva and my_var_name"), vec![t("hi @joao_silva and my_var_name")]);
        assert_eq!(parse_inline("see https://x.com/a_b_c_d now"), vec![t("see https://x.com/a_b_c_d now")]);
        assert_eq!(parse_inline("*hey <@user_1> there*"), vec![Inline::Styled(Kind::Italic, vec![t("hey <@user_1> there")])]);
        assert_eq!(
            parse_inline("[the **docs**](https://example.com/x)"),
            vec![Inline::Link("https://example.com/x".into(), vec![t("the "), Inline::Styled(Kind::Bold, vec![t("docs")])])]
        );
        assert_eq!(parse_inline("[bad](javascript:alert(1))"), vec![t("[bad](javascript:alert(1))")]);
        assert_eq!(parse_inline("oi <:voce_a:1a178e1a38684e778fe2> _x_"), vec![t("oi <:voce_a:1a178e1a38684e778fe2> "), Inline::Styled(Kind::Italic, vec![t("x")])]);
    }

    #[test]
    fn blocks() {
        assert_eq!(parse_markdown("```js\nconst a = 1;\n```"), vec![Block::Code("const a = 1;".into())]);
        assert_eq!(parse_markdown("```one line```"), vec![Block::Code("one line".into())]);
        assert_eq!(
            parse_markdown("before\n```py\nx = 1\n```\nafter"),
            vec![Block::Paragraph(vec![t("before")]), Block::Code("x = 1".into()), Block::Paragraph(vec![t("after")])]
        );
        assert_eq!(parse_markdown("``` ```"), vec![Block::Paragraph(vec![t("``` ```")])]);
        assert_eq!(
            parse_markdown("# Big\n## Mid\n### Small\n-# tiny"),
            vec![
                Block::Heading(1, vec![t("Big")]),
                Block::Heading(2, vec![t("Mid")]),
                Block::Heading(3, vec![t("Small")]),
                Block::Subtext(vec![t("tiny")]),
            ]
        );
        assert_eq!(parse_markdown("#hashtag"), vec![Block::Paragraph(vec![t("#hashtag")])]);
        assert_eq!(
            parse_markdown("> quoted\n> **still**\nnot"),
            vec![
                Block::Quote(vec![Block::Paragraph(vec![t("quoted\n"), Inline::Styled(Kind::Bold, vec![t("still")])])]),
                Block::Paragraph(vec![t("not")]),
            ]
        );
        assert_eq!(parse_markdown(">>> all\nof this"), vec![Block::Quote(vec![Block::Paragraph(vec![t("all\nof this")])])]);
        assert_eq!(
            parse_markdown("- one\n- *two*\n1. a\n2. b"),
            vec![
                Block::List { ordered: false, start: 1, items: vec![vec![t("one")], vec![Inline::Styled(Kind::Italic, vec![t("two")])]] },
                Block::List { ordered: true, start: 1, items: vec![vec![t("a")], vec![t("b")]] },
            ]
        );
        assert_eq!(parse_markdown("line 1\nline 2"), vec![Block::Paragraph(vec![t("line 1\nline 2")])]);
        assert_eq!(strip_markdown("**bold** and `code` ||x||"), "bold and code ▒▒▒");
    }

    #[test]
    fn urls() {
        assert_eq!(url_len("https://a.com/x."), Some("https://a.com/x".len()));
        assert_eq!(url_len("https://a"), None);
        assert_eq!(emoji_token_at("<:voce:1a178e1a38684e778fe2> oi").map(|e| (e.1, e.2)), Some(("1a178e1a38684e778fe2", "voce")));
    }
}
