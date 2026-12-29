//! verdict: javac 27.0.1.1 reject h=b5ce7265ac0ef8d8 compiler.err.expected@5:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:19 compiler.err.illegal.start.of.type@7:9
class Foo {
    void m() {
        while (true) {
            break@t //~ J01001 break-before-annotation
//~^ J06007
        } //~ J01007 annotation-without-type-after-break
    }
}
