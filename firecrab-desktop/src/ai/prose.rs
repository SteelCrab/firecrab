//! Markdown for chat messages. A link is data, including an image link.

use std::iter::Peekable;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, OffsetIter, Options, Parser, Tag, TagEnd};
use url::Url;

use super::model::private_debug;
private_debug!(Block, Span);

#[derive(Clone, PartialEq, Eq)]
pub enum Block {
    Text(Vec<Span>),
    Title(u8, Vec<Span>),
    List {
        first: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Code {
        lang: String,
        text: String,
        open: bool,
    },
    Quote(Vec<Block>),
    Table {
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Line,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub gone: bool,
    pub link: Option<String>,
}

#[derive(Default)]
pub struct Prose {
    source: String,
    blocks: Vec<Block>,
    starts: Vec<usize>,
    references: bool,
}

impl Prose {
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Index of the first changed block, or the length if nothing changed.
    pub fn set(&mut self, text: &str) -> usize {
        if self.source == text {
            return self.blocks.len();
        }
        let appending = text.starts_with(&self.source);
        // A partial marker can become the next list item, table row or quote.
        let mut index = if appending {
            let last = self.starts.len().saturating_sub(1);
            if last > 0
                && matches!(
                    self.blocks[last - 1],
                    Block::List { .. } | Block::Quote(_) | Block::Table { .. }
                )
            {
                last - 1
            } else {
                last
            }
        } else {
            0
        };
        let mut from = if index == 0 { 0 } else { self.starts[index] };
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
        let mut parser = Parser::new_ext(&text[from..], options);
        // A new reference definition can change a link in the first paragraph.
        let defines = parser.reference_definitions().iter().next().is_some();
        let depends =
            self.references && (text[from..].contains('[') || !text[..from].ends_with("\n\n"));
        if from != 0 && (defines || depends) {
            from = 0;
            index = 0;
            parser = Parser::new_ext(text, options);
        }
        if from == 0 {
            self.references = parser.reference_definitions().iter().next().is_some();
        }
        let mut reader = Reader {
            events: parser.into_offset_iter().peekable(),
            source: &text[from..],
        };
        let mut changed = None;
        while let Some((start, block)) = reader.block(0) {
            if changed.is_none() && self.blocks.get(index) != Some(&block) {
                changed = Some(index);
                self.blocks.truncate(index);
                self.starts.truncate(index);
            }
            if changed.is_some() {
                self.blocks.push(block);
                self.starts.push(from + start);
            } else {
                self.starts[index] = from + start;
            }
            index += 1;
        }
        self.blocks.truncate(index);
        self.starts.truncate(index);
        if appending {
            self.source.push_str(&text[self.source.len()..]);
        } else {
            self.source.clear();
            self.source.push_str(text);
        }
        changed.unwrap_or(index)
    }
}

fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}')
}

pub(super) fn visible(text: &str) -> String {
    if !text.chars().any(|c| c != '\n' && unsafe_char(c)) {
        return text.to_owned();
    }
    text.chars()
        .map(|c| {
            if c != '\n' && unsafe_char(c) {
                '�'
            } else {
                c
            }
        })
        .collect()
}

pub(super) fn website(text: &str) -> Option<Url> {
    let (scheme, rest) = text.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.starts_with('/')
        || text
            .chars()
            .any(|c| unsafe_char(c) || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let url = Url::parse(text).ok()?;
    (url.has_host() && url.username().is_empty() && url.password().is_none()).then_some(url)
}

fn destination(spans: &mut Vec<Span>, first: usize, target: &str) {
    let Some(url) = website(target) else {
        return;
    };
    let Some(host) = url.host_str() else {
        return;
    };
    let words = spans[first..]
        .iter()
        .map(|s| s.text.as_str())
        .collect::<String>();
    let address = words.replace(
        ['\u{2024}', '\u{fe52}', '\u{ff0e}', '\u{3002}', '\u{ff61}'],
        ".",
    );
    let different = address.split_whitespace().any(|s| {
        let label = s.trim_matches(['(', ')', ',', '.', ';', '<', '>']);
        if !label.contains("://")
            && !label
                .split('/')
                .next()
                .is_some_and(|part| part.contains('.'))
        {
            return false;
        }
        let shown = website(label).or_else(|| website(&format!("https://{label}")));
        shown.as_ref().and_then(Url::host_str) != Some(host)
    });
    // A long destination repeated on thousands of tiny spans can dwarf the message.
    if words.trim().is_empty()
        || target.len().saturating_mul(spans.len() - first) > 8 * (words.len() + target.len())
    {
        spans.truncate(first);
        spans.push(Span {
            text: if words.trim().is_empty() {
                target.into()
            } else {
                words
            },
            ..Span::default()
        });
    }
    for span in &mut spans[first..] {
        span.link = Some(target.into());
    }
    if different {
        spans.push(Span {
            text: format!(" [{host}]"),
            ..Span::default()
        });
    }
}

struct Reader<'a> {
    events: Peekable<OffsetIter<'a>>,
    source: &'a str,
}

