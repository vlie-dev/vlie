//! verdict: javac 25.0.5 reject h=13de5abe563bcf9c compiler.err.expected@5:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:19 compiler.err.illegal.start.of.type@7:9
class Foo {
    void m() {
        while (true) {
            break@t //~ J01001 bare-annotation-after-break
//~^ J06007 unknown-annotation
        } //~ J01007 annotation-without-declaration
    }
}
