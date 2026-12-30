//! tests: J33011 rejected-module-source-path
//! class-output: none
//! options: -m example -d out --module-source-path a*b
//! compilation: J33010 J33011
//! xlint: divzero
//! verdict: javac 27.0.1.1 reject h=0a5f56c49400da4d compiler.err.illegal.argument.for.option@0:0 compiler.err.modulesourcepath.must.be.specified.with.dash.m.option@0:0
class RejectedModuleSourcePath {
    int x = 1 / 0;
//              ^ J32002
}