impl Reader<'_> {
    fn block(&mut self, depth: usize) -> Option<(usize, Block)> {
        let (event, range) = self.events.peek()?;
        let start = self.source[..range.start]
            .rfind(['\n', '\r'])
            .map_or(0, |n| n + 1);
        if inline(event) {
            return Some((start, Block::Text(self.spans(depth))));
        }
        let (event, range) = self.events.next()?;
        let block = match event {
            Event::Rule => Block::Line,
            Event::Start(Tag::Paragraph | Tag::HtmlBlock) => {
                let spans = self.spans(depth);
                self.events.next();
                Block::Text(spans)
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let spans = self.spans(depth);
                self.events.next();
                Block::Title(level as u8, spans)
            }
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) if depth >= 6 => {
                self.skip();
                Block::Text(vec![Span {
                    text: visible(&self.source[range]),
                    ..Span::default()
                }])
            }
            Event::Start(Tag::BlockQuote(_)) => Block::Quote(self.children(depth + 1)),
            Event::Start(Tag::List(first)) => {
                let mut items = vec![];
                while let Some((Event::Start(Tag::Item), _)) = self.events.next() {
                    items.push(self.children(depth + 1));
                }
                Block::List { first, items }
            }
            Event::Start(Tag::CodeBlock(kind)) => self.code(kind, range),
            Event::Start(Tag::Table(_)) => self.table(depth),
            _ => return None,
        };
        Some((start, block))
    }

    fn children(&mut self, depth: usize) -> Vec<Block> {
        let mut children = vec![];
        while let Some((_, block)) = self.block(depth) {
            children.push(block);
        }
        children
    }

    fn skip(&mut self) {
        let mut open = 1;
        for (event, _) in self.events.by_ref() {
            match event {
                Event::Start(_) => open += 1,
                Event::End(_) => open -= 1,
                _ => {}
            }
            if open == 0 {
                break;
            }
        }
    }

    fn spans(&mut self, depth: usize) -> Vec<Span> {
        let mut spans = Vec::new();
        let (mut bold, mut italic, mut gone) = (0usize, 0usize, 0usize);
        let mut links = Vec::new();
        while let Some((event, at)) = self.events.next_if(|(e, _)| inline(e)) {
            let code = matches!(event, Event::Code(_));
            let text = match event {
                Event::Start(_) if depth + bold + italic + gone + links.len() >= 6 => {
                    self.skip();
                    visible(&self.source[at])
                }
                Event::Text(s) | Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) => {
                    visible(&s)
                }
                Event::SoftBreak | Event::HardBreak => "\n".into(),
                Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                    links.push((spans.len(), dest_url));
                    continue;
                }
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    if let Some((first, url)) = links.pop() {
                        destination(&mut spans, first, &url);
                    }
                    continue;
                }
                _ => {
                    match event {
                        Event::Start(Tag::Strong) => bold += 1,
                        Event::End(TagEnd::Strong) => bold -= 1,
                        Event::Start(Tag::Emphasis) => italic += 1,
                        Event::End(TagEnd::Emphasis) => italic -= 1,
                        Event::Start(Tag::Strikethrough) => gone += 1,
                        Event::End(TagEnd::Strikethrough) => gone -= 1,
                        _ => {}
                    }
                    continue;
                }
            };
            spans.push(Span {
                text,
                bold: bold > 0,
                italic: italic > 0,
                code,
                gone: gone > 0,
                link: None,
            });
        }
        spans
    }

    fn table(&mut self, depth: usize) -> Block {
        let mut head = vec![];
        let mut rows = vec![];
        let mut row = vec![];
        while let Some((event, _)) = self.events.next() {
            match event {
                Event::Start(Tag::TableCell) => row.push(self.spans(depth)),
                Event::End(TagEnd::TableHead) => head = std::mem::take(&mut row),
                Event::End(TagEnd::TableRow) => rows.push(std::mem::take(&mut row)),
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Block::Table { head, rows }
    }

    fn code(&mut self, kind: CodeBlockKind<'_>, range: Range<usize>) -> Block {
        let mut text = String::new();
        let mut content_end = range.start;
        for (event, at) in self.events.by_ref() {
            match event {
                Event::Text(s) => {
                    content_end = at.end;
                    text.push_str(&s);
                }
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        let (lang, open) = match kind {
            CodeBlockKind::Indented => (String::new(), false),
            CodeBlockKind::Fenced(info) => (
                visible(info.split_whitespace().next().unwrap_or_default()),
                content_end >= range.end || !closed(&self.source[range]),
            ),
        };
        Block::Code {
            lang,
            text: visible(&text),
            open,
        }
    }
}

fn inline(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::Start(
                Tag::Strong
                    | Tag::Emphasis
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            )
            | Event::End(
                TagEnd::Strong
                    | TagEnd::Emphasis
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image
            )
    )
}

fn closed(raw: &str) -> bool {
    let mut lines = raw.lines();
    let Some(first) = lines.next() else {
        return false;
    };
    let Some(last) = lines.next_back() else {
        return false;
    };
    let first = first.trim_start();
    let Some(marker) = first.chars().next() else {
        return false;
    };
    let count = first.chars().take_while(|&c| c == marker).count();
    let last = last.trim_start_matches([' ', '>', '\t']).trim_end();
    count >= 3 && last.len() >= count && last.chars().all(|c| c == marker)
}
