//! Source-line tokens and the expression or array window under the pointer.

/// One token of a C source line. `start` and `end` are character indices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Ident,
    Number,
    String,
    Comment,
    Punct,
    Other,
}

/// What the pointer is asking to inspect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoverHit {
    /// A scalar, member, or single `name[i]` element.
    Expr(String),
    /// An array name, with the subscript expression when the source has one.
    Array { expr: String, index_expr: Option<String> },
}

/// Purpose: Split a source line so the pointer can land on one identifier.
/// Rationale: Hover uses character columns of the monospace galley; comments and strings are tokens so they can be ignored.
/// Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
/// Reference: Req: TP-015, plans/20261231_201952_hover-variable-values.md
pub fn tokenize(line: &str) -> Vec<Token> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            out.push(tok(TokenKind::Comment, i, chars.len(), &chars));
            break;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < chars.len() && !(chars[j] == '*' && chars[j + 1] == '/') {
                j += 1;
            }
            let end = if j + 1 < chars.len() { j + 2 } else { chars.len() };
            out.push(tok(TokenKind::Comment, i, end, &chars));
            i = end;
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            let mut j = i + 1;
            while j < chars.len() {
                if chars[j] == '\\' && j + 1 < chars.len() {
                    j += 2;
                    continue;
                }
                if chars[j] == quote {
                    j += 1;
                    break;
                }
                j += 1;
            }
            out.push(tok(TokenKind::String, i, j, &chars));
            i = j;
            continue;
        }
        if is_ident_start(c) {
            let mut j = i + 1;
            while j < chars.len() && is_ident_continue(chars[j]) {
                j += 1;
            }
            out.push(tok(TokenKind::Ident, i, j, &chars));
            i = j;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_hexdigit() || chars[j] == 'x' || chars[j] == 'X') {
                j += 1;
            }
            out.push(tok(TokenKind::Number, i, j, &chars));
            i = j;
            continue;
        }
        if c == '-' && i + 1 < chars.len() && chars[i + 1] == '>' {
            out.push(tok(TokenKind::Punct, i, i + 2, &chars));
            i += 2;
            continue;
        }
        let kind = if "()[]{}.,;:*&+-/%=<>!|^~?".contains(c) { TokenKind::Punct } else { TokenKind::Other };
        out.push(tok(kind, i, i + 1, &chars));
        i += 1;
    }
    out
}

