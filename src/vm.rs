//! Executes decoded Pinky instructions on a stack shared by operands and locals.
//!
//! Call frames record where the callee's slots start and where execution resumes.
//! Globals are stored separately.

use std::collections::HashMap;
use std::io::Write;

use crate::bytecode::{Instruction, Op, Value};

/// Starts a fresh VM at instruction zero and flushes `output` on a successful halt.
///
/// # Errors
///
/// Returns an error if execution fails or `output` cannot be written or flushed.
pub fn run(code: &[Instruction], output: &mut impl Write) -> Result<(), String> {
    let mut vm = Vm::default();
    loop {
        let pc = vm.pc;
        let instruction = code
            .get(pc)
            .ok_or_else(|| format!("invalid program counter {pc}"))?;
        vm.pc += 1;
        if vm
            .step(instruction, output)
            .map_err(|err| format!("instruction {pc}: {err}"))?
        {
            return output
                .flush()
                .map_err(|err| format!("flushing output: {err}"));
        }
    }
}

struct Frame {
    base: usize,
    return_pc: usize,
}

#[derive(Default)]
struct Vm {
    pc: usize,
    stack: Vec<Value>,
    globals: HashMap<usize, Value>,
    frames: Vec<Frame>,
}

impl Vm {
    fn base(&self) -> usize {
        self.frames.last().map_or(0, |frame| frame.base)
    }

    /// Removes an operand without crossing into the caller's stack.
    fn pop(&mut self) -> Result<Value, String> {
        if self.stack.len() == self.base() {
            return Err("stack underflow".into());
        }
        self.stack.pop().ok_or_else(|| "stack underflow".into())
    }

