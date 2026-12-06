use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pinky-test-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn pinky(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_pinky"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        for file in ["test.pinky", "test.pbc"] {
            let _ = fs::remove_file(self.0.join(file));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn stdout(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn assert_failure(output: Output, message: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains(message), "{error}");
}

#[test]
fn build_creates_standalone_bytecode_without_running_it() {
    let project = Project::new();
    let source = project.0.join("test.pinky");
    fs::write(
        &source,
        r#"
        func sum_to(n)
          if n <= 0 then ret 0 end
          ret n + sum_to(n - 1)
        end
        println "résultat: " + sum_to(4)
        "#,
    )
    .unwrap();
    assert_eq!(stdout(project.pinky(&["build", "test.pinky"])), "");
    fs::remove_file(source).unwrap();
    assert_eq!(
        stdout(project.pinky(&["run", "test.pbc"])),
        "résultat: 10\n"
    );
}

#[test]
fn run_source_builds_and_executes_with_scoped_loops() {
    let project = Project::new();
    fs::write(
        project.0.join("test.pinky"),
        r#"
        i := 99
        acc := 0
        for i := 3, 1, -1 do
          local count := i
          while count > 0 do
            acc := acc + 1
            count := count - 1
          end
        end
        println acc + ":" + i
        println -2 ^ 3 ^ 2
        "#,
    )
    .unwrap();
    let expected = "6:99\n-512\n";
    assert_eq!(stdout(project.pinky(&["run", "test.pinky"])), expected);
    assert_eq!(stdout(project.pinky(&["run", "test.pbc"])), expected);
}

#[test]
fn malformed_bytecode_is_rejected() {
    let project = Project::new();
    for (bytes, message) in [
        (&b"PBC\0\x02\0"[..], "unsupported PBC header"),
        (&b"PBC\0\x01\x01"[..], "truncated bytecode operand"),
        (&b"PBC\0\x01\xff\0"[..], "unknown bytecode opcode 255"),
        (&b"PBC\0\x01\x04\x01\0\0\0\xff\0"[..], "invalid UTF-8"),
        (&b"PBC\0\x01\x02"[..], "bytecode must end with HALT"),
        (&b"PBC\0\x01\x0c\x02\0\0\0\0"[..], "invalid target 2"),
        (&b"PBC\0\x01\x05\0"[..], "stack underflow"),
    ] {
        fs::write(project.0.join("test.pbc"), bytes).unwrap();
        assert_failure(project.pinky(&["run", "test.pbc"]), message);
    }
}

#[test]
fn invalid_source_does_not_produce_bytecode() {
    let project = Project::new();
    for (source, message) in [
        (
            "println unknown",
            "line 1: variable \"unknown\" is not defined",
        ),
        (
            "-- heading\nprintln 'unfinished",
            "line 2: unterminated string",
        ),
        (
            "if true then\n  println 1",
            "line 2: expected End, found Eof",
        ),
        (
            "local n := 1",
            "line 1: 'local' cannot be used in the global scope",
        ),
        ("ret 1", "line 1: 'ret' can only be used in a function"),
        (
            "func id(n) ret n end\nid()",
            "line 2: \"id\" expects 1 arguments, got 0",
        ),
    ] {
        fs::write(project.0.join("test.pinky"), source).unwrap();
        assert_failure(project.pinky(&["build", "test.pinky"]), message);
        assert!(!project.0.join("test.pbc").exists());
    }
}

#[test]
fn branches_and_operators_produce_expected_values() {
    let project = Project::new();
    fs::write(
        project.0.join("test.pinky"),
        r#"
        if ~false and "a" < "b" or false then
          print 'remainder:\t'
          println -7 % 3
        else
          println "wrong branch"
        end
        if 2 ~= 2 then
          println "wrong branch"
        else
          println "ok"
        end
        "#,
    )
    .unwrap();
    assert_eq!(
        stdout(project.pinky(&["run", "test.pinky"])),
        "remainder:\t2\nok\n"
    );
}

#[test]
fn invalid_for_bounds_and_steps_fail_before_running_the_body() {
    let project = Project::new();
    for (range, message) in [
        ("'start', 2", "for loop bounds and step must be numbers"),
        (
            "2, 1, 0",
            "for loop requires finite bounds and a finite nonzero step",
        ),
        (
            "9007199254740992, 9007199254740994, 1",
            "for loop step is too small to advance the index",
        ),
    ] {
        fs::write(
            project.0.join("test.pinky"),
            format!("for i := {range} do println i end"),
        )
        .unwrap();
        assert_failure(project.pinky(&["run", "test.pinky"]), message);
    }
}

#[test]
fn invalid_operands_report_runtime_errors() {
    let project = Project::new();
    for (expr, message) in [
        ("1 / 0", "division or modulo by zero"),
        ("~1", "'~' requires a boolean"),
        ("true + 1", "invalid operands for Add"),
    ] {
        fs::write(project.0.join("test.pinky"), format!("println {expr}")).unwrap();
        assert_failure(project.pinky(&["run", "test.pinky"]), message);
    }
}
