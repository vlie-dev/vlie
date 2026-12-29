//! tests: J33010 module-source-path-with-mismatched-braces
//! options: --module-source-path={a,b/*
//! compilation: J33010
//! verdict: javac 27.0.1.1 reject h=e0dca4b9a8dca724 compiler.err.illegal.argument.for.option@0:0
class MismatchedBraces {
}
