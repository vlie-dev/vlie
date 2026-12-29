//! verdict: javac 27.0.1.1 reject h=bd00d5b6bb007951 compiler.err.expected@5:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:19 compiler.err.illegal.start.of.type@7:9
class Foo {
    void m() {
        while (true) {
            break@t //~ J01001
//~^ J06007
        } //~ J01007
    }
}
