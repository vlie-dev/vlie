//! release: 20
//! verdict: javac 27.0.1.1 reject h=db3124df61309592 compiler.err.feature.not.supported.in.source(compiler.misc.feature.case.null,-)@6:18
class Nulls {
    void f(String s) {
        switch (s) {
            case null -> {}
//               ^^^^ J27014 case-null-below-release-21
            default -> {}
        }
    }
}
