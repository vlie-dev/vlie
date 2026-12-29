//! verdict: javac 27.0.1.1 reject h=b86858cc4b18dd97 compiler.err.restricted.type.not.allowed.array@7:9 compiler.err.restricted.type.not.allowed.array@9:9
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface TA {}

class C {
    void m() {
        var @TA [] a [] = null;
//~^ J02003 brackets-after-an-annotated-pair
        var b [] @TA [] = null;
//~^ J02003 annotated-pair-after-brackets
    }
}
