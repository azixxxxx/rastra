//! GLSL -> WGSL transpiler core shared by the ISF and Shadertoy converters.
//!
//! Handles the common GLSL ES 1.0/3.0 constructs found in ISF `.fs` fragment
//! shaders and Shadertoy `mainImage` paste files: scalar/vector/matrix types,
//! constructors, built-in math functions, control flow, and variable declarations.
//!
//! The transpiler is deliberately conservative: unsupported constructs produce a
//! typed `ImportError::UnsupportedConstruct` rather than silently mis-translating.

use crate::errors::{ImportError, Result};

/// Maximum identifier length to guard against pathological inputs.
const MAX_IDENT_LEN: usize = 128;
/// Maximum nesting depth for braces/parens (recursion safety).
const MAX_NESTING_DEPTH: usize = 64;
/// Maximum consecutive unary operator chain accepted before recursive parsing.
const MAX_UNARY_CHAIN: usize = 64;
/// Maximum bytes scanned while matching one function signature.
const MAX_FN_SIGNATURE_SCAN: usize = 4096;
/// Maximum number of translation passes over the source.
const MAX_TRANSLATION_PASSES: usize = 8;
/// Maximum output size after mod expansion (prevents exponential blowup DoS).
const MAX_EXPANDED_OUTPUT_BYTES: usize = 512 * 1024;

/// A lexical token in GLSL source.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Number(String),
    Punct(char),
    Operator(String),
    Whitespace(String),
    Comment(String),
    Preprocessor(String),
}

/// Tokenize GLSL source into a token stream.
///
/// P1.4 fix: single-line `//` comments preserve their trailing newline as a
/// separate `Whitespace` token so line structure survives rendering.
fn tokenize(source: &str) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    let n = chars.len();

    while i < n {
        let c = chars[i];

        if c.is_whitespace() {
            let start = i;
            while i < n && chars[i].is_whitespace() {
                i += 1;
            }
            tokens.push(Token::Whitespace(chars[start..i].iter().collect()));
            continue;
        }

        // P1.4: line comment — capture comment text, then emit newline separately
        if c == '/' && i + 1 < n && chars[i + 1] == '/' {
            let start = i;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            tokens.push(Token::Comment(chars[start..i].iter().collect()));
            // Preserve the newline that terminated the comment
            if i < n && chars[i] == '\n' {
                tokens.push(Token::Whitespace("\n".into()));
                i += 1;
            }
            continue;
        }

        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            let mut closed = false;
            while i + 1 < n {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err(ImportError::UnbalancedDelimiters(
                    "unclosed block comment".into(),
                ));
            }
            tokens.push(Token::Comment(chars[start..i].iter().collect()));
            continue;
        }

        if c == '#' {
            let start = i;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            tokens.push(Token::Preprocessor(chars[start..i].iter().collect()));
            continue;
        }

        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < n && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            if ident.len() > MAX_IDENT_LEN {
                return Err(ImportError::SafetyLimitExceeded(format!(
                    "identifier too long: {ident}"
                )));
            }
            tokens.push(Token::Ident(ident));
            continue;
        }

        if c.is_ascii_digit() || (c == '.' && i + 1 < n && chars[i + 1].is_ascii_digit()) {
            let start = i;
            while i < n
                && (chars[i].is_ascii_alphanumeric()
                    || chars[i] == '.'
                    || chars[i] == '_'
                    || ((chars[i] == '+' || chars[i] == '-')
                        && i > start
                        && (chars[i - 1] == 'e' || chars[i - 1] == 'E')))
            {
                i += 1;
            }
            tokens.push(Token::Number(chars[start..i].iter().collect()));
            continue;
        }

        if i + 1 < n {
            let two: String = chars[i..=i + 1].iter().collect();
            match two.as_str() {
                "<=" | ">=" | "==" | "!=" | "&&" | "||" | "++" | "--" | "+=" | "-=" | "*="
                | "/=" | "<<" | ">>" => {
                    tokens.push(Token::Operator(two));
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }

        if "(){}[];,:.+-*/%<>=!&|^~?".contains(c) {
            tokens.push(Token::Punct(c));
            i += 1;
            continue;
        }

        return Err(ImportError::UnsupportedConstruct(format!(
            "unexpected character: {c:?}"
        )));
    }

    Ok(tokens)
}

