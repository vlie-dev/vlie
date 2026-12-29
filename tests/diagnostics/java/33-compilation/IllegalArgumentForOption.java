//! tests: J33010 module-source-path-with-a-misplaced-star
//! options: --module-source-path=abc*def
//! compilation: J33010
//! verdict: javac 27.0.1.1 reject h=011ca6c9052a6f73 compiler.err.illegal.argument.for.option@0:0
class IllegalModuleSourcePath {
}
