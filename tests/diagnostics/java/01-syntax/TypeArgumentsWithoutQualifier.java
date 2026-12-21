//! verdict: javac 25.0.5 reject h=b679d6ac0d57d9b4 compiler.err.illegal.start.of.expr@6:28
class Calls {
    <T> T id(T value) { return value; }

    void use() {
        String s = <String>id("a");
//~^ J01092 unqualified-call-with-type-arguments
    }
}