/// Check that braces, parens, and brackets are balanced and properly nested.
fn check_balance(tokens: &[Token]) -> Result<()> {
    let mut stack: Vec<char> = Vec::new();
    let mut unary_chain = 0usize;
    for tok in tokens {
        match tok {
            Token::Punct(c @ ('(' | '{' | '[')) => {
                if stack.len() >= MAX_NESTING_DEPTH {
                    return Err(ImportError::SafetyLimitExceeded(format!(
                        "nesting depth exceeds {MAX_NESTING_DEPTH}"
                    )));
                }
                stack.push(*c);
                unary_chain = 0;
            }
            Token::Punct(c @ (')' | '}' | ']')) => {
                let want = match c {
                    ')' => '(',
                    '}' => '{',
                    _ => '[',
                };
                if stack.pop() != Some(want) {
                    return Err(ImportError::UnbalancedDelimiters(format!(
                        "mismatched closing delimiter '{c}'"
                    )));
                }
                unary_chain = 0;
            }
            Token::Punct('!' | '~' | '-' | '+' | '*' | '&') => {
                unary_chain += 1;
                if unary_chain > MAX_UNARY_CHAIN {
                    return Err(ImportError::SafetyLimitExceeded(format!(
                        "unary operator chain exceeds {MAX_UNARY_CHAIN}"
                    )));
                }
            }
            Token::Operator(op) if op.chars().all(|c| matches!(c, '!' | '~' | '-' | '+' | '*' | '&')) => {
                unary_chain += op.len();
                if unary_chain > MAX_UNARY_CHAIN {
                    return Err(ImportError::SafetyLimitExceeded(format!(
                        "unary operator chain exceeds {MAX_UNARY_CHAIN}"
                    )));
                }
            }
            Token::Whitespace(_) | Token::Comment(_) | Token::Preprocessor(_) => {}
            _ => unary_chain = 0,
        }
    }
    if !stack.is_empty() {
        return Err(ImportError::UnbalancedDelimiters(format!(
            "unclosed delimiters: depth={}",
            stack.len()
        )));
    }
    Ok(())
}

/// Allocation-free delimiter precheck used before signature conversion.
fn quick_balanced_delimiters(source: &str) -> bool {
    let bytes = source.as_bytes();
    let mut stack: Vec<u8> = Vec::with_capacity(MAX_NESTING_DEPTH);
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                return false;
            }
            i += 2;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        match bytes[i] {
            b'(' | b'{' | b'[' => {
                if stack.len() >= MAX_NESTING_DEPTH {
                    return false;
                }
                stack.push(bytes[i]);
            }
            b')' | b'}' | b']' => {
                let want = match bytes[i] {
                    b')' => b'(',
                    b'}' => b'{',
                    _ => b'[',
                };
                if stack.pop() != Some(want) {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    stack.is_empty()
}

/// Map a GLSL type name to its WGSL equivalent.
fn map_type(glsl_ty: &str) -> Option<&'static str> {
    match glsl_ty {
        "float" => Some("f32"),
        "int" => Some("i32"),
        "uint" => Some("u32"),
        "bool" => Some("bool"),
        "vec2" => Some("vec2<f32>"),
        "vec3" => Some("vec3<f32>"),
        "vec4" => Some("vec4<f32>"),
        "ivec2" => Some("vec2<i32>"),
        "ivec3" => Some("vec3<i32>"),
        "ivec4" => Some("vec4<i32>"),
        "uvec2" => Some("vec2<u32>"),
        "uvec3" => Some("vec3<u32>"),
        "uvec4" => Some("vec4<u32>"),
        "bvec2" => Some("vec2<bool>"),
        "bvec3" => Some("vec3<bool>"),
        "bvec4" => Some("vec4<bool>"),
        "mat2" => Some("mat2x2<f32>"),
        "mat3" => Some("mat3x3<f32>"),
        "mat4" => Some("mat4x4<f32>"),
        _ => None,
    }
}

/// Check if a name is a GLSL built-in that maps directly to WGSL.
fn is_direct_builtin(name: &str) -> bool {
    matches!(
        name,
        "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "sinh"
            | "cosh"
            | "tanh"
            | "sqrt"
            | "pow"
            | "exp"
            | "exp2"
            | "log"
            | "log2"
            | "floor"
            | "ceil"
            | "fract"
            | "abs"
            | "sign"
            | "min"
            | "max"
            | "clamp"
            | "mix"
            | "step"
            | "smoothstep"
            | "length"
            | "distance"
            | "dot"
            | "cross"
            | "normalize"
            | "reflect"
            | "refract"
            | "faceforward"
            | "radians"
            | "degrees"
            | "inversesqrt"
    )
}

/// Render tokens back to a source string.
fn render(tokens: &[Token]) -> String {
    let mut out = String::new();
    for tok in tokens {
        match tok {
            Token::Ident(s) | Token::Number(s) | Token::Operator(s) => out.push_str(s),
            Token::Punct(c) => out.push(*c),
            Token::Whitespace(s) => out.push_str(s),
            Token::Comment(s) | Token::Preprocessor(s) => out.push_str(s),
        }
    }
    out
}

/// Find the index of the next non-whitespace, non-comment token at or after `from`.
fn next_non_ws_idx(tokens: &[Token], from: usize) -> Option<usize> {
    tokens
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, t)| !matches!(t, Token::Whitespace(_) | Token::Comment(_)))
        .map(|(idx, _)| idx)
}

