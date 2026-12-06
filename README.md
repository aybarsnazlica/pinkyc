# Pinkyc

[Pinky](https://pinky-lang.org) is a small language for learning how compilers
work. **Pinkyc** is its Rust compiler and stack-based virtual machine. Write a
Pinky program, compile it to bytecode, then run it with the VM.

## Get started

You’ll need [Rust](https://www.rust-lang.org/tools/install). Install the CLI
from this repository:

```sh
cargo install --path .
```

Then run a sample program:

```sh
pinky run myscript.pinky
```

To compile your own program without running it:

```sh
pinky build example.pinky
```

This creates `example.pbc` next to your source file. Run the program later—even
without the source—with:

```sh
pinky run example.pbc
```

The build command replaces an existing `.pbc` file at that path.

## Make a dragon

The bundled [dragon curve program](./dragon.pinky) creates
an [SVG](dragon.svg) you can open in a browser:

```sh
pinky run dragon.pinky > dragon.svg
```

## Acknowledgments

Pinkyc is based on the compiler and virtual machine built in Pikuma’s
[Create a Programming Language Compiler](https://pikuma.com/courses/create-a-programming-language-compiler)
course, with additional tests.
