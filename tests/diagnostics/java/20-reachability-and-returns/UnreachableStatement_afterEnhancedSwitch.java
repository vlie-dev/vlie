//! verdict: javac 27.0.1.1 reject h=db1a133e788b5917 compiler.err.unreachable.stmt@12:9
class S {
    sealed interface Shape permits Circle, Square {}
    record Circle() implements Shape {}
    record Square() implements Shape {}

    void afterSealed(Shape s) {
        switch (s) {
            case Circle c -> { return; }
            case Square q -> { return; }
        }
        System.out.println();
//      ^^^^^^ J20001 statement-after-enhanced-switch
    }
}