/// Find the next non-whitespace, non-comment token.
fn next_non_ws(tokens: &[Token], from: usize) -> Option<&Token> {
    next_non_ws_idx(tokens, from).map(|idx| &tokens[idx])
}

/// Find the previous non-whitespace, non-comment token.
fn prev_non_ws(tokens: &[Token], from: usize) -> Option<&Token> {
    if from == 0 {
        return None;
    }
    tokens[..from]
        .iter()
        .rev()
        .find(|t| !matches!(t, Token::Whitespace(_) | Token::Comment(_)))
}

/// Count arguments in a function call starting at the `(` token index.
fn count_call_args(tokens: &[Token], open_paren_idx: usize) -> usize {
    let mut depth = 0usize;
    let mut args = 0usize;
    let mut has_content = false;
    let mut i = open_paren_idx;

    while i < tokens.len() {
        match &tokens[i] {
            Token::Punct('(') => {
                depth += 1;
                if depth == 1 {
                    has_content = false;
                }
            }
            Token::Punct(')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    if has_content {
                        args += 1;
                    }
                    return args;
                }
            }
            Token::Punct(',') if depth == 1 => {
                args += 1;
                has_content = false;
            }
            Token::Whitespace(_) | Token::Comment(_) => {}
            _ => {
                if depth >= 1 {
                    has_content = true;
                }
            }
        }
        i += 1;
    }
    args
}

/// Single-pass comment-aware, member-access-aware identifier rewriter shared by ISF & Shadertoy.
/// Skips `//` and `/* */` comments, skips identifiers immediately preceded by `.`,
/// and never cascades over previously emitted replacements (`A14-P1-04`).
pub(crate) fn rewrite_identifiers(
    source: &str,
    map: &std::collections::HashMap<&str, String>,
) -> String {
    if map.is_empty() || source.is_empty() {
        return source.to_string();
    }
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let mut prev_sig: Option<u8> = None;

    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            let start = i;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push_str(&source[start..i]);
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push_str(&source[start..i]);
            continue;
        }
        let ch = source[i..].chars().next().unwrap_or('\0');
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c2 = source[i..].chars().next().unwrap_or('\0');
                if c2.is_alphanumeric() || c2 == '_' {
                    i += c2.len_utf8();
                } else {
                    break;
                }
            }
            let ident = &source[start..i];
            if prev_sig != Some(b'.') {
                if let Some(repl) = map.get(ident) {
                    out.push_str(repl);
                } else {
                    out.push_str(ident);
                }
            } else {
                out.push_str(ident);
            }
            prev_sig = Some(b'a');
            continue;
        }
        out.push(ch);
        if !ch.is_whitespace() {
            prev_sig = if ch.is_ascii() {
                Some(ch as u8)
            } else {
                Some(0)
            };
        }
        i += ch.len_utf8();
    }
    out
}

/// Find `void name(...) { ... }` outside comments and string literals.
pub(crate) fn find_function_definition(source: &str, name: &str) -> Option<(usize, usize, usize)> {
    // Reject oversized or unbalanced/deeply nested sources in O(N) before scanning candidates,
    // preventing O(N^2) rescanning on pathological nested `void main() { void main() { ...`.
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES || !quick_balanced_delimiters(source) {
        return None;
    }
    let bytes = source.as_bytes();
    let mut identifiers: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            identifiers.push((start, i));
            continue;
        }
        i += 1;
    }

    for (idx, &(start, end)) in identifiers.iter().enumerate() {
        if &source[start..end] != name {
            continue;
        }
        if idx == 0 || &source[identifiers[idx - 1].0..identifiers[idx - 1].1] != "void" {
            continue;
        }
        let mut pos = end;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'(' {
            continue;
        }
        let mut depth = 0usize;
        while pos < bytes.len() {
            match bytes[pos] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        pos += 1;
                        break;
                    }
                }
                _ => {}
            }
            pos += 1;
        }
        if depth != 0 {
            continue;
        }
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'{' {
            continue;
        }
        let brace_start = pos;
        let line_start = source[..start].rfind('\n').map_or(0, |p| p + 1);
        let mut brace_depth = 0usize;
        while pos < bytes.len() {
            if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'/' {
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
                continue;
            }
            if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
                pos += 2;
                while pos + 1 < bytes.len() && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                    pos += 1;
                }
                pos = (pos + 2).min(bytes.len());
                continue;
            }
            if bytes[pos] == b'"' || bytes[pos] == b'\'' {
                let quote = bytes[pos];
                pos += 1;
                while pos < bytes.len() {
                    if bytes[pos] == b'\\' {
                        pos = (pos + 2).min(bytes.len());
                    } else if bytes[pos] == quote {
                        pos += 1;
                        break;
                    } else {
                        pos += 1;
                    }
                }
                continue;
            }
            match bytes[pos] {
                b'{' => brace_depth += 1,
                b'}' => {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        return Some((line_start, brace_start, pos));
                    }
                }
                _ => {}
            }
            pos += 1;
        }
    }
    None
}

