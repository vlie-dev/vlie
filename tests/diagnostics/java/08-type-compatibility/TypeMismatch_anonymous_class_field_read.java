//! tests: J08001 anonymous-class-field-read
//! verdict: javac 27.0.1.1 reject h=1d317fdd7adfe43b compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:53 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@15:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:39
// A field an anonymous class declares is a member of its type, read
// directly, through a `var` local and through a `var` resource, so each read
// of the `boolean` field into an `int` is a mismatch (REQ-6888).
// error-prone's `oos.wroteLong` on an anonymous `ObjectOutputStream` is the
// shape.
class Reads {
    void use() throws Exception {
        int direct = new Object() { boolean wrote; }.wrote;
//~^ J08001 anonymous-class-field-read
        var local = new Object() {
            boolean wrote;
        };
        int viaLocal = local.wrote;
//~^ J08001 anonymous-class-field-read
        try (var resource = new AutoCloseable() {
            boolean wrote;

            public void close() {}
        }) {
            int viaResource = resource.wrote;
//~^ J08001 anonymous-class-field-read
        }
    }
}
