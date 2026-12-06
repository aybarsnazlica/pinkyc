//! Tokenizes Pinky source into line-numbered tokens.

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Token {
    Number(f64),
    Text(String),
    Ident(String),
    True,
    False,
    If,
    Then,
    Else,
    End,
    While,
    Do,
    For,
    Local,
    Func,
    Ret,
    Print,
    Println,
    And,
    Or,
    Null,
    LeftParen,
    RightParen,
    Comma,
    Assign,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Percent,
    Tilde,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Eof,
}

pub(super) fn lex(source: &str) -> Result<Vec<(Token, usize)>, String> {
    use Token::*;
    let mut chars = source.char_indices().peekable();
    let mut tokens = Vec::new();
    let mut line = 1;
    while let Some((start, ch)) = chars.next() {
        let token_line = line;
        let token = match ch {
            '\n' => {
                line += 1;
                continue;
            }
            ' ' | '\t' | '\r' => continue,
            '-' if chars.next_if(|&(_, c)| c == '-').is_some() => {
                while chars.next_if(|&(_, c)| c != '\n').is_some() {}
                continue;
            }
            '(' => LeftParen,
            ')' => RightParen,
            ',' => Comma,
            ':' if chars.next_if(|&(_, c)| c == '=').is_some() => Assign,
            '+' => Plus,
            '-' => Minus,
            '*' => Star,
            '/' => Slash,
            '^' => Caret,
            '%' => Percent,
            '~' if chars.next_if(|&(_, c)| c == '=').is_some() => Ne,
            '~' => Tilde,
            '<' if chars.next_if(|&(_, c)| c == '=').is_some() => Le,
            '<' => Lt,
            '>' if chars.next_if(|&(_, c)| c == '=').is_some() => Ge,
            '>' => Gt,
            '=' if chars.next_if(|&(_, c)| c == '=').is_some() => Eq,
            '\'' | '"' => {
                let mut text = String::new();
                loop {
                    match chars.next().map(|(_, c)| c) {
                        Some(c) if c == ch => break,
                        Some('\\') => match chars.next().map(|(_, c)| c) {
                            Some('n') => text.push('\n'),
                            Some('r') => text.push('\r'),
                            Some('t') => text.push('\t'),
                            Some('a') => text.push('\x07'),
                            Some('b') => text.push('\x08'),
                            Some('f') => text.push('\x0c'),
                            Some('v') => text.push('\x0b'),
                            Some(c @ ('\\' | '\'' | '"')) => text.push(c),
                            Some('\n') => line += 1,
                            Some(c) => {
                                text.push('\\');
                                text.push(c);
                            }
                            None => return Err(format!("line {token_line}: unterminated string")),
                        },
                        Some(c) => {
                            line += usize::from(c == '\n');
                            text.push(c);
                        }
                        None => return Err(format!("line {token_line}: unterminated string")),
                    }
                }
                Text(text)
            }
            c if c.is_ascii_digit() => {
                let mut dot = false;
                while chars
                    .next_if(|&(i, c)| {
                        if c == '.'
                            && !dot
                            && source.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)
                        {
                            dot = true;
                            true
                        } else {
                            c.is_ascii_digit()
                        }
                    })
                    .is_some()
                {}
                let end = chars.peek().map_or(source.len(), |&(i, _)| i);
                let n = source[start..end]
                    .parse()
                    .map_err(|_| format!("line {line}: invalid number"))?;
                Number(n)
            }
            c if c.is_alphabetic() || c == '_' => {
                while chars
                    .next_if(|&(_, c)| c.is_alphanumeric() || c == '_')
                    .is_some()
                {}
                let end = chars.peek().map_or(source.len(), |&(i, _)| i);
                match &source[start..end] {
                    "true" => True,
                    "false" => False,
                    "if" => If,
                    "then" => Then,
                    "else" => Else,
                    "end" => End,
                    "while" => While,
                    "do" => Do,
                    "for" => For,
                    "local" => Local,
                    "func" => Func,
                    "ret" => Ret,
                    "print" => Print,
                    "println" => Println,
                    "and" => And,
                    "or" => Or,
                    "null" => Null,
                    name => Ident(name.to_owned()),
                }
            }
            _ => return Err(format!("line {line}: unexpected character {ch:?}")),
        };
        tokens.push((token, token_line));
    }
    tokens.push((Eof, line));
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexer_tracks_lines_and_decodes_strings() {
        let tokens = lex("-- comment\ncafé := 'a\\n\\q'\nprintln café").unwrap();
        assert_eq!(
            tokens,
            vec![
                (Token::Ident("café".into()), 2),
                (Token::Assign, 2),
                (Token::Text("a\n\\q".into()), 2),
                (Token::Println, 3),
                (Token::Ident("café".into()), 3),
                (Token::Eof, 3),
            ]
        );
    }
}