/// Convert GLSL function signatures to WGSL in O(N) time (`A14-P1-03`, `A14-P1-05`).
/// Preserves comments, checks leading identifier boundaries, and handles `void` return types.
pub fn convert_function_signatures(source: &str) -> String {
    // Validate size and structure once before signature conversion. Oversized or malformed input
    // is returned unchanged so the normal transpiler reports the typed error in O(N) time.
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES || !quick_balanced_delimiters(source) {
        return source.to_string();
    }
    let mut result = String::with_capacity(source.len());
    let chars: Vec<char> = source.chars().collect();
    let n = chars.len();
    let mut i = 0usize;

    while i < n {
        // Skip comments verbatim so signatures inside comments are untouched.
        if chars[i] == '/' && i + 1 < n && chars[i + 1] == '/' {
            let start = i;
            i += 2;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            result.extend(&chars[start..i]);
            continue;
        }
        if chars[i] == '/' && i + 1 < n && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < n && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(n);
            result.extend(&chars[start..i]);
            continue;
        }
        // Only try matching at the start of an identifier token (leading word boundary).
        let is_ident_start = chars[i].is_alphabetic() || chars[i] == '_';
        if !is_ident_start {
            let start = i;
            if chars[i].is_whitespace() {
                while i < n && chars[i].is_whitespace() {
                    i += 1;
                }
            } else {
                i += 1;
            }
            result.extend(&chars[start..i]);
            continue;
        }
        if let Some((consumed, replacement)) = try_match_fn_signature(&chars[i..]) {
            result.push_str(&replacement);
            i += consumed;
            continue;
        }
        // Consume the entire identifier run in one jump (O(N), zero quadratic rescanning).
        let start = i;
        while i < n && (chars[i].is_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        result.extend(&chars[start..i]);
    }

    result
}

/// Try to match a GLSL function signature starting directly at the return type identifier.
fn try_match_fn_signature(chars: &[char]) -> Option<(usize, String)> {
    let n = chars.len();
    let mut pos = 0usize;

    // Read return type identifier
    let type_start = pos;
    while pos < n && (chars[pos].is_alphanumeric() || chars[pos] == '_') {
        pos += 1;
    }
    if pos == type_start {
        return None;
    }
    let ret_type: String = chars[type_start..pos].iter().collect();
    let wgsl_ret = if ret_type == "void" {
        ""
    } else {
        map_type(&ret_type)?
    };

    // Skip whitespace
    while pos < n && chars[pos].is_whitespace() {
        pos += 1;
    }

    // Read function name
    let name_start = pos;
    while pos < n && (chars[pos].is_alphanumeric() || chars[pos] == '_') {
        pos += 1;
    }
    if pos == name_start {
        return None;
    }
    let fn_name: String = chars[name_start..pos].iter().collect();

    // Skip whitespace, expect '('
    while pos < n && chars[pos].is_whitespace() {
        pos += 1;
    }
    if pos >= n || chars[pos] != '(' {
        return None;
    }
    pos += 1;

    // Parse parameter list until matching ')'
    let mut params = Vec::new();
    let mut depth = 1;
    let mut param_start = pos;
    while pos < n && depth > 0 {
        if pos - type_start > MAX_FN_SIGNATURE_SCAN {
            return None;
        }
        match chars[pos] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let param_str: String = chars[param_start..pos].iter().collect();
                    if !param_str.trim().is_empty() {
                        params.push(param_str);
                    }
                    pos += 1;
                    break;
                }
            }
            ';' if depth > 0 => return None,
            '{' if depth > 0 => return None,
            ',' if depth == 1 => {
                let param_str: String = chars[param_start..pos].iter().collect();
                params.push(param_str);
                param_start = pos + 1;
            }
            _ => {}
        }
        pos += 1;
    }
    if depth != 0 {
        return None;
    }

    // Skip whitespace, expect '{'
    while pos < n && chars[pos].is_whitespace() {
        pos += 1;
    }
    if pos >= n || chars[pos] != '{' {
        return None;
    }

    // Convert each parameter from "type name" to "name: wgsl_type"
    let mut wgsl_params = Vec::new();
    for param in &params {
        let param = param.trim();
        if param.is_empty() {
            continue;
        }
        let cleaned = param
            .trim_start_matches("const ")
            .trim_start_matches("in ")
            .trim_start_matches("out ")
            .trim_start_matches("inout ");
        let parts: Vec<&str> = cleaned.split_whitespace().collect();
        if parts.len() >= 2 {
            let ptype = parts[0];
            let pname = parts[1..].join("_");
            if let Some(wtype) = map_type(ptype) {
                wgsl_params.push(format!("{pname}: {wtype}"));
            } else {
                wgsl_params.push(cleaned.to_string());
            }
        } else if parts.len() == 1 && parts[0] != "void" {
            wgsl_params.push(parts[0].to_string());
        }
    }

    let mut sig = String::new();
    sig.push_str("fn ");
    sig.push_str(&fn_name);
    sig.push('(');
    sig.push_str(&wgsl_params.join(", "));
    sig.push(')');
    if !wgsl_ret.is_empty() {
        sig.push_str(" -> ");
        sig.push_str(wgsl_ret);
    }
    sig.push_str(" {");

    Some((pos + 1, sig))
}

