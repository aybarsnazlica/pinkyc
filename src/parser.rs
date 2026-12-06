//! Parses Pinky tokens into statements and expressions.

use crate::ast::{Expr, Stmt};
use crate::bytecode::{Op, Value};
use crate::lexer::{Token, lex};

/// Parses a complete Pinky program.
///
/// # Errors
///
/// Returns a line-numbered diagnostic if tokenization or parsing fails.
pub fn parse(source: &str) -> Result<Vec<Stmt>, String> {
    let mut parser = Parser {
        tokens: lex(source)?.into_iter(),
    };
    let body = parser.block()?;
    parser.expect(Token::Eof)?;
    Ok(body)
}

struct Parser {
    tokens: std::vec::IntoIter<(Token, usize)>,
}

impl Parser {
    fn current(&self) -> &(Token, usize) {
        &self.tokens.as_slice()[0]
    }

    fn peek(&self) -> &Token {
        &self.current().0
    }

    fn take(&mut self) -> (Token, usize) {
        self.tokens
            .next()
            .expect("parser only advances through EOF")
    }

    fn eat(&mut self, expected: &Token) -> bool {
        self.peek() == expected && {
            self.take();
            true
        }
    }

    fn expect(&mut self, expected: Token) -> Result<(), String> {
        if self.eat(&expected) {
            Ok(())
        } else {
            let (found, line) = self.current();
            Err(format!(
                "line {line}: expected {expected:?}, found {found:?}"
            ))
        }
    }

    fn name(&mut self) -> Result<String, String> {
        match self.take() {
            (Token::Ident(name), _) => Ok(name),
            (found, line) => Err(format!("line {line}: expected identifier, found {found:?}")),
        }
    }

    fn list<T>(&mut self, item: impl Fn(&mut Self) -> Result<T, String>) -> Result<Vec<T>, String> {
        let mut items = Vec::new();
        while !self.eat(&Token::RightParen) {
            items.push(item(self)?);
            if self.eat(&Token::RightParen) {
                break;
            }
            self.expect(Token::Comma)?;
        }
        Ok(items)
    }

    fn block(&mut self) -> Result<Vec<Stmt>, String> {
        let mut body = Vec::new();
        while !matches!(self.peek(), Token::End | Token::Else | Token::Eof) {
            body.push(self.statement()?);
        }
        Ok(body)
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        use Token::*;
        let (token, line) = self.take();
        Ok(match token {
            Print | Println => Stmt::Print(self.expr(0)?, token == Println),
            If => {
                let test = self.expr(0)?;
                self.expect(Then)?;
                let yes = self.block()?;
                let no = if self.eat(&Else) {
                    self.block()?
                } else {
                    Vec::new()
                };
                self.expect(End)?;
                Stmt::If(test, yes, no)
            }
            While => {
                let test = self.expr(0)?;
                self.expect(Do)?;
                let body = self.block()?;
                self.expect(End)?;
                Stmt::While(test, body)
            }
            For => {
                let name = self.name()?;
                self.expect(Assign)?;
                let start = self.expr(0)?;
                self.expect(Comma)?;
                let end = self.expr(0)?;
                let step = if self.eat(&Comma) {
                    self.expr(0)?
                } else {
                    Expr::Literal(Value::Number(1.0))
                };
                self.expect(Do)?;
                let body = self.block()?;
                self.expect(End)?;
                Stmt::For {
                    name,
                    start,
                    end,
                    step,
                    body,
                }
            }
            Func => {
                let name = self.name()?;
                self.expect(LeftParen)?;
                let params = self.list(Self::name)?;
                if params.len() > 255 {
                    return Err(format!(
                        "line {line}: functions cannot have more than 255 parameters"
                    ));
                }
                let body = self.block()?;
                self.expect(End)?;
                Stmt::Func {
                    name,
                    params,
                    body,
                    line,
                }
            }
            Ret => Stmt::Return(self.expr(0)?, line),
            Local => {
                let name = self.name()?;
                self.expect(Assign)?;
                Stmt::Assign {
                    name,
                    value: self.expr(0)?,
                    local: true,
                    line,
                }
            }
            Ident(name) if self.eat(&Assign) => Stmt::Assign {
                name,
                value: self.expr(0)?,
                local: false,
                line,
            },
            Ident(name) if self.eat(&LeftParen) => {
                Stmt::Call(Expr::Call(name, self.list(|p| p.expr(0))?, line))
            }
            _ => return Err(format!("line {line}: expected statement, found {token:?}")),
        })
    }

