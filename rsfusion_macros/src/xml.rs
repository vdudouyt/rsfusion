use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Clone, Debug)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    fn new(name: String, attrs: Vec<(String, String)>) -> Self {
        Self {
            name,
            attrs,
            text: String::new(),
            children: Vec::new(),
        }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Reject any attribute the consumer of this element does not read, rather
    /// than silently ignoring it during macro expansion.
    pub fn reject_unsupported_attrs(&self, allowed: &[&str]) -> Result<(), String> {
        for (key, _) in &self.attrs {
            if !allowed.contains(&key.as_str()) {
                return Err(format!(
                    "unsupported attribute `{key}` on <{}>",
                    self.name
                ));
            }
        }
        Ok(())
    }
}

pub fn parse(source: &str) -> Result<Element, String> {
    let normalized = normalize_bare_attributes(source);
    let mut reader = Reader::from_str(&normalized);
    let mut stack: Vec<Element> = Vec::new();
    let mut root = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(start)) => {
                let name = tag_name(&start)?;
                let attrs = attributes(&start)?;
                stack.push(Element::new(name, attrs));
            }
            Ok(Event::Empty(start)) => {
                let name = tag_name(&start)?;
                let attrs = attributes(&start)?;
                let element = Element::new(name, attrs);
                attach(&mut stack, &mut root, element);
            }
            Ok(Event::Text(text)) => {
                if let Some(current) = stack.last_mut() {
                    let value = text
                        .unescape()
                        .map_err(|err| format!("invalid XML text: {err}"))?;
                    current.text.push_str(&value);
                }
            }
            Ok(Event::End(_)) => {
                let element = stack.pop().ok_or_else(|| "unexpected closing tag".to_string())?;
                attach(&mut stack, &mut root, element);
            }
            Ok(Event::Eof) => break,
            Ok(Event::Comment(_)) | Ok(Event::Decl(_)) | Ok(Event::PI(_)) => {}
            Ok(other) => return Err(format!("unsupported XML event: {other:?}")),
            Err(err) => return Err(format!("XML parse error: {err}")),
        }
    }

    if !stack.is_empty() {
        return Err("unclosed XML element".to_string());
    }
    root.ok_or_else(|| "the view file has no root element".to_string())
}

fn attach(stack: &mut Vec<Element>, root: &mut Option<Element>, mut element: Element) {
    element.text = element.text.trim().to_string();
    if let Some(parent) = stack.last_mut() {
        parent.children.push(element);
    } else if root.is_none() {
        *root = Some(element);
    }
}

fn tag_name(start: &quick_xml::events::BytesStart<'_>) -> Result<String, String> {
    std::str::from_utf8(start.name().as_ref())
        .map(str::to_string)
        .map_err(|err| format!("invalid XML tag name: {err}"))
}

fn attributes(
    start: &quick_xml::events::BytesStart<'_>,
) -> Result<Vec<(String, String)>, String> {
    let mut attrs = Vec::new();
    for attr in start.attributes() {
        let attr = attr.map_err(|err| format!("invalid XML attribute: {err}"))?;
        let key = std::str::from_utf8(attr.key.as_ref())
            .map_err(|err| format!("invalid XML attribute name: {err}"))?
            .to_string();
        let value = attr
            .unescape_value()
            .map_err(|err| format!("invalid XML attribute value: {err}"))?
            .into_owned();
        attrs.push((key, value));
    }
    Ok(attrs)
}

/// XML requires `name="value"`, but the templates use Angular-style bare
/// booleans such as `<HStack hstretch>`. Normalize those to `hstretch=""`
/// before handing the document to quick-xml.
fn normalize_bare_attributes(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;

    while i < chars.len() {
        if chars[i] != '<' {
            out.push(chars[i]);
            i += 1;
            continue;
        }

        // Comments, declarations, processing instructions and closing tags keep
        // their contents verbatim.
        if i + 1 >= chars.len()
            || matches!(chars[i + 1], '!' | '?' | '/')
        {
            let end = chars[i..]
                .iter()
                .position(|&c| c == '>')
                .map(|offset| i + offset)
                .unwrap_or(chars.len() - 1);
            out.extend(&chars[i..=end]);
            i = end + 1;
            continue;
        }

        out.push('<');
        i += 1;
        let mut first_token = true;
        loop {
            while i < chars.len() && chars[i].is_whitespace() {
                out.push(chars[i]);
                i += 1;
            }
            if i >= chars.len() {
                break;
            }
            if chars[i] == '>' {
                out.push('>');
                i += 1;
                break;
            }
            if chars[i] == '/' {
                out.push('/');
                i += 1;
                if i < chars.len() && chars[i] == '>' {
                    out.push('>');
                    i += 1;
                }
                break;
            }

            let name_start = i;
            while i < chars.len()
                && !chars[i].is_whitespace()
                && !matches!(chars[i], '=' | '>' | '/')
            {
                i += 1;
            }
            out.extend(&chars[name_start..i]);
            while i < chars.len() && chars[i].is_whitespace() {
                out.push(chars[i]);
                i += 1;
            }

            if i < chars.len() && chars[i] == '=' {
                out.push('=');
                i += 1;
                while i < chars.len() && chars[i].is_whitespace() {
                    out.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                    let quote = chars[i];
                    out.push(quote);
                    i += 1;
                    while i < chars.len() {
                        out.push(chars[i]);
                        let done = chars[i] == quote;
                        i += 1;
                        if done {
                            break;
                        }
                    }
                } else {
                    while i < chars.len()
                        && !chars[i].is_whitespace()
                        && !matches!(chars[i], '>' | '/')
                    {
                        out.push(chars[i]);
                        i += 1;
                    }
                }
            } else if !first_token {
                out.push_str("=\"\"");
            }
            first_token = false;
        }
    }

    out
}