/// Transpile a GLSL expression/body to WGSL.
///
/// This is the main entry point used by both the ISF and Shadertoy converters.
pub fn transpile_glsl_body(source: &str) -> Result<String> {
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES {
        return Err(ImportError::SourceTooLarge {
            size: source.len(),
            max: crate::errors::MAX_SHADER_SOURCE_BYTES,
        });
    }
    if source.trim().is_empty() {
        return Err(ImportError::EmptySource);
    }

    let tokens = tokenize(source)?;
    check_balance(&tokens)?;

    let mut current = tokens;
    for _ in 0..MAX_TRANSLATION_PASSES {
        let next = translate_pass(&current)?;
        if next == current {
            break;
        }
        current = next;
    }

    Ok(render(&current))
}

/// A single translation pass over the token stream.
///
/// Priority order (first match wins):
/// 1. `const` declarations: `const float PI = 3.14` -> `const PI: f32 = 3.14`
/// 2. Variable declarations: `float x = 1.0` -> `var x: f32 = 1.0`
/// 3. Constructors: `vec3(...)` -> `vec3<f32>(...)`
/// 4. Built-in function remapping: `atan(y,x)` -> `atan2(y,x)`, `mod(x,y)` -> `bp_mod(x,y)`
/// 5. Type annotations in remaining positions (struct fields, fn params)
fn translate_pass(tokens: &[Token]) -> Result<Vec<Token>> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    let n = tokens.len();

    while i < n {
        let tok = &tokens[i];

        if matches!(
            tok,
            Token::Whitespace(_) | Token::Comment(_) | Token::Preprocessor(_)
        ) {
            out.push(tok.clone());
            i += 1;
            continue;
        }

        let Token::Ident(name) = tok else {
            out.push(tok.clone());
            i += 1;
            continue;
        };

        // --- Priority 1: const declarations ---
        if name == "const" {
            let ty_idx = next_non_ws_idx(tokens, i + 1);
            let name_idx = ty_idx.and_then(|ti| next_non_ws_idx(tokens, ti + 1));
            if let (Some(ti), Some(ni)) = (ty_idx, name_idx) {
                if let (Token::Ident(ty_name), Token::Ident(const_name)) =
                    (&tokens[ti], &tokens[ni])
                {
                    if let Some(wgsl_ty) = map_type(ty_name) {
                        out.push(Token::Ident("const".into()));
                        out.push(Token::Whitespace(" ".into()));
                        out.push(Token::Ident(const_name.clone()));
                        out.push(Token::Punct(':'));
                        out.push(Token::Whitespace(" ".into()));
                        out.push(Token::Ident(wgsl_ty.into()));
                        i = ni + 1;
                        continue;
                    }
                }
            }
            out.push(tok.clone());
            i += 1;
            continue;
        }

        // --- Priority 2: variable declarations ---
        if let Some(wgsl_ty) = map_type(name) {
            let next1_idx = next_non_ws_idx(tokens, i + 1);
            let next2_idx = next1_idx.and_then(|n1| next_non_ws_idx(tokens, n1 + 1));

            let next1 = next1_idx.map(|idx| &tokens[idx]);
            let next2 = next2_idx.map(|idx| &tokens[idx]);

            let is_var_decl = match (next1, next2) {
                (Some(Token::Ident(var_name)), Some(Token::Punct(';'))) => {
                    !is_direct_builtin(var_name) && var_name != "main"
                }
                (Some(Token::Ident(var_name)), Some(Token::Punct('='))) => {
                    !is_direct_builtin(var_name) && var_name != "main"
                }
                (Some(Token::Ident(var_name)), Some(Token::Operator(op))) => {
                    op == "=" && !is_direct_builtin(var_name) && var_name != "main"
                }
                _ => false,
            };

            let is_constructor = matches!(next1, Some(Token::Punct('(')));
            let is_fn_def = matches!(
                (next1, next2),
                (Some(Token::Ident(_)), Some(Token::Punct('(')))
            );

            if is_var_decl && !is_constructor && !is_fn_def {
                if let (Some(Token::Ident(var_name)), Some(n1_idx)) = (next1, next1_idx) {
                    out.push(Token::Ident("var".into()));
                    out.push(Token::Whitespace(" ".into()));
                    out.push(Token::Ident(var_name.clone()));
                    out.push(Token::Punct(':'));
                    out.push(Token::Whitespace(" ".into()));
                    out.push(Token::Ident(wgsl_ty.into()));
                    i = n1_idx + 1;
                    continue;
                }
            }

            // --- Priority 3: constructors ---
            if is_constructor {
                out.push(Token::Ident(wgsl_ty.into()));
                i += 1;
                continue;
            }

            // --- Priority 5: type annotations in other positions ---
            let prev = prev_non_ws(tokens, i);
            let is_type_position = matches!(
                prev,
                Some(Token::Punct(':'))
                    | Some(Token::Punct(','))
                    | Some(Token::Punct('{'))
                    | Some(Token::Punct(';'))
            ) || matches!(prev, Some(Token::Operator(op)) if op == "->");

            // Skip if already a WGSL generic type (followed by `<`)
            let already_generic = matches!(next1, Some(Token::Punct('<')));

            if is_type_position && !already_generic {
                out.push(Token::Ident(wgsl_ty.into()));
                i += 1;
                continue;
            }

            if matches!(next1, Some(Token::Ident(_))) && matches!(next2, Some(Token::Punct('('))) {
                out.push(Token::Ident(wgsl_ty.into()));
                i += 1;
                continue;
            }
        }

        // --- Priority 4: built-in function remapping ---
        let next1 = next_non_ws(tokens, i + 1);
        if matches!(next1, Some(Token::Punct('('))) {
            let arg_count = count_call_args(tokens, i + 1);
            match (name.as_str(), arg_count) {
                ("mod", 2) => {
                    out.push(Token::Ident("bp_mod".into()));
                    i += 1;
                    continue;
                }
                ("atan", 2) => {
                    out.push(Token::Ident("atan2".into()));
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }

        out.push(tok.clone());
        i += 1;
    }

    Ok(out)
}

/// Find the first top-level comma in a string (not inside parens).
/// P0.2 fix: uses `char_indices` for UTF-8 safe iteration.
fn find_top_level_comma(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return Some(idx),
            _ => {}
        }
    }
    None
}

