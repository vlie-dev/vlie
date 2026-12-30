//! tests: J33064 rejected-module-source-path
//! class-output: none
//! options: -m example --module-source-path a*b
//! compilation: J33010 J33064
//! verdict: javac 27.0.1.1 reject h=1138160703a562e0 compiler.err.illegal.argument.for.option@0:0 compiler.err.output.dir.must.be.specified.with.dash.m.option@0:0
class RejectedModuleSourcePath {
}
