//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=c0b1fdcb4cef9d9c compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.private.intf.methods,-)@5:22 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.var.in.try.with.resources,-)@11:20
interface Helper {
    private int first() { return 1; }
    //~^ J27014 private-interface-method-below-release-9
    private int second() { return 2; }
}
class Gates {
    void resource(java.io.StringReader reader) throws Exception {
        try (reader) { reader.read(); }
        //~^ J27014 variable-as-try-resource-below-release-9
    }
}
