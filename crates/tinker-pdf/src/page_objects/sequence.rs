//! A marked-content sequence made to say something else of what stands in it,
//! everything else its property list says left as it says it.

use std::ops::Range;

use tinker_pdf_content::{write_operation, write_token, Token, Tokenizer};
use tinker_pdf_cos::{Dict, Name, Object, PdfString, Resolve};

use super::rewrite::Rewrite;
use super::scope::Scope;
use super::setting::text_string;
use super::statements::Says;
use super::EditError;
use crate::DocumentEditor;

/// What a sequence is to say instead of what it does, for an object that
/// stands in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stated {
    /// The object, by its place in the stream.
    pub(super) object: usize,
    pub(super) says: Says,
}

/// Has the sequence `scope` opens say what `stated` has for it, by the operator
/// that opens it: its own property list, or a copy of the one it names, which
/// others may name too (14.6.2).
pub(super) fn restate(
    rewrite: &mut Rewrite<'_>,
    scope: usize,
    stated: &Stated,
    editor: &DocumentEditor,
    names: &mut Scope,
) -> Result<(), EditError> {
    let Stated {
        object: index,
        says,
    } = stated;
    let index = *index;
    let Some(open) = rewrite.read.scopes.get(scope) else {
        return Err(rewrite.entangled(index));
    };
    let written = rewrite.written(&open.begin);
    let with = match &open.named {
        None => in_place(written, says),
        Some(name) => {
            let list = names.named(editor, b"Properties", name);
            let list = list.map(|list| Resolve::resolve(editor, &list));
            let said = list.as_deref().and_then(Object::as_dict);
            let says = says.iter();
            let says = says.map(|(key, text)| (editor.intern(key.name()), text));
            let says: Vec<(Name, &Option<String>)> = says.collect();
            let mut list = Dict::new();
            for (name, value) in said.into_iter().flat_map(Dict::iter) {
                if says.iter().all(|(key, _)| key != name) {
                    list.insert(*name, value.clone());
                }
            }
            for (key, text) in says {
                if let Some(text) = text {
                    let text = PdfString::hex(text_string(text));
                    list.insert(key, Object::String(text));
                }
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
    rewrite.begin(scope, index, with)
}

/// `written`, a `BDC` with its property list, with what `says` has for its entries, or
/// without those it has nothing for; `None` where it holds none of them.
fn in_place(written: &[u8], says: &Says) -> Option<Vec<u8>> {
    let mut tokens = Tokenizer::new(written);
    let mut out: Vec<u8> = Vec::with_capacity(written.len());
    // Up to where that has what is written.
    let mut done = 0;
    let mut depth = 0usize;
    // Where the last key at the top of the list is, whose value comes next, and what is
    // to stand for that.
    let mut key: Option<(Range<usize>, Option<&Option<String>>)> = None;
    let mut is_other = false;
    loop {
        let at = tokens.position();
        let Some(token) = tokens.next_token() else {
            break;
        };
        match token {
            Token::DictOpen | Token::ArrayOpen => depth += 1,
            Token::DictClose | Token::ArrayClose => depth = depth.checked_sub(1)?,
            Token::Name(name) if depth == 1 && key.is_none() => {
                let own = says.iter().find(|(key, _)| key.name() == name);
                key = Some((at..tokens.position(), own.map(|(_, text)| text)));
                continue;
            }
            _ => {}
        }
        // A value ends.
        if let Some((name, Some(text))) = key.take_if(|_| depth == 1) {
            match text {
                Some(text) => {
                    out.extend_from_slice(&written[done..name.end]);
                    out.push(b' ');
                    write_token(&mut out, &Token::String(text_string(text)));
                }
                None => out.extend_from_slice(&written[done..name.start]),
            }
            done = tokens.position();
            is_other = true;
        }
    }
    out.extend_from_slice(&written[done..]);
    is_other.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::super::statements::Key;
    use super::*;

    /// **Only what the list itself says of the text is written again**: every
    /// other entry stays as it is spelled, one of the same name inside another
    /// dictionary or as a value among them.
    #[test]
    fn a_property_list_keeps_what_else_it_says() {
        let said = |list: &[u8], says: &[(Key, Option<&str>)]| {
            let says = says.iter();
            let says = says.map(|(key, text)| (*key, text.map(str::to_owned)));
            let out = in_place(list, &says.collect())?;
            Some(String::from_utf8(out).expect("ASCII"))
        };
        let list = b"/Span <</Lang (en) /ActualText (old) /MCID 7>> BDC";
        assert_eq!(
            said(list, &[(Key::ActualText, Some("new"))]).as_deref(),
            Some("/Span <</Lang (en) /ActualText (new) /MCID 7>> BDC")
        );
        assert_eq!(
            said(list, &[(Key::ActualText, None)]).as_deref(),
            Some("/Span <</Lang (en) /MCID 7>> BDC")
        );

        let inside =
            b"/Span <</A <</ActualText (a)>>/B/ActualText/C [/ActualText (b)]/ActualText<6F>>> BDC";
        assert_eq!(
            said(inside, &[(Key::ActualText, Some("n"))]).as_deref(),
            Some("/Span <</A <</ActualText (a)>>/B/ActualText/C [/ActualText (b)]/ActualText (n)>> BDC")
        );
        assert_eq!(
            said(b"/Span <</MCID 7>> BDC", &[(Key::ActualText, Some("n"))]),
            None
        );

        // Several of them, one written twice and one with a value that is no text.
        let both = b"/Span<</E(a)/ActualText[/E(b)]/Alt(c)/MCID 7/E(d)>>BDC";
        let says = [
            (Key::ActualText, Some("n")),
            (Key::Expansion, None),
            (Key::Description, Some("m")),
        ];
        assert_eq!(
            said(both, &says).as_deref(),
            Some("/Span<</ActualText (n)/Alt (m)/MCID 7>>BDC")
        );
    }
}
