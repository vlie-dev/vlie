//! tests: J01028 static-local-type
//! verdict: javac 27.0.1.1 reject h=a182b0a0baa2ea51 compiler.err.illegal.start.of.expr@5:9 compiler.err.class.method.or.field.expected@8:1
class Holder {
    void local() {
        static record Point(int x) {}
//      ^^^^^^ J01028 static-local-type
    }
}
//~^ J01027