/// Expand `bp_mod(x, y)` calls to `((x) - (y) * floor((x) / (y)))` in the source.
///
/// P0.2 fix: UTF-8 safe — uses `char_indices` and `is_char_boundary` instead of
/// raw byte indexing. P1.5 fix: parenthesizes arguments, caps output at 512 KiB,
/// skips `//` and `/* */` comments during scanning.
pub fn expand_mod_calls(wgsl_source: &str) -> String {
    if wgsl_source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES {
        return wgsl_source.to_string();
    }
    let mut current = wgsl_source.to_string();
    for _ in 0..MAX_TRANSLATION_PASSES {
        if !current.contains("bp_mod(") {
            break;
        }
        let next = expand_mod_pass(&current);
        if next == current {
            break;
        }
        if next.len() > MAX_EXPANDED_OUTPUT_BYTES {
            // P1.5: prevent exponential blowup DoS — stop expanding
            break;
        }
        current = next;
    }
    current
}

/// Single pass expanding the leftmost `bp_mod(` call outside comments.
///
/// P0.2 fix: UTF-8 safe byte scanning with `is_char_boundary` checks.
/// P1.5 fix: skips comments, parenthesizes arguments.
fn expand_mod_pass(wgsl_source: &str) -> String {
    let mut result = String::with_capacity(wgsl_source.len());
    let mut i = 0;
    let len = wgsl_source.len();
    let needle = "bp_mod(";

    while i < len {
        // P1.5: skip line comments
        if wgsl_source[i..].starts_with("//") {
            let end = wgsl_source[i..].find('\n').map_or(len, |p| i + p);
            result.push_str(&wgsl_source[i..end]);
            i = end;
            continue;
        }

        // P1.5: skip block comments
        if wgsl_source[i..].starts_with("/*") {
            let end = wgsl_source[i + 2..]
                .find("*/")
                .map_or(len, |p| i + 2 + p + 2);
            result.push_str(&wgsl_source[i..end]);
            i = end;
            continue;
        }

        let before_ok = i == 0
            || !wgsl_source[..i]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if before_ok && wgsl_source[i..].starts_with(needle) {
            let start = i + needle.len();
            let mut depth = 1usize;
            let mut j = start;
            while j < len && depth > 0 {
                if !wgsl_source.is_char_boundary(j) {
                    j += 1;
                    continue;
                }
                match wgsl_source.as_bytes()[j] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 && wgsl_source.is_char_boundary(j) {
                let inner = &wgsl_source[start..j - 1];
                if let Some(comma_pos) = find_top_level_comma(inner) {
                    let arg1 = inner[..comma_pos].trim();
                    let arg2 = inner[comma_pos + 1..].trim();
                    // P1.5: parenthesize arguments for safety
                    result.push_str("((");
                    result.push_str(arg1);
                    result.push_str(") - (");
                    result.push_str(arg2);
                    result.push_str(") * floor((");
                    result.push_str(arg1);
                    result.push_str(") / (");
                    result.push_str(arg2);
                    result.push_str(")))");
                    i = j;
                    continue;
                }
            }
        }

        // P0.2: push char-by-char for UTF-8 safety
        let ch = wgsl_source[i..].chars().next().unwrap_or('\0');
        result.push(ch);
        i += ch.len_utf8();
    }
    result
}

/// WGSL helper functions prelude injected before translated shader bodies.
pub const WGSL_HELPER_PRELUDE: &str = r#"
fn bp_mod(x: f32, y: f32) -> f32 {
    return x - y * floor(x / y);
}
fn bp_mod2(x: vec2<f32>, y: vec2<f32>) -> vec2<f32> {
    return x - y * floor(x / y);
}
fn bp_mod3(x: vec3<f32>, y: vec3<f32>) -> vec3<f32> {
    return x - y * floor(x / y);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_simple() {
        let tokens = tokenize("float x = 1.0;").unwrap();
        assert!(!tokens.is_empty());
    }

    #[test]
    fn tokenize_rejects_bad_char() {
        let result = tokenize("float x = @;");
        assert!(result.is_err());
    }

    #[test]
    fn balance_ok() {
        let tokens = tokenize("void f() { if (true) { return; } }").unwrap();
        assert!(check_balance(&tokens).is_ok());
    }

    #[test]
    fn balance_unclosed() {
        let tokens = tokenize("void f() { ").unwrap();
        assert!(check_balance(&tokens).is_err());
    }

    #[test]
    fn balance_rejects_unary_operator_chain_bomb() {
        for op in ["!", "~", "-", "+", "*", "&"] {
            let source = format!(
                "void main() {{ if ({}{}true) {{ }} }}",
                op.repeat(20_000),
                ""
            );
            let tokens = tokenize(&source).expect("tokenize");
            assert!(matches!(
                check_balance(&tokens),
                Err(ImportError::SafetyLimitExceeded(_))
            ));
        }
        let spaced = format!(
            "void main() {{ if ({}) {{ }} }}",
            vec!["! /* gap */"; 65].join(" ")
        );
        let tokens = tokenize(&spaced).expect("tokenize spaced chain");
        assert!(matches!(
            check_balance(&tokens),
            Err(ImportError::SafetyLimitExceeded(_))
        ));
    }

    #[test]
    fn malformed_signature_storm_is_bounded() {
        let source = "float f(".repeat(500 * 1024 / 8);
        let started = std::time::Instant::now();
        let converted = convert_function_signatures(&source);
        let elapsed = started.elapsed();
        assert_eq!(converted, source);
        println!("malformed signature storm: {elapsed:?}");
        assert!(
            elapsed < std::time::Duration::from_millis(50),
            "signature storm took {elapsed:?}"
        );
    }

    #[test]
    fn map_type_float() {
        assert_eq!(map_type("float"), Some("f32"));
        assert_eq!(map_type("vec3"), Some("vec3<f32>"));
        assert_eq!(map_type("mat4"), Some("mat4x4<f32>"));
        assert_eq!(map_type("unknown"), None);
    }

    #[test]
    fn expand_mod_simple() {
        let input = "var x = bp_mod(a, b);";
        let output = expand_mod_calls(input);
        assert!(
            output.contains("(a) - (b) * floor((a) / (b))"),
            "got: {output}"
        );
    }

    #[test]
    fn expand_mod_nested() {
        let input = "var x = bp_mod(bp_mod(a, b), c);";
        let output = expand_mod_calls(input);
        assert!(!output.contains("bp_mod"), "got: {output}");
    }

    // P0.2 regression: UTF-8 in comments must not panic
    #[test]
    fn expand_mod_utf8_comment() {
        let input = "// привет\nbp_mod(a, b)";
        let output = expand_mod_calls(input);
        assert!(
            output.contains("привет"),
            "UTF-8 comment preserved: {output}"
        );
        assert!(!output.contains("bp_mod("), "bp_mod expanded: {output}");
    }

    // P0.2 regression: UTF-8 before bp_mod must not panic
    #[test]
    fn expand_mod_utf8_prefix() {
        let input = "// €€€\nvar x = bp_mod(a, b);";
        let output = expand_mod_calls(input);
        assert!(output.contains("€€€"), "UTF-8 preserved: {output}");
        assert!(!output.contains("bp_mod("), "bp_mod expanded: {output}");
    }

    // P1.5 regression: bp_mod inside comments must NOT be expanded
    #[test]
    fn expand_mod_skips_line_comment() {
        let input = "// bp_mod(x, y) is a comment\nvar a = bp_mod(1.0, 2.0);";
        let output = expand_mod_calls(input);
        assert!(
            output.contains("// bp_mod(x, y) is a comment"),
            "comment preserved: {output}"
        );
        assert!(
            !output.contains("bp_mod(1.0"),
            "real bp_mod expanded: {output}"
        );
    }

    #[test]
    fn expand_mod_skips_block_comment() {
        let input = "/* bp_mod(x, y) */ var a = bp_mod(1.0, 2.0);";
        let output = expand_mod_calls(input);
        assert!(
            output.contains("/* bp_mod(x, y) */"),
            "block comment preserved: {output}"
        );
        assert!(
            !output.contains("bp_mod(1.0"),
            "real bp_mod expanded: {output}"
        );
    }

    // P1.5 regression: arguments are parenthesized
    #[test]
    fn expand_mod_parenthesized_args() {
        let input = "bp_mod(a + b, c * d)";
        let output = expand_mod_calls(input);
        assert!(
            output.contains("((a + b) - (c * d) * floor((a + b) / (c * d)))"),
            "got: {output}"
        );
    }

    // P1.4 regression: newline after // comment is preserved
    #[test]
    fn tokenize_preserves_newline_after_line_comment() {
        let tokens = tokenize("// comment\nfloat x = 1.0;").unwrap();
        let rendered = render(&tokens);
        assert!(
            rendered.contains("// comment\n") || rendered.contains("// comment \n"),
            "newline preserved: {rendered:?}"
        );
    }

    #[test]
    fn find_comma_top_level() {
        assert_eq!(find_top_level_comma("a, b"), Some(1));
        assert_eq!(find_top_level_comma("f(a, b), c"), Some(7));
        assert_eq!(find_top_level_comma("no_comma"), None);
    }

    #[test]
    fn source_too_large() {
        let big = "x".repeat(crate::errors::MAX_SHADER_SOURCE_BYTES + 1);
        let result = transpile_glsl_body(&big);
        assert!(matches!(result, Err(ImportError::SourceTooLarge { .. })));
    }

    #[test]
    fn empty_source() {
        let result = transpile_glsl_body("   ");
        assert!(matches!(result, Err(ImportError::EmptySource)));
    }

    #[test]
    fn transpile_var_declaration() {
        let result = transpile_glsl_body("float x = 1.0;").unwrap();
        assert!(result.contains("var x: f32"), "got: {result}");
    }

    #[test]
    fn transpile_vec3_constructor() {
        let result = transpile_glsl_body("vec3 c = vec3(1.0, 0.0, 0.0);").unwrap();
        assert!(result.contains("vec3<f32>(1.0, 0.0, 0.0)"), "got: {result}");
    }

    #[test]
    fn transpile_const_declaration() {
        let result = transpile_glsl_body("const float PI = 3.14159;").unwrap();
        assert!(result.contains("const PI: f32"), "got: {result}");
    }

    #[test]
    fn transpile_mod_builtin() {
        let result = transpile_glsl_body("float m = mod(x, y);").unwrap();
        assert!(result.contains("bp_mod"), "got: {result}");
    }

    #[test]
    fn transpile_atan2_builtin() {
        let result = transpile_glsl_body("float a = atan(y, x);").unwrap();
        assert!(result.contains("atan2"), "got: {result}");
    }

    #[test]
    fn find_function_definition_rejects_unbalanced_quadratic_bomb_in_linear_time() {
        let bomb = "void main() { ".repeat(4000);
        assert!(find_function_definition(&bomb, "main").is_none());
    }

    #[test]
    fn public_glsl_helpers_respect_source_size_cap() {
        let big = format!(
            "float f(float x) {{ return bp_mod(x, 1.0); }} {}",
            " ".repeat(crate::errors::MAX_SHADER_SOURCE_BYTES)
        );
        assert_eq!(convert_function_signatures(&big), big);
        assert_eq!(expand_mod_calls(&big), big);
    }
}
