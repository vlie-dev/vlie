//! tests: J33064 missing-output-directory
//! class-output: none
//! options: -m example
//! compilation: J33064
//! verdict: javac 27.0.1.1 reject h=b02fa1da72114364 compiler.err.no.output.dir@0:0 compiler.err.output.dir.must.be.specified.with.dash.m.option@0:0
// ===== file: example/module-info.java =====
module example {
}
// ===== file: example/p/C.java =====
package p;

public class C {
}
