//! tests: J33011 rejected-module-source-path
//! class-output: none
//! options: -m example -d out --module-source-path a*b
//! compilation: J33010 J33011
//! verdict: javac 27.0.1.1 reject h=a7922ad1489356ae compiler.err.illegal.argument.for.option@0:0 compiler.err.modulesourcepath.must.be.specified.with.dash.m.option@0:0
class RejectedModuleSourcePath {
    int x = "s";
//~^ J08001
}
