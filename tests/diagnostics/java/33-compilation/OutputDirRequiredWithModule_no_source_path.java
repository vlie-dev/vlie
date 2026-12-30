//! tests: J33064 missing-output-and-module-source-path
//! class-output: none
//! options: --module example
//! compilation: J33064
//! xlint: divzero
//! verdict: javac 27.0.1.1 reject h=7989feaee9e92bd1 compiler.err.output.dir.must.be.specified.with.dash.m.option@0:0
class C {
    int x = 1 / 0;
//              ^ J32002
}
