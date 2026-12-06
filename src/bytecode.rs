//! Runtime values, VM instructions, and the versioned binary `.pbc` codec.
//!
//! Jump and call operands address decoded instruction indices, not byte offsets.

use std::fmt;

const HEADER: &[u8] = b"PBC\0\x01";

#[derive(Clone, Debug)]
pub enum Value {
    Number(f64),
    Bool(bool),
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(n) if *n == 0.0 => f.write_str("0"),
            Self::Number(n) => write!(f, "{n}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Text(s) => f.write_str(s),
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub enum Op {
    Add = 32,
    Sub,
    Mul,
    Div,
    Pow,
    Mod,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
    Neg,
    Not,
    ForCheck,
}

impl Op {
    const ALL: [Self; 17] = [
        Self::Add,
        Self::Sub,
        Self::Mul,
        Self::Div,
        Self::Pow,
        Self::Mod,
        Self::Lt,
        Self::Le,
        Self::Gt,
        Self::Ge,
        Self::Eq,
        Self::Ne,
        Self::And,
        Self::Or,
        Self::Neg,
        Self::Not,
        Self::ForCheck,
    ];
}

#[derive(Debug)]
pub enum Instruction {
    Push(Value),
    Pop,
    Apply(Op),
    Print(bool),
    LoadGlobal(usize),
    StoreGlobal(usize),
    LoadLocal(usize),
    StoreLocal(usize),
    Jump(usize),
    JumpIfZero(usize),
    Call { target: usize, argc: usize },
    Return,
    Halt,
}

fn put_index(out: &mut Vec<u8>, index: usize) -> Result<(), String> {
    let index = u32::try_from(index).map_err(|_| "bytecode operand exceeds 32 bits")?;
    out.extend(index.to_le_bytes());
    Ok(())
}

/// Serializes instructions to `.pbc` bytes, including the version header.
///
/// # Errors
///
/// Returns an error if an operand or string length exceeds the format's 32-bit field.
pub fn encode(code: &[Instruction]) -> Result<Vec<u8>, String> {
    use Instruction::*;
    let mut out = HEADER.to_vec();
    for instruction in code {
        let (tag, operand) = match instruction {
            Halt => (0, None),
            Push(Value::Number(n)) => {
                out.push(1);
                out.extend(n.to_le_bytes());
                continue;
            }
            Push(Value::Bool(false)) => (2, None),
            Push(Value::Bool(true)) => (3, None),
            Push(Value::Text(s)) => {
                out.push(4);
                put_index(&mut out, s.len())?;
                out.extend(s.as_bytes());
                continue;
            }
            Pop => (5, None),
            Print(false) => (6, None),
            Print(true) => (7, None),
            LoadGlobal(slot) => (8, Some(*slot)),
            StoreGlobal(slot) => (9, Some(*slot)),
            LoadLocal(slot) => (10, Some(*slot)),
            StoreLocal(slot) => (11, Some(*slot)),
            Jump(target) => (12, Some(*target)),
            JumpIfZero(target) => (13, Some(*target)),
            Call { target, argc } => {
                out.push(14);
                put_index(&mut out, *target)?;
                put_index(&mut out, *argc)?;
                continue;
            }
            Return => (15, None),
            Apply(op) => (*op as u8, None),
        };
        out.push(tag);
        if let Some(operand) = operand {
            put_index(&mut out, operand)?;
        }
    }
    Ok(out)
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], String> {
    let (head, tail) = input
        .split_at_checked(len)
        .ok_or("truncated bytecode operand")?;
    *input = tail;
    Ok(head)
}

fn read_index(input: &mut &[u8]) -> Result<usize, String> {
    let bytes: [u8; 4] = take(input, 4)?.try_into().expect("fixed-length operand");
    usize::try_from(u32::from_le_bytes(bytes)).map_err(|_| "bytecode operand is too large".into())
}

/// Reads `.pbc` bytes and checks the instruction stream's structure.
///
/// # Errors
///
/// Returns an error for invalid headers, opcodes, operands, or control-flow
/// targets, or if the final instruction is not `Halt`. Stack checks happen at runtime.
pub fn decode(bytes: &[u8]) -> Result<Vec<Instruction>, String> {
    use Instruction::*;
    let mut input = bytes
        .strip_prefix(HEADER)
        .ok_or("invalid or unsupported PBC header")?;
    let mut code = Vec::new();
    while let Some((&tag, rest)) = input.split_first() {
        input = rest;
        code.push(match tag {
            0 => Halt,
            1 => {
                let bytes = take(&mut input, 8)?
                    .try_into()
                    .expect("fixed-length operand");
                Push(Value::Number(f64::from_le_bytes(bytes)))
            }
            2 => Push(Value::Bool(false)),
            3 => Push(Value::Bool(true)),
            4 => {
                let len = read_index(&mut input)?;
                let text = std::str::from_utf8(take(&mut input, len)?)
                    .map_err(|_| "invalid UTF-8 in bytecode string")?;
                Push(Value::Text(text.to_owned()))
            }
            5 => Pop,
            6 => Print(false),
            7 => Print(true),
            8 => LoadGlobal(read_index(&mut input)?),
            9 => StoreGlobal(read_index(&mut input)?),
            10 => LoadLocal(read_index(&mut input)?),
            11 => StoreLocal(read_index(&mut input)?),
            12 => Jump(read_index(&mut input)?),
            13 => JumpIfZero(read_index(&mut input)?),
            14 => Call {
                target: read_index(&mut input)?,
                argc: read_index(&mut input)?,
            },
            15 => Return,
            _ => Apply(
                *tag.checked_sub(Op::Add as u8)
                    .and_then(|index| Op::ALL.get(usize::from(index)))
                    .ok_or_else(|| format!("unknown bytecode opcode {tag}"))?,
            ),
        });
    }
    if !matches!(code.last(), Some(Halt)) {
        return Err("bytecode must end with HALT".into());
    }
    for (pc, instruction) in code.iter().enumerate() {
        match instruction {
            Jump(target) | JumpIfZero(target) | Call { target, .. } if *target >= code.len() => {
                return Err(format!("instruction {pc}: invalid target {target}"));
            }
            _ => {}
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_strings_numbers_and_control_flow() {
        let code = [
            Instruction::Push(Value::Number(1.5)),
            Instruction::Push(Value::Text("é".into())),
            Instruction::Call { target: 3, argc: 2 },
            Instruction::Halt,
        ];
        let bytes = encode(&code).unwrap();
        assert_eq!(
            bytes,
            [
                b'P', b'B', b'C', 0, 1, 1, 0, 0, 0, 0, 0, 0, 248, 63, 4, 2, 0, 0, 0, 0xc3, 0xa9,
                14, 3, 0, 0, 0, 2, 0, 0, 0, 0,
            ]
        );
        let decoded = decode(&bytes).unwrap();
        assert!(matches!(decoded[0], Instruction::Push(Value::Number(1.5))));
        assert!(matches!(&decoded[1], Instruction::Push(Value::Text(s)) if s == "é"));
        assert!(matches!(
            decoded[2],
            Instruction::Call { target: 3, argc: 2 }
        ));
        assert!(matches!(decoded[3], Instruction::Halt));
    }

    #[test]
    fn rejects_truncated_operands_and_out_of_bounds_call_targets() {
        let mut bytes = HEADER.to_vec();
        bytes.extend([14, 0, 0]);
        assert_eq!(decode(&bytes).unwrap_err(), "truncated bytecode operand");

        let bytes = encode(&[Instruction::Call { target: 2, argc: 0 }, Instruction::Halt]).unwrap();
        assert_eq!(
            decode(&bytes).unwrap_err(),
            "instruction 0: invalid target 2"
        );
    }

    #[test]
    fn rejects_missing_halt_and_invalid_utf8() {
        assert_eq!(decode(HEADER).unwrap_err(), "bytecode must end with HALT");
        let mut bytes = HEADER.to_vec();
        bytes.extend([4, 1, 0, 0, 0, 0xff, 0]);
        assert_eq!(
            decode(&bytes).unwrap_err(),
            "invalid UTF-8 in bytecode string"
        );
    }
}