fn tok(kind: TokenKind, start: usize, end: usize, chars: &[char]) -> Token {
    Token { kind, start, end, text: chars[start..end].iter().collect() }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Token whose character range contains `col`.
pub fn token_at(tokens: &[Token], col: usize) -> Option<usize> {
    tokens.iter().position(|t| col >= t.start && col < t.end)
}

/// Purpose: Choose the expression or array window for the token under the pointer.
/// Rationale: The array name opens the window; the subscript shows one element; an index identifier shows that identifier.
/// Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
/// Reference: Req: TP-015, plans/20261231_201952_hover-variable-values.md
pub fn hover_at(line: &str, col: usize) -> Option<HoverHit> {
    let tokens = tokenize(line);
    let ti = token_at(&tokens, col)?;
    let t = &tokens[ti];
    if matches!(t.kind, TokenKind::Comment | TokenKind::String | TokenKind::Other) {
        return None;
    }
    if t.kind == TokenKind::Ident {
        if inside_subscript(&tokens, ti) {
            return Some(HoverHit::Expr(t.text.clone()));
        }
        let (lo, hi) = grow(&tokens, ti);
        let expr = slice_tokens(line, &tokens, lo, hi);
        if tokens.get(ti + 1).is_some_and(|n| n.text == "[") {
            let index_expr = subscript_text(&tokens, ti + 1).map(|(a, b)| slice_tokens(line, &tokens, a, b));
            let array_expr = slice_tokens(line, &tokens, lo, ti);
            return Some(HoverHit::Array { expr: array_expr, index_expr });
        }
        if expr.is_empty() {
            return None;
        }
        // A bare identifier may still be an array; the inspect reply decides.
        if lo == ti && hi == ti {
            return Some(HoverHit::Array { expr, index_expr: None });
        }
        return Some(HoverHit::Expr(expr));
    }
    if t.text == "[" || t.text == "]" {
        let open = if t.text == "[" { Some(ti) } else { matching_open(&tokens, ti) };
        if let Some(open) = open {
            if open > 0 && tokens[open - 1].kind == TokenKind::Ident {
                let name_i = open - 1;
                let (lo, _) = grow_left(&tokens, name_i);
                let close = matching_close(&tokens, open).unwrap_or(ti);
                return Some(HoverHit::Expr(slice_tokens(line, &tokens, lo, close)));
            }
        }
    }
    None
}

fn inside_subscript(tokens: &[Token], ti: usize) -> bool {
    enclosing_open(tokens, ti).is_some()
}

fn enclosing_open(tokens: &[Token], ti: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in (0..ti).rev() {
        if tokens[i].text == "]" {
            depth += 1;
        } else if tokens[i].text == "[" {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

fn matching_close(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in open..tokens.len() {
        if tokens[i].text == "[" {
            depth += 1;
        } else if tokens[i].text == "]" {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn subscript_text(tokens: &[Token], open: usize) -> Option<(usize, usize)> {
    let close = matching_close(tokens, open)?;
    if close == open + 1 {
        return None;
    }
    Some((open + 1, close - 1))
}

fn grow(tokens: &[Token], ident: usize) -> (usize, usize) {
    let (lo, _) = grow_left(tokens, ident);
    let hi = grow_right(tokens, ident);
    (lo, hi)
}

fn grow_left(tokens: &[Token], ident: usize) -> (usize, usize) {
    let mut lo = ident;
    loop {
        if lo >= 2 && tokens[lo - 1].text == "." && tokens[lo - 2].kind == TokenKind::Ident {
            lo -= 2;
            continue;
        }
        if lo >= 2 && tokens[lo - 1].text == "->" && tokens[lo - 2].kind == TokenKind::Ident {
            lo -= 2;
            continue;
        }
        if lo >= 1 && tokens[lo - 1].text == "]" {
            if let Some(open) = matching_open(tokens, lo - 1) {
                if open > 0 && tokens[open - 1].kind == TokenKind::Ident {
                    lo = open - 1;
                    continue;
                }
            }
        }
        break;
    }
    (lo, ident)
}

fn matching_open(tokens: &[Token], close: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in (0..=close).rev() {
        if tokens[i].text == "]" {
            depth += 1;
        } else if tokens[i].text == "[" {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn grow_right(tokens: &[Token], ident: usize) -> usize {
    let mut hi = ident;
    loop {
        if hi + 2 < tokens.len() && tokens[hi + 1].text == "." && tokens[hi + 2].kind == TokenKind::Ident {
            hi += 2;
            continue;
        }
        if hi + 2 < tokens.len() && tokens[hi + 1].text == "->" && tokens[hi + 2].kind == TokenKind::Ident {
            hi += 2;
            continue;
        }
        if hi + 1 < tokens.len() && tokens[hi + 1].text == "[" {
            if let Some(close) = matching_close(tokens, hi + 1) {
                hi = close;
                continue;
            }
        }
        break;
    }
    hi
}

fn slice_tokens(line: &str, tokens: &[Token], lo: usize, hi: usize) -> String {
    if lo > hi || hi >= tokens.len() {
        return String::new();
    }
    let chars: Vec<char> = line.chars().collect();
    let start = tokens[lo].start;
    let end = tokens[hi].end;
    chars[start..end].iter().collect::<String>().replace(' ', "")
}

/// Inclusive start and exclusive end of an array window, clamped to `len`.
/// Purpose: Keep the hovered index inside the array when listing neighbours.
/// Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
/// Reference: Req: TP-015, plans/20261231_201952_hover-variable-values.md
pub fn window_bounds(len: usize, center: i64, span: usize, has_index: bool) -> (usize, usize, Option<usize>) {
    if len == 0 {
        return (0, 0, None);
    }
    if !has_index {
        let end = (span.saturating_mul(2) + 1).min(len);
        return (0, end, None);
    }
    let c = center.clamp(0, (len as i64) - 1) as usize;
    let start = c.saturating_sub(span);
    let end = (c + span + 1).min(len);
    (start, end, Some(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: Verify identifiers are found and comments and strings are separate tokens.
    /// Reference: Req: TP-015, plans/20261231_201952_hover-variable-values.md
    #[test]
    fn tokenize_skips_comments_and_strings() {
        let toks = tokenize("buf[i] = \"x\"; // buf");
        let kinds: Vec<_> = toks.iter().map(|t| (t.kind, t.text.as_str())).collect();
        assert!(kinds.contains(&(TokenKind::Ident, "buf")));
        assert!(kinds.contains(&(TokenKind::Ident, "i")));
        assert!(kinds.iter().any(|(k, t)| *k == TokenKind::String && *t == "\"x\""));
        assert!(kinds.iter().any(|(k, _)| *k == TokenKind::Comment));
        assert_eq!(hover_at("buf[i] = \"x\"; // buf", 20), None);
    }

    /// Purpose: Verify compound expressions grow across members and subscripts.
    /// Reference: Req: TP-015, plans/20261231_201952_hover-variable-values.md
    #[test]
    fn grow_compound_and_array_name() {
        let line = "    SIUL2.GPDO[LED_RED_PIN].R ^= 1;";
        let col = line.find("SIUL2").unwrap();
        assert_eq!(hover_at(line, col), Some(HoverHit::Expr("SIUL2.GPDO[LED_RED_PIN].R".into())));
        let g = line.find("GPDO").unwrap();
        assert_eq!(
            hover_at(line, g),
            Some(HoverHit::Array { expr: "SIUL2.GPDO".into(), index_expr: Some("LED_RED_PIN".into()) })
        );
        let pin = line.find("LED_RED_PIN").unwrap();
        assert_eq!(hover_at(line, pin), Some(HoverHit::Expr("LED_RED_PIN".into())));
        let line2 = "buf[i] = 1;";
        assert_eq!(
            hover_at(line2, 0),
            Some(HoverHit::Array { expr: "buf".into(), index_expr: Some("i".into()) })
        );
        assert_eq!(hover_at(line2, 3), Some(HoverHit::Expr("buf[i]".into())));
        assert_eq!(hover_at(line2, 4), Some(HoverHit::Expr("i".into())));
        assert_eq!(hover_at(line2, 5), Some(HoverHit::Expr("buf[i]".into())));
        assert_eq!(hover_at("status->x = 1;", 0), Some(HoverHit::Expr("status->x".into())));
    }

    /// Purpose: Verify the array window clamps and highlights the centre index.
    /// Reference: Req: TP-015, plans/20261231_201952_hover-variable-values.md
    #[test]
    fn array_window_clamps() {
        assert_eq!(window_bounds(20, 0, 5, false), (0, 11, None));
        assert_eq!(window_bounds(20, 10, 5, true), (5, 16, Some(10)));
        assert_eq!(window_bounds(8, 1, 5, true), (0, 7, Some(1)));
        assert_eq!(window_bounds(4, 3, 5, true), (0, 4, Some(3)));
        assert_eq!(window_bounds(0, 0, 5, true), (0, 0, None));
    }
}
