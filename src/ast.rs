//! Syntax tree nodes for Pinky statements and expressions.

use crate::bytecode::{Op, Value};

pub enum Expr {
    Literal(Value),
    Var(String, usize),
    Call(String, Vec<Self>, usize),
    Unary(Op, Box<Self>),
    Binary(Op, Box<Self>, Box<Self>),
}

pub enum Stmt {
    Assign {
        name: String,
        value: Expr,
        local: bool,
        line: usize,
    },
    Print(Expr, bool),
    If(Expr, Vec<Self>, Vec<Self>),
    While(Expr, Vec<Self>),
    For {
        name: String,
        start: Expr,
        end: Expr,
        step: Expr,
        body: Vec<Self>,
    },
    Func {
        name: String,
        params: Vec<String>,
        body: Vec<Self>,
        line: usize,
    },
    Return(Expr, usize),
    Call(Expr),
}
