//! A marked-content sequence made to state another replacement text (14.9.4),
//! everything else its property list says left as it says it.

use tinker_pdf_content::{write_operation, write_token, Token, Tokenizer};
use tinker_pdf_cos::{Dict, Object, PdfString, Resolve};

use super::rewrite::Rewrite;
use super::scope::Scope;
use super::setting::text_string;
use super::EditError;
use crate::DocumentEditor;

/// What a sequence is to state instead of what it does, for an object that
/// stands in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stated {
    /// The object, by its place in the stream.
    pub(super) object: usize,
    /// The text; `None` for none, what is drawn speaking for itself.
    pub(super) text: Option<String>,
}

/// Has the sequence `scope` opens state what `stated` says, by the operator that
/// opens it: its own property list, or a copy of the one it names, which others
/// may name too (14.6.2).
pub(super) fn restate(
    rewrite: &mut Rewrite<'_>,
    scope: usize,
    stated: &Stated,
    editor: &DocumentEditor,
    names: &mut Scope,
) -> Result<(), EditError> {
    let index = stated.object;
    let Some(open) = rewrite.read.scopes.get(scope) else {
        return Err(rewrite.entangled(index));
    };
    let written = rewrite.written(&open.begin);
    let with = match &open.named {
        None => in_place(written, stated.text.as_deref()),
        Some(name) => {
            let list = names.named(editor, b"Properties", name);
            let list = list.map(|list| Resolve::resolve(editor, &list));
            let said = list.as_deref().and_then(Object::as_dict);
            let key = editor.intern(b"ActualText");
            let mut list = Dict::new();
            for (name, value) in said.into_iter().flat_map(Dict::iter) {
                if *name != key {
                    list.insert(*name, value.clone());
                }
            }
            if let Some(text) = &stated.text {
                let text = PdfString::hex(text_string(text));
                list.insert(key, Object::String(text));
            }
            let name = names.bind(editor, b"Properties", name, Object::Dict(list));
            let operands = [Token::Name(open.tag.clone()), Token::Name(name)];
            let mut out = vec![b'\n'];
            write_operation(&mut out, &operands, b"BDC");
            out.pop();
            Some(out)
        }
    };
    let with = with.ok_or_else(|| rewrite.entangled(index))?;
    rewrite.replace(index, open.begin.clone(), with)
}

/// `written`, a `BDC` with its property list, with `text` for its `/ActualText`
/// or without one; `None` where it holds none.
fn in_place(written: &[u8], text: Option<&str>) -> Option<Vec<u8>> {
    let mut tokens = Tokenizer::new(written);
    let mut depth = 0usize;
    // Whether the next token at the top of the list is a key.
    let mut key = true;
    loop {
        let at = tokens.position();
        let token = tokens.next_token()?;
        match token {
            Token::DictOpen | Token::ArrayOpen => {
                depth += 1;
                continue;
            }
            Token::DictClose | Token::ArrayClose => {
                depth = depth.checked_sub(1)?;
                if depth != 1 {
                    continue;
                }
            }
            Token::Name(name) if depth == 1 && key && name == b"ActualText" => {
                let value = tokens.position();
                tokens.next_token()?;
                let end = tokens.position();
                let mut out = written[..at].to_vec();
                if let Some(text) = text {
                    out.extend_from_slice(&written[at..value]);
                    out.push(b' ');
                    write_token(&mut out, &Token::String(text_string(text)));
                }
                out.extend_from_slice(&written[end..]);
                return Some(out);
            }
            _ if depth != 1 => continue,
            _ => {}
        }
        // A value ends, or a key does.
        key = !key;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Only the replacement text of the list itself is written again**: every
    /// other entry stays as it is spelled, one of the same name inside another
    /// dictionary or as a value among them.
    #[test]
    fn a_property_list_keeps_what_else_it_says() {
        let list = b"/Span <</Lang (en) /ActualText (old) /MCID 7>> BDC";
        let said = |text| in_place(list, text).map(|out| String::from_utf8(out).unwrap());
        assert_eq!(
            said(Some("new")).as_deref(),
            Some("/Span <</Lang (en) /ActualText (new) /MCID 7>> BDC")
        );
        assert_eq!(
            said(None).as_deref(),
            Some("/Span <</Lang (en) /MCID 7>> BDC")
        );

        let inside =
            b"/Span <</A <</ActualText (a)>>/B/ActualText/C [/ActualText (b)]/ActualText<6F>>> BDC";
        let out = in_place(inside, Some("n")).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "/Span <</A <</ActualText (a)>>/B/ActualText/C [/ActualText (b)]/ActualText (n)>> BDC"
        );
        assert_eq!(in_place(b"/Span <</MCID 7>> BDC", Some("n")), None);
    }
}