    /// Executes one instruction with `pc` already advanced. Returns `true` on halt.
    fn step(&mut self, instruction: &Instruction, output: &mut impl Write) -> Result<bool, String> {
        use Instruction::*;
        match *instruction {
            Push(ref value) => self.stack.push(value.clone()),
            Pop => {
                self.pop()?;
            }
            Apply(op) => {
                let value = self.apply(op)?;
                self.stack.push(value);
            }
            Print(newline) => {
                let value = self.pop()?;
                let result = if newline {
                    writeln!(output, "{value}")
                } else {
                    write!(output, "{value}")
                };
                result.map_err(|err| format!("writing output: {err}"))?;
            }
            LoadGlobal(slot) => {
                let value = self
                    .globals
                    .get(&slot)
                    .ok_or_else(|| format!("uninitialized global slot {slot}"))?;
                self.stack.push(value.clone());
            }
            StoreGlobal(slot) => {
                let value = self.pop()?;
                self.globals.insert(slot, value);
            }
            LoadLocal(slot) => {
                let value = self
                    .base()
                    .checked_add(slot)
                    .and_then(|i| self.stack.get(i))
                    .ok_or_else(|| format!("invalid local slot {slot}"))?;
                self.stack.push(value.clone());
            }
            StoreLocal(slot) => {
                let value = self.pop()?;
                let i = self
                    .base()
                    .checked_add(slot)
                    .ok_or_else(|| format!("invalid local slot {slot}"))?;
                *self
                    .stack
                    .get_mut(i)
                    .ok_or_else(|| format!("invalid local slot {slot}"))? = value;
            }
            Jump(target) => self.pc = target,
            JumpIfZero(target) => {
                if matches!(self.pop()?, Value::Bool(false) | Value::Number(0.0)) {
                    self.pc = target;
                }
            }
            Call { target, argc } => {
                let base = self
                    .stack
                    .len()
                    .checked_sub(argc)
                    .filter(|&i| i >= self.base())
                    .ok_or("not enough arguments on the stack")?;
                self.frames.push(Frame {
                    base,
                    return_pc: self.pc,
                });
                self.pc = target;
            }
            Return => {
                let value = self.pop()?;
                let frame = self.frames.pop().ok_or("return outside a function")?;
                self.stack.truncate(frame.base);
                self.stack.push(value);
                self.pc = frame.return_pc;
            }
            Halt => {
                if !self.frames.is_empty() || !self.stack.is_empty() {
                    return Err("HALT with an unfinished call or values on the stack".into());
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Pops an operator's inputs, starting with the rightmost, and returns its result.
    fn apply(&mut self, op: Op) -> Result<Value, String> {
        use Op::*;
        use Value::*;
        let right = self.pop()?;
        match op {
            Neg => {
                return match right {
                    Number(n) => Ok(Number(-n)),
                    _ => Err("unary '-' requires a number".into()),
                };
            }
            Not => {
                return match right {
                    Bool(b) => Ok(Bool(!b)),
                    _ => Err("'~' requires a boolean".into()),
                };
            }
            ForCheck => {
                let end = self.pop()?;
                let index = self.pop()?;
                return for_loop_should_continue(index, end, right).map(Bool);
            }
            _ => {}
        }

        let left = self.pop()?;
        if matches!(op, Add) && (matches!(left, Text(_)) || matches!(right, Text(_))) {
            return Ok(Text(format!("{left}{right}")));
        }
        match (left, right) {
            (Number(a), Number(b)) => match op {
                Add => Ok(Number(a + b)),
                Sub => Ok(Number(a - b)),
                Mul => Ok(Number(a * b)),
                Div | Mod if b == 0.0 => Err("division or modulo by zero".into()),
                Div => Ok(Number(a / b)),
                Pow => Ok(Number(a.powf(b))),
                Mod => {
                    let remainder = a % b;
                    let adjusted = if remainder != 0.0
                        && remainder.is_sign_negative() != b.is_sign_negative()
                    {
                        remainder + b
                    } else {
                        remainder
                    };
                    Ok(Number(adjusted))
                }
                _ => compare(op, a, b),
            },
            (Text(a), Text(b)) => compare(op, a, b),
            (Bool(a), Bool(b)) => match op {
                And => Ok(Bool(a && b)),
                Or => Ok(Bool(a || b)),
                Eq => Ok(Bool(a == b)),
                Ne => Ok(Bool(a != b)),
                _ => Err(format!("invalid operands for {op:?}")),
            },
            _ => Err(format!("invalid operands for {op:?}")),
        }
    }
}

/// Checks the inclusive loop bound in the direction of `step`.
///
/// Rejects invalid bounds and steps that would leave an active loop stuck.
fn for_loop_should_continue(index: Value, end: Value, step: Value) -> Result<bool, String> {
    let (Value::Number(index), Value::Number(end), Value::Number(step)) = (index, end, step) else {
        return Err("for loop bounds and step must be numbers".into());
    };
    if !index.is_finite() || !end.is_finite() || !step.is_finite() || step == 0.0 {
        return Err("for loop requires finite bounds and a finite nonzero step".into());
    }
    let active = if step > 0.0 {
        index <= end
    } else {
        index >= end
    };
    if active && index + step == index {
        return Err("for loop step is too small to advance the index".into());
    }
    Ok(active)
}

fn compare<T: PartialOrd>(op: Op, a: T, b: T) -> Result<Value, String> {
    Ok(Value::Bool(match op {
        Op::Lt => a < b,
        Op::Le => a <= b,
        Op::Gt => a > b,
        Op::Ge => a >= b,
        Op::Eq => a == b,
        Op::Ne => a != b,
        _ => return Err(format!("invalid operands for {op:?}")),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Instruction::*;
    use Value::*;

    #[test]
    fn executes_calls_with_stack_relative_locals_and_restores_caller_stack() {
        let code = [
            Push(Number(10.0)),
            Push(Number(3.0)),
            Call { target: 6, argc: 1 },
            Apply(Op::Add),
            Print(true),
            Halt,
            LoadLocal(0),
            Push(Number(2.0)),
            Apply(Op::Mul),
            Return,
        ];
        let mut output = Vec::new();
        run(&code, &mut output).unwrap();
        assert_eq!(output, b"16\n");
    }

    #[test]
    fn rejects_instructions_that_cross_stack_or_frame_boundaries() {
        let cases: &[(Vec<Instruction>, &str)] = &[
            (vec![Pop, Halt], "instruction 0: stack underflow"),
            (
                vec![LoadLocal(0), Halt],
                "instruction 0: invalid local slot 0",
            ),
            (
                vec![LoadGlobal(4), Halt],
                "instruction 0: uninitialized global slot 4",
            ),
            (
                vec![Push(Number(1.0)), Return, Halt],
                "instruction 1: return outside a function",
            ),
            (
                vec![Call { target: 2, argc: 1 }, Halt, Return],
                "instruction 0: not enough arguments on the stack",
            ),
            (
                vec![Push(Number(1.0)), Halt],
                "instruction 1: HALT with an unfinished call or values on the stack",
            ),
        ];
        for (code, expected) in cases {
            assert_eq!(run(code, &mut Vec::new()).unwrap_err(), *expected);
        }
    }

    #[test]
    fn checks_inclusive_loop_bounds_and_non_finite_steps() {
        for (index, end, step, expected) in [
            (1.0, 3.0, 1.0, true),
            (3.0, 3.0, 1.0, true),
            (4.0, 3.0, 1.0, false),
            (3.0, 1.0, -1.0, true),
            (1.0, 1.0, -1.0, true),
            (0.0, 1.0, -1.0, false),
        ] {
            assert_eq!(
                for_loop_should_continue(Number(index), Number(end), Number(step)).unwrap(),
                expected
            );
        }
        assert_eq!(
            for_loop_should_continue(Number(1.0), Number(2.0), Number(f64::INFINITY)).unwrap_err(),
            "for loop requires finite bounds and a finite nonzero step"
        );
    }

    #[test]
    fn reports_output_write_and_flush_errors() {
        struct FailingWriter {
            fail_on_flush: bool,
        }
        impl Write for FailingWriter {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.fail_on_flush {
                    Ok(bytes.len())
                } else {
                    Err(std::io::Error::other("write failed"))
                }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::other("flush failed"))
            }
        }
        let code = [Push(Text("hello".into())), Print(false), Halt];
        assert_eq!(
            run(
                &code,
                &mut FailingWriter {
                    fail_on_flush: false
                }
            )
            .unwrap_err(),
            "instruction 1: writing output: write failed"
        );
        assert_eq!(
            run(
                &code,
                &mut FailingWriter {
                    fail_on_flush: true
                }
            )
            .unwrap_err(),
            "flushing output: flush failed"
        );
    }
}
