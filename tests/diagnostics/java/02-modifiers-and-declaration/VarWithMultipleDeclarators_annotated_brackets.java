//! verdict: javac 27.0.1.1 reject h=1d9ec2eb181f707a compiler.err.restricted.type.not.allowed.compound@7:9
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface TA {}

class C {
    void m() {
        var @TA [] a = new int[0], b = new int[0];
//~^ J02001 annotated-type-brackets
    }
}
