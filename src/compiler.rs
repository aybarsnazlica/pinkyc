//! Lowers Pinky syntax into stack instructions, resolving variable slots and jump targets.

use std::collections::HashMap;

use crate::ast::{Expr, Stmt};
use crate::bytecode::{Instruction, Op, Value};
use crate::parser;

/// Compiles a complete source program into instructions ending in `Halt`.
///
/// # Errors
///
/// Returns a source diagnostic for invalid syntax or unresolved or invalid declarations.
pub fn compile(source: &str) -> Result<Vec<Instruction>, String> {
    let statements = parser::parse(source)?;
    let mut compiler = Compiler::default();
    compiler.statements(&statements)?;
    compiler.emit(Instruction::Halt);
    Ok(compiler.code)
}

#[derive(Default)]
struct Compiler<'a> {
    code: Vec<Instruction>,
    globals: HashMap<&'a str, usize>,
    locals: Vec<Option<&'a str>>,
    depth: usize,
    functions: HashMap<&'a str, (usize, usize)>,
    in_function: bool,
}

#[derive(Clone, Copy)]
enum Slot {
    Global(usize),
    Local(usize),
}

impl Slot {
    fn load(self) -> Instruction {
        match self {
            Self::Global(i) => Instruction::LoadGlobal(i),
            Self::Local(i) => Instruction::LoadLocal(i),
        }
    }

    fn store(self) -> Instruction {
        match self {
            Self::Global(i) => Instruction::StoreGlobal(i),
            Self::Local(i) => Instruction::StoreLocal(i),
        }
    }
}

impl<'a> Compiler<'a> {
    fn emit(&mut self, instruction: Instruction) -> usize {
        let index = self.code.len();
        self.code.push(instruction);
        index
    }

    /// Points a previously emitted jump at the next instruction to be emitted.
    fn patch_jump(&mut self, index: usize) {
        let target = self.code.len();
        match &mut self.code[index] {
            Instruction::Jump(addr) | Instruction::JumpIfZero(addr) => *addr = target,
            _ => unreachable!("only jumps need patching"),
        }
    }

    fn slot(&self, name: &str) -> Option<Slot> {
        self.locals
            .iter()
            .rposition(|&local| local == Some(name))
            .map(Slot::Local)
            .or_else(|| self.globals.get(name).copied().map(Slot::Global))
    }

    /// Records a value already on the stack as a local slot; `None` is a hidden temporary.
    fn local(&mut self, name: Option<&'a str>) -> usize {
        let slot = self.locals.len();
        self.locals.push(name);
        slot
    }

    fn drop_locals(&mut self, keep: usize) {
        for _ in keep..self.locals.len() {
            self.emit(Instruction::Pop);
        }
        self.locals.truncate(keep);
    }

    /// Compiles a block and emits cleanup for the locals it introduces.
    fn scoped(&mut self, statements: &'a [Stmt]) -> Result<(), String> {
        let keep = self.locals.len();
        self.depth += 1;
        self.statements(statements)?;
        self.drop_locals(keep);
        self.depth -= 1;
        Ok(())
    }

    fn statements(&mut self, statements: &'a [Stmt]) -> Result<(), String> {
        for statement in statements {
            self.statement(statement)?;
        }
        Ok(())
    }