    /// Parses an expression, leaving weaker infix operators for the caller.
    fn expr(&mut self, min_binding: u8) -> Result<Expr, String> {
        use Token::*;
        let (token, line) = self.take();
        let mut left = match token {
            Number(n) => Expr::Literal(Value::Number(n)),
            Text(s) => Expr::Literal(Value::Text(s)),
            True | False => Expr::Literal(Value::Bool(token == True)),
            Ident(name) if self.eat(&LeftParen) => {
                Expr::Call(name, self.list(|p| p.expr(0))?, line)
            }
            Ident(name) => Expr::Var(name, line),
            LeftParen => {
                let inner = self.expr(0)?;
                self.expect(RightParen)?;
                inner
            }
            Plus => self.expr(9)?,
            Minus => Expr::Unary(Op::Neg, Box::new(self.expr(9)?)),
            Tilde => Expr::Unary(Op::Not, Box::new(self.expr(9)?)),
            _ => return Err(format!("line {line}: expected expression, found {token:?}")),
        };
        while let Some((op, lhs, rhs)) = infix(self.peek()) {
            if lhs < min_binding {
                break;
            }
            self.take();
            let right = self.expr(rhs)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
}

/// Returns the operator and its left and right binding powers.
///
/// A higher right binding power makes an operator left-associative; equal
/// powers make exponentiation right-associative.
fn infix(token: &Token) -> Option<(Op, u8, u8)> {
    use Token::*;
    let (op, precedence) = match token {
        Or => (Op::Or, 1),
        And => (Op::And, 2),
        Eq => (Op::Eq, 3),
        Ne => (Op::Ne, 3),
        Lt => (Op::Lt, 4),
        Le => (Op::Le, 4),
        Gt => (Op::Gt, 4),
        Ge => (Op::Ge, 4),
        Plus => (Op::Add, 5),
        Minus => (Op::Sub, 5),
        Star => (Op::Mul, 6),
        Slash => (Op::Div, 6),
        Percent => (Op::Mod, 7),
        Caret => return Some((Op::Pow, 10, 10)),
        _ => return None,
    };
    Some((op, precedence, precedence + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponent_is_right_associative_and_binds_tighter_than_unary_minus() {
        let statements = parse("println -2 ^ 3 ^ 2").unwrap();
        let [Stmt::Print(Expr::Unary(Op::Neg, operand), true)] = statements.as_slice() else {
            panic!("expected negated exponent");
        };
        let Expr::Binary(Op::Pow, left, right) = operand.as_ref() else {
            panic!("expected exponent");
        };
        assert!(matches!(left.as_ref(), Expr::Literal(Value::Number(2.0))));
        assert!(matches!(
            right.as_ref(),
            Expr::Binary(Op::Pow, left, right)
                if matches!(left.as_ref(), Expr::Literal(Value::Number(3.0)))
                    && matches!(right.as_ref(), Expr::Literal(Value::Number(2.0)))
        ));
    }

    #[test]
    fn parser_reports_unexpected_block_terminators_and_missing_arguments() {
        for (source, expected) in [
            ("end", "line 1: expected Eof, found End"),
            (
                "println add(,1)",
                "line 1: expected expression, found Comma",
            ),
            ("println 'abc", "line 1: unterminated string"),
        ] {
            match parse(source) {
                Err(error) => assert_eq!(error, expected, "source: {source}"),
                Ok(_) => panic!("expected an error for {source:?}"),
            }
        }
    }
}
