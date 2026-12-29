//! tests: J33064 missing-output-and-module-source-path
//! class-output: none
//! options: --module example
//! compilation: J33064
//! verdict: javac 27.0.1.1 reject h=eef6df67fa952603 compiler.err.output.dir.must.be.specified.with.dash.m.option@0:0
class C {
    int x = "s";
//~^ J08001
}