    fn statement(&mut self, statement: &'a Stmt) -> Result<(), String> {
        use Instruction::*;
        match statement {
            Stmt::Assign {
                name,
                value,
                local,
                line,
            } => {
                if *local && self.depth == 0 {
                    return Err(format!(
                        "line {line}: 'local' cannot be used in the global scope"
                    ));
                }
                self.expression(value)?;
                if *local {
                    self.local(Some(name));
                } else if let Some(slot) = self.slot(name) {
                    self.emit(slot.store());
                } else if self.depth != 0 {
                    self.local(Some(name));
                } else {
                    let slot = self.globals.len();
                    self.globals.insert(name, slot);
                    self.emit(StoreGlobal(slot));
                }
            }
            Stmt::Print(value, newline) => {
                self.expression(value)?;
                self.emit(Print(*newline));
            }
            Stmt::If(test, yes, no) => {
                self.expression(test)?;
                let otherwise = self.emit(JumpIfZero(0));
                self.scoped(yes)?;
                let done = self.emit(Jump(0));
                self.patch_jump(otherwise);
                self.scoped(no)?;
                self.patch_jump(done);
            }
            Stmt::While(test, body) => {
                let start = self.code.len();
                self.expression(test)?;
                let done = self.emit(JumpIfZero(0));
                self.scoped(body)?;
                self.emit(Jump(start));
                self.patch_jump(done);
            }
            Stmt::For {
                name,
                start,
                end,
                step,
                body,
            } => {
                let keep = self.locals.len();
                self.expression(start)?;
                let index = self.local(Some(name));
                self.expression(end)?;
                let limit = self.local(None);
                self.expression(step)?;
                let stride = self.local(None);

                let test = self.code.len();
                self.emit(LoadLocal(index));
                self.emit(LoadLocal(limit));
                self.emit(LoadLocal(stride));
                self.emit(Apply(Op::ForCheck));
                let done = self.emit(JumpIfZero(0));
                self.scoped(body)?;
                self.emit(LoadLocal(index));
                self.emit(LoadLocal(stride));
                self.emit(Apply(Op::Add));
                self.emit(StoreLocal(index));
                self.emit(Jump(test));
                self.patch_jump(done);
                self.drop_locals(keep);
            }
            Stmt::Func {
                name,
                params,
                body,
                line,
            } => {
                if self.depth != 0 {
                    return Err(format!(
                        "line {line}: functions must be declared at global scope"
                    ));
                }
                if self.functions.contains_key(name.as_str())
                    || self.globals.contains_key(name.as_str())
                {
                    return Err(format!("line {line}: {name:?} is already defined"));
                }
                let skip = self.emit(Jump(0));
                self.functions.insert(name, (self.code.len(), params.len()));
                self.locals
                    .extend(params.iter().map(|param| Some(param.as_str())));
                self.in_function = true;
                self.scoped(body)?;
                self.in_function = false;
                self.locals.clear();
                self.emit(Push(Value::Number(0.0)));
                self.emit(Return);
                self.patch_jump(skip);
            }
            Stmt::Return(value, line) => {
                if !self.in_function {
                    return Err(format!("line {line}: 'ret' can only be used in a function"));
                }
                self.expression(value)?;
                self.emit(Return);
            }
            Stmt::Call(call) => {
                self.expression(call)?;
                self.emit(Pop);
            }
        }
        Ok(())
    }

    fn expression(&mut self, expression: &Expr) -> Result<(), String> {
        use Instruction::*;
        match expression {
            Expr::Literal(value) => {
                self.emit(Push(value.clone()));
            }
            Expr::Var(name, line) => {
                let slot = self
                    .slot(name)
                    .ok_or_else(|| format!("line {line}: variable {name:?} is not defined"))?;
                self.emit(slot.load());
            }
            Expr::Call(name, args, line) => {
                let &(target, argc) = self
                    .functions
                    .get(name.as_str())
                    .ok_or_else(|| format!("line {line}: function {name:?} is not declared"))?;
                if args.len() != argc {
                    return Err(format!(
                        "line {line}: {name:?} expects {argc} arguments, got {}",
                        args.len()
                    ));
                }
                for arg in args {
                    self.expression(arg)?;
                }
                self.emit(Call { target, argc });
            }
            Expr::Unary(op, operand) => {
                self.expression(operand)?;
                self.emit(Apply(*op));
            }
            Expr::Binary(op, left, right) => {
                self.expression(left)?;
                self.expression(right)?;
                self.emit(Apply(*op));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm;

    fn execute(source: &str) -> String {
        let code = compile(source).unwrap();
        let mut output = Vec::new();
        vm::run(&code, &mut output).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn nested_local_shadowing_restores_outer_bindings() {
        let source = r#"
            x := 10
            if true then
              local x := 20
              if true then
                local x := 30
                println x
              end
              println x
            end
            println x
        "#;
        assert_eq!(execute(source), "30\n20\n10\n");
    }

    #[test]
    fn nested_recursive_calls_preserve_caller_locals() {
        let source = r#"
            func sum(n)
              if n <= 0 then ret 0 end
              local saved := n * 2
              ret saved + sum(n - 1)
            end
            println sum(3)
        "#;
        assert_eq!(execute(source), "12\n");
    }

    #[test]
    fn reports_invalid_function_declarations_and_calls() {
        for (source, expected) in [
            (
                "if true then func f() end end",
                "functions must be declared at global scope",
            ),
            ("func f() end func f() end", "\"f\" is already defined"),
            ("missing()", "function \"missing\" is not declared"),
            ("func f(x) end f()", "\"f\" expects 1 arguments, got 0"),
        ] {
            let error = compile(source).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}
