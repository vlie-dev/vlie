//! release: 20
//! tests: J27014 case-null-after-failed-parse
//! verdict: javac 27.0.1.1 reject h=250540da12ee8fd9 compiler.err.feature.not.supported.in.source(compiler.misc.feature.case.null,-)@8:27 compiler.err.illegal.start.of.expr@10:21
// javac checks `case null` while it attributes, which it never does once
// the parse failed.
class T {
    void f(String s) {
        switch (s) { case null: break; default: break; }
//~^ J27014
        int x = 1 + ;
//~^ J01008
    }
}
